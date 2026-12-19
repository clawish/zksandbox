# Runtime image `js-v1` — production A=24 profile (0.1.x default)

`images/js-v1/` is the **0.1.x reference production runtime image**: A=24
(`ram_log_words = 24`), selected by the owner ruling after the P-02 A/T sweep
(`spec/notes/p02-sweep.md`). It executes lowered scripts against the real
`zkvm-runtime` implementation linked as an RV64I-strict staticlib, with §4.3
wasm-boundary metering and enforced limits, pinned to the `ligerito` /
`provable-120` / `sha384` backend profile.

The former A=28 recipe is retained as the non-default high-memory profile in
[`../js-v1-a28/`](../js-v1-a28/README.md); A=28 is not proved on constrained
hosts. The low-A A=20 integration image remains in
[`../js-v1-a20/`](../js-v1-a20/README.md).

## Pinned image

- Manifest: [`manifest.json`](manifest.json) (canonical JSON, no trailing newline)
- `image_id = SHA-384("zksandbox/image/v1\0" || manifest_bytes)`:
  `9521af613e246275c229434cfc5f350e1398a6a3f77c70da955be3488509592eec31b21386f4d55a9980f150407d9b91`
- `backend`: `rv64i` v0.1.0, `pcs = ligerito`, `pcs_profile = provable-120`,
  `hash_profile = sha384`, `ram_log_words = 24` (128 MiB backend RAM).
- `limits.max_image_memory_bytes = 100663296` (96 MiB); default packaged
  `run_memory_limit = 67108864` (64 MiB); `step_limit = 10_000_000`;
  `max_cycles = 4_194_304` (padded T=2^22; the integrated runtime needs ~3.82M
  RV64I cycles, dominated by SHA-384 over the 61 KiB artifact ELF).
- `compiler_image`:
  `60264144977b6c58182cb4f70164a9de0144407aed84c3b35b505aac534e12be3f10d6a91db608c6ad5c680d5fa0ad25`.
- `artifact_hash`:
  `46a99f88719334d641f2898aaaddac9be8cc341fd877f42cd7faec99c590ff4034b01329b9b1dde1b0ee47896683c6bf`.
- `payload_len = 61144`, `payload_sha384 =
  1f188dc3f9be149e4e2093cafea42f679cf29e1a4da195f7980f56d39584600083f02a12d5285e8c5a5830d35bd5a6a6`.
- `vk.bin` sha384 =
  `f29600091f21941fcafe39fa9a758b9de28b62b45917c4332b85a4b0fb534fab346d34bbf51f44ba15c711a95dc4010b`.

## Checked-in recipe

| File | Role |
|---|---|
| `build.sh` | Deterministic local build: hello script (or `ZKVM_SCRIPT=<path>`) → runtime-ABI `lower.mjs` (`ZKVM_RUNTIME_ABI=1`) → canonical WASM → RV64I assembler → real `zkvm-runtime` ABI staticlib (RV64I-strict custom target) → ELF (A=24/I=18/O=8) → `om keygen` (pinned profile) → canonical manifest/image_id → package artifact/region. Default build verifies the tracked manifest. |
| `runtime-abi/` | `no_std` staticlib crate (`zkvm-runtime-abi`) linked into the image; exposes the C ABI (`zkrt_init`, `zkrt_op`, call-depth, `readInput`/`__seed`/slots/getters) over the actual `compiler/crates/zkvm-runtime` library, plus RV64I-strict target spec and softfloat/symbol trampolines. |
| `package.py` | Pure-Python §3.2 artifact and §3.5 bound input-region packager (`step_limit=10M`, `run_memory_limit=min(64MiB, image ceiling)`, `max_cycles=4,194,304`). |
| `runtime_shim.c` | Production runtime entry: parses the bound region once via `zkrt_init`, runs the AOT-lowered script (real `readInput`, `__seed`, `output.write`, `crypto.sha256`, `outbound.request` imports), hashes artifact/input+seed/program output with §3.4 labels, commits the canonical ten-field claim tuple from the runtime's own status/steps/output/outbound/limits, and returns the status exit code. Program output stays separate from the claim tuple. |
| `link-a24.ld` | A=24 link layout: code `0x10000000`, Rust heap `0x87000000..0x87800000`, runtime data `0x87900000`, stack `0x87B00000..0x87C00000`, input region at `0x87C00000`, output at `0x87E00000`. |
| `manifest.json` | Canonical A=24 production manifest. |
| `test_runtime_integration.py` | F-12b `om run` integration suite: real input/seed/sha256/outbound paths, runtime `steps_used` (never backend T), no literal pre-binding, and clean `STEP_LIMIT` (step/cycle), `MEMORY_LIMIT`, `CALL_DEPTH_LIMIT`, `OUTPUT_LIMIT` faults. |
| Clean-tree reproducibility | `build.sh` remaps Rust panic-location source paths for the runtime-ABI staticlib to the pinned build-location strings, so a clean checkout at any path with fresh Rust/compiler targets reproduces the tracked `manifest.json`, ELF, vk, artifact, and region byte-identically without `--write-manifest`. |

## Commands

```bash
# clean rebuild (verifies tracked manifest bytes/image_id)
bash images/js-v1/build.sh /tmp/js-v1-a24

# F-12b runtime semantics / §4.3 metering / limit faults
python3 images/js-v1/test_runtime_integration.py

# real A=24 proof + canonical receipt, verified by om verify +
# zkvm-backend::verify + F-08 verifier.wasm (VR-B6 tamper check)
V01_IMAGE_DIR=images/js-v1 V01_A=24 V01_CAPTURE_DEFAULT_LOWER=1 \
  node verifier/v01-e2e.mjs
```

Evidence: [`spec/notes/f12-runtime-integration.md`](../../spec/notes/f12-runtime-integration.md).
High-memory A=28 profile: [`../js-v1-a28/README.md`](../js-v1-a28/README.md).
