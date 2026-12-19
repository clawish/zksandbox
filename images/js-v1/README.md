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
  `e0d715b56304ad0d24648d9c026d6dc4a824570141a8280cefe4e70f156aa1a058b0342599d7476f987cc47b8bc4f0c4`
- `backend`: `rv64i` v0.1.0, `pcs = ligerito`, `pcs_profile = provable-120`,
  `hash_profile = sha384`, `ram_log_words = 24` (128 MiB backend RAM).
- `limits.max_image_memory_bytes = 100663296` (96 MiB); default packaged
  `run_memory_limit = 67108864` (64 MiB); `step_limit = 10_000_000`;
  `max_cycles = 131_072` (padded T=2^17; F-23 removed guest SHA/claims:
  hello needs 39,171 cycles and the two-call outbound script needs 78,246
  cycles, so T=2^17 is the smallest admissible padded trace covering both; the
  hello proof itself pads to T=2^16).
- `compiler_image`:
  `34a6fcbe4d787814623ff0f515dbe60838e0f3ee1713adfea7df38ae62363ac5e4861b161f842dc3ebcb19de0f693826`.
- `artifact_hash`:
  `e67e30093f22594a298328b3f40699f1fac5e560269516977261783cd593c3980b5a59045dc131eab74ba89bc011b735`.
- `payload_len = 15800`, `payload_sha384 =
  865293b147a800c9003339ba487d5f5eca3b24ea6befce44acb3cfbcca8e154fa148b26967b6133c804a50f871cbfd9a`.
- `vk.bin` sha384 =
  `15cb08865e44a7e01e1847549018cd66cead9774a1c5a5048a497722d32b5803827691a21c93d9204911f9a98c1f4a0e`.

## Checked-in recipe

| File | Role |
|---|---|
| `build.sh` | Deterministic local build: hello script (or `ZKVM_SCRIPT=<path>`) → runtime-ABI `lower.mjs` (`ZKVM_RUNTIME_ABI=1`) → canonical WASM → RV64I assembler → real `zkvm-runtime` ABI staticlib (RV64I-strict custom target) → ELF (A=24/I=18/O=8) → `om keygen` (pinned profile) → canonical manifest/image_id → package artifact/region. Default build verifies the tracked manifest. |
| `runtime-abi/` | `no_std` staticlib crate (`zkvm-runtime-abi`) linked into the image; exposes the C ABI (`zkrt_init`, `zkrt_op`, call-depth, `readInput`/`__seed`/slots/getters) over the actual `compiler/crates/zkvm-runtime` library, plus RV64I-strict target spec and softfloat/symbol trampolines. |
| `package.py` | Pure-Python §3.2 artifact and §3.5 bound input-region packager (`step_limit=10M`, `run_memory_limit=min(64MiB, image ceiling)`, `max_cycles=131,072` for F-23). |
| `runtime_shim.c` | Production runtime entry: parses the bound region once via `zkrt_init` (artifact field ignored), runs the AOT-lowered script (real `readInput`, `__seed`, `output.write`, `crypto.sha256`, `outbound.request` imports), emits the §3.3.1 minimal binary attested output (`steps_used || outbound_len || outbound_bytes || result_bytes`), and returns the status exit code. No SHA/claim work is done in the guest; host/verifier derive commitments natively. |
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

Evidence: [`spec/notes/f23-minimal-attested-output.md`](../../spec/notes/f23-minimal-attested-output.md) (F-23 current minimal-attested-output image; F-21/F-22 seals are historical), [`spec/notes/f21-runtime-startup.md`](../../spec/notes/f21-runtime-startup.md) (F-21 historical fallback seal),
[`spec/notes/f22-a24-reproof.md`](../../spec/notes/f22-a24-reproof.md) (F-22 historical F-20-image seal),
[`spec/notes/f12-runtime-integration.md`](../../spec/notes/f12-runtime-integration.md) (F-12 historical seal) and
[`spec/notes/f20-json-number-fastpath.md`](../../spec/notes/f20-json-number-fastpath.md) (F-20 refreshed production image).
High-memory A=28 profile: [`../js-v1-a28/README.md`](../js-v1-a28/README.md).
