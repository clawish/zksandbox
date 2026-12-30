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

## Version labels

`js-v1` is the language image profile (`js` + profile generation `v1`);
`manifest.json` `v: 1` is the manifest format version; the official release is
`js-v1@0.1.1` / tag `image-js-v1-0.1.1` (a human label for the pinned `image_id`;
`js-v1@0.1.0` / `image-js-v1-0.1.0` was the 0.2.1 release label for the older
artifact hash). Only `image_id` is the identity; see `../OFFICIAL_IMAGES.md`.

## Pinned image

- Official record: [`../OFFICIAL_IMAGES.md`](../OFFICIAL_IMAGES.md) /
  [`../official-images.json`](../official-images.json): `js-v1@0.1.1`, tag
  `image-js-v1-0.1.1` (human version/tag; intrinsic identity is `image_id`).
- Manifest: [`manifest.json`](manifest.json) (canonical JSON, no trailing newline)
- `image_id = SHA-384("zksandbox/image/v1\0" || manifest_bytes)`:
  `4004b3f91976d2473becfd12f524abe1610e878697751755c46af37572e0c361a5869491fe6693c90c6551a4d6b9e28a`
- `backend`: `rv64im` v0.2.0, `pcs = ligerito`, `pcs_profile = provable-120`,
  `hash_profile = sha384`, `ram_log_words = 24` (128 MiB backend RAM),
  `precompiles = ["mulpair", "divrempair"]` (fresh RV64IM menu only; retired
  `mul64`/`divrem64` absent).
- `limits.max_image_memory_bytes = 100663296` (96 MiB); default packaged
  `run_memory_limit = 67108864` (64 MiB); no `step_limit`/`max_cycles`/`steps_used`
  (receipt v2 layout; cost is public padded `T`).
- `compiler_image`:
  `573e6a9a455dd0d626fbf2be90e6a998e483d5b034a8611f46a71195aded92edf4893146c0faf647fd32113a023e40d1`.
- `artifact_hash`:
  `dcd0d6c322e3869be228214e6510ada0e0121964111e0ca252a8942bf81387166185ce1eb0ba9bf469e698850fe562fe`.
- `payload_len = 13680`, `payload_sha384 =
  522036cead5d84686b4ddad83544158473904835b69f11820070145c73bdc0b9cb9cc7402d3f28adcdedc0e832057317`.
- `vk.bin` sha384 =
  `f524985bcd249ed5306b71b7924cbc91bcdbc2c1bade6b867ab5e890de2547756edacb76f7d0162d7131d686bcf66776`.

## Checked-in recipe

| File | Role |
|---|---|
| `build.sh` | Deterministic local build: hello script (or `ZKVM_SCRIPT=<path>`) → runtime-ABI `lower.mjs` (`ZKVM_RUNTIME_ABI=1`) → canonical WASM → RV64IM assembler → real `zkvm-runtime` ABI staticlib (RV64IM custom target `+m`) → RV64M-based softint/softfloat → range-safe branch/trampoline (`tail`) assembly → ELF (A=24/I=18/O=8) → `zks keygen` (pinned profile) → canonical manifest/image_id (`precompiles: ["mulpair","divrempair"]`) → package artifact/region. Default build verifies the tracked manifest. |
| `runtime-abi/` | `no_std` staticlib crate (`zkvm-runtime-abi`) linked into the image; exposes the C ABI (`zkrt_init`, call-depth, `readInput`/`__seed`/slots/getters, `zkrt_fault` script fault/throw outcome bridge) over the actual `compiler/crates/zkvm-runtime` library, plus RV64IM target spec (`+m`) and range-safe (`tail`) softfloat/symbol trampolines for large scripts. No `zkrt_op`/metering entry. |
| `package.py` | Pure-Python §3.2 artifact and §3.5 receipt-v2 bound input-region packager (`run_memory_limit=min(64MiB, image ceiling)`). |
| `runtime_shim.c` | Production runtime entry: parses the bound region once via `zkrt_init` (artifact field ignored), runs the AOT-lowered script (real `readInput`, `__seed`, `output.write`, `crypto.sha256`, `outbound.request` imports), emits the §3.3.1 minimal binary attested output (`outbound_len || outbound_bytes || result_bytes`), and returns the status exit code. No SHA/claim work in the guest. |
| `link-a24.ld` | A=24 link layout: code `0x10000000`, Rust heap `0x87000000..0x87800000`, runtime data `0x87900000`, stack `0x87B00000..0x87C00000`, input region at `0x87C00000`, output at `0x87E00000`. |
| `manifest.json` | Canonical A=24 production manifest. |
| `test_runtime_integration.py` | F-12b `zks run` integration suite: real input/seed/sha256/outbound paths, no guest meter, no literal pre-binding, and clean `MEMORY_LIMIT`, `CALL_DEPTH_LIMIT`, `OUTPUT_LIMIT` faults. |
| Build toolchain / reproducibility | Plain local builds use whatever `clang-20`/`clang` and linker are available (override with `ZKVM_CLANG`) and are simply a custom `js-v1` image: they work normally but can have a different `image_id`, `vk` and proof bytes. The **official reference image** requires the exact pinned `rustc`/`cargo`/`clang`/`lld` in `compiler/toolchain-versions.json`; export `OFFICIAL_IMAGE_BUILD=1` (or run `images/check-build-repro.sh`) to enforce it. `build.sh` remaps Rust panic-location paths; the wrapper injects checkout/sysroot remaps outside Cargo-visible `RUSTFLAGS` and pins canonical crate metadata, so official builds at two clean checkout paths reproduce the tracked `manifest.json`, ELF, vk, artifact, and region byte-identically without `--write-manifest`. See [`../OFFICIAL_IMAGES.md`](../OFFICIAL_IMAGES.md). |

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
