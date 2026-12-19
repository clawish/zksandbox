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
  `7d551e919619841d7f40e66b918022e589cc9c459230993a853785a83ac2b3deeae2b4f0cf3b9e556a7f96c5f5aae1a8`
- `backend`: `rv64i` v0.1.0, `pcs = ligerito`, `pcs_profile = provable-120`,
  `hash_profile = sha384`, `ram_log_words = 24` (128 MiB backend RAM).
- `limits.max_image_memory_bytes = 100663296` (96 MiB); default packaged
  `run_memory_limit = 67108864` (64 MiB); `step_limit = 10_000_000`;
  `max_cycles = 2_097_152` (padded T=2^21; F-22 measured the F-20 hello at
  1,835,420 cycles and F-21 lowered it to 1,279,220 cycles with the optimized
  SHA-384 + smaller ELF, so T=2^21 is still the smallest admissible padded
  trace).
- `compiler_image`:
  `34a6fcbe4d787814623ff0f515dbe60838e0f3ee1713adfea7df38ae62363ac5e4861b161f842dc3ebcb19de0f693826`.
- `artifact_hash`:
  `c511ded0e945a63ecaa263499121b4b8128663104176159ba6c668831a51a1ac808430d2672edb1ed9ea1c036c9333ee`.
- `payload_len = 24168`, `payload_sha384 =
  ab4134490a0789344e4e39d58d126c5d7f71ce02793ac13e01f53d0acf6dcebb2759c62a6a5b117cc551c0dfc3dba393`.
- `vk.bin` sha384 =
  `44af33aa4c5b7cdd9aefff51776c48825fcbd60d60fe0ade769aa845bb7cf9fdd741bef080a0af357685f58511ee02cd`.

## Checked-in recipe

| File | Role |
|---|---|
| `build.sh` | Deterministic local build: hello script (or `ZKVM_SCRIPT=<path>`) → runtime-ABI `lower.mjs` (`ZKVM_RUNTIME_ABI=1`) → canonical WASM → RV64I assembler → real `zkvm-runtime` ABI staticlib (RV64I-strict custom target) → ELF (A=24/I=18/O=8) → `om keygen` (pinned profile) → canonical manifest/image_id → package artifact/region. Default build verifies the tracked manifest. |
| `runtime-abi/` | `no_std` staticlib crate (`zkvm-runtime-abi`) linked into the image; exposes the C ABI (`zkrt_init`, `zkrt_op`, call-depth, `readInput`/`__seed`/slots/getters) over the actual `compiler/crates/zkvm-runtime` library, plus RV64I-strict target spec and softfloat/symbol trampolines. |
| `package.py` | Pure-Python §3.2 artifact and §3.5 bound input-region packager (`step_limit=10M`, `run_memory_limit=min(64MiB, image ceiling)`, `max_cycles=2,097,152` for F-22/F-21). |
| `sha384_rv64i.S` | RV64I-strict SHA-384 compression for the runtime commitments: 16-word register rolling schedule, 80 unrolled-style rounds in five 16-round blocks, shift/or rotates (F-21a). |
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

Evidence: [`spec/notes/f21-runtime-startup.md`](../../spec/notes/f21-runtime-startup.md) (F-21 current image, optimized SHA-384/ELF and fresh A=24 seal, T=2^21),
[`spec/notes/f22-a24-reproof.md`](../../spec/notes/f22-a24-reproof.md) (F-22 historical F-20-image seal),
[`spec/notes/f12-runtime-integration.md`](../../spec/notes/f12-runtime-integration.md) (F-12 historical seal) and
[`spec/notes/f20-json-number-fastpath.md`](../../spec/notes/f20-json-number-fastpath.md) (F-20 refreshed production image).
High-memory A=28 profile: [`../js-v1-a28/README.md`](../js-v1-a28/README.md).
