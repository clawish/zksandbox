# Runtime image `js-v1` — production A=24 RV64IM profile (0.2.x default)

`images/js-v1/` is the **0.2.x reference production RV64IM runtime image**:
A=24 (`ram_log_words = 24`), selected by the owner ruling after the P-02 A/T
sweep (`spec/notes/p02-sweep.md`) and rebuilt on the RV64IM/c6 structure by
F-26.6. It executes lowered scripts against the real `zkvm-runtime`
implementation linked as an RV64IM staticlib (custom target `+m`, `-march=rv64im`),
with RV64M hardware arithmetic, M-based softfloat multiply/divide primitives,
the semantic limits (`run_memory_limit`, call depth, output) enforced and no
guest step/cycle meter (F-27; proof cost is public padded `T`), pinned to the
`ligerito` / `provable-120` / `sha384` backend profile. The previous RV64I
production image (`image_id=e0d715b5…f0c4`) is historical only and remains in
the F-23/F-22/F-21 notes and git history; its receipts remain `v=1`/historical.

The former A=28 recipe is retained as the non-default high-memory profile in
[`../js-v1-a28/`](../js-v1-a28/README.md); A=28 is not proved on constrained
hosts. The low-A A=20 integration image remains in
[`../js-v1-a20/`](../js-v1-a20/README.md).

## Pinned image

- Manifest: [`manifest.json`](manifest.json) (canonical JSON, no trailing newline)
- `image_id = SHA-384("zksandbox/image/v1\0" || manifest_bytes)`:
  `ca197a2602d4bb92c07c92b638ae3d7fcc27cc92463e6602a2c16ee12b36d7cbe88a07a3ea8d7359a02d282e9b220001`
- `backend`: `rv64im` v0.2.0, `pcs = ligerito`, `pcs_profile = provable-120`,
  `hash_profile = sha384`, `ram_log_words = 24` (128 MiB backend RAM),
  `precompiles = ["mulpair", "divrempair"]` (fresh RV64IM menu only; retired
  `mul64`/`divrem64` absent).
- `limits.max_image_memory_bytes = 100663296` (96 MiB); default packaged
  `run_memory_limit = 67108864` (64 MiB); no `step_limit`/`max_cycles`/`steps_used`
  (receipt v2 layout; cost is public padded `T`).
- `compiler_image`:
  `f74ccfa6eedc2a19e1e7b720c2697d3a24c4ee5557cca0f81378e4f39369ea500549f971186c61e6f9b686a730e4d933`.
- `artifact_hash`:
  `f9e10d40da83472bac9ed4e31861976097e3090609fd8eb03a717369da8b8abdb1e9afe8b305643d9268c1c2d6e9801b`.
- `payload_len = 13608`, `payload_sha384 =
  396831c8d4c2fd2fe2e73e51bbf1c9146f302f06a4d68080286e59139e2a701b28a4e83457f8ab5424eceb74d217e51f`.
- `vk.bin` sha384 =
  `491f82444ceb0d28f6a8a0d24a231e2035eb75c004aca8a524292aa3cf099d78c1045a7e6ac365482106c80c4362cc40`.

## Checked-in recipe

| File | Role |
|---|---|
| `build.sh` | Deterministic local build: hello script (or `ZKVM_SCRIPT=<path>`) → runtime-ABI `lower.mjs` (`ZKVM_RUNTIME_ABI=1`) → canonical WASM → RV64IM assembler → real `zkvm-runtime` ABI staticlib (RV64IM custom target `+m`) → RV64M-based softint/softfloat → ELF (A=24/I=18/O=8) → `zks keygen` (pinned profile) → canonical manifest/image_id (`precompiles: ["mulpair","divrempair"]`) → package artifact/region. Default build verifies the tracked manifest. |
| `runtime-abi/` | `no_std` staticlib crate (`zkvm-runtime-abi`) linked into the image; exposes the C ABI (`zkrt_init`, call-depth, `readInput`/`__seed`/slots/getters) over the actual `compiler/crates/zkvm-runtime` library, plus RV64IM target spec (`+m`) and softfloat/symbol trampolines. No `zkrt_op`/metering entry. |
| `package.py` | Pure-Python §3.2 artifact and §3.5 receipt-v2 bound input-region packager (`run_memory_limit=min(64MiB, image ceiling)`). |
| `runtime_shim.c` | Production runtime entry: parses the bound region once via `zkrt_init` (artifact field ignored), runs the AOT-lowered script (real `readInput`, `__seed`, `output.write`, `crypto.sha256`, `outbound.request` imports), emits the §3.3.1 minimal binary attested output (`outbound_len || outbound_bytes || result_bytes`), and returns the status exit code. No SHA/claim work in the guest. |
| `link-a24.ld` | A=24 link layout: code `0x10000000`, Rust heap `0x87000000..0x87800000`, runtime data `0x87900000`, stack `0x87B00000..0x87C00000`, input region at `0x87C00000`, output at `0x87E00000`. |
| `manifest.json` | Canonical A=24 production manifest. |
| `test_runtime_integration.py` | F-12b `zks run` integration suite: real input/seed/sha256/outbound paths, no guest meter, no literal pre-binding, and clean `MEMORY_LIMIT`, `CALL_DEPTH_LIMIT`, `OUTPUT_LIMIT` faults. |
| Clean-tree reproducibility | `build.sh` remaps Rust panic-location source paths for the runtime-ABI staticlib to the pinned build-location strings, so a clean checkout at any path with fresh Rust/compiler targets reproduces the tracked `manifest.json`, ELF, vk, artifact, and region byte-identically without `--write-manifest`. |

## Commands

```bash
# clean rebuild (verifies tracked manifest bytes/image_id)
bash images/js-v1/build.sh /tmp/js-v1-a24

# F-12b runtime semantics / semantic limit faults
python3 images/js-v1/test_runtime_integration.py

# real A=24 proof + canonical receipt, verified by zks verify +
# zkvm-backend::verify + F-08 verifier.wasm (VR-B6 tamper check)
V01_IMAGE_DIR=images/js-v1 V01_A=24 V01_CAPTURE_DEFAULT_LOWER=1 \
  node verifier/v01-e2e.mjs
```

Evidence: [`spec/notes/f26.6-rv64im-image.md`](../../spec/notes/f26.6-rv64im-image.md) (F-26.6 current RV64IM image, M softfloat/softint, real A24 proof and heavy JS workload), [`spec/notes/f23-minimal-attested-output.md`](../../spec/notes/f23-minimal-attested-output.md) (F-23 historical minimal-attested-output RV64I image; F-21/F-22 seals are historical), [`spec/notes/f21-runtime-startup.md`](../../spec/notes/f21-runtime-startup.md) (F-21 historical fallback seal),
[`spec/notes/f22-a24-reproof.md`](../../spec/notes/f22-a24-reproof.md) (F-22 historical F-20-image seal),
[`spec/notes/f12-runtime-integration.md`](../../spec/notes/f12-runtime-integration.md) (F-12 historical seal) and
[`spec/notes/f20-json-number-fastpath.md`](../../spec/notes/f20-json-number-fastpath.md) (F-20 refreshed production image).
High-memory A=28 profile: [`../js-v1-a28/README.md`](../js-v1-a28/README.md).
