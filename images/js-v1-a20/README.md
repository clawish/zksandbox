# Runtime image `js-v1-a20` — low-A minimal-attested integration image (A=20)

Distinct integration-test image allowed by the F-05a low-A exception
(`spec/zksandbox.md` §3.1), retained as V-01 low-A evidence. The **0.1.x
production default is now A=24** in [`../js-v1/`](../js-v1/README.md) per the
owner ruling after the P-02 sweep (F-11, `spec/notes/f11-a24-image.md`); this
A=20 image remains the real RV64IM low-A integration path used by V-01a/b
(see `spec/notes/v01-evidence.md`).

F-26.6 rebuilt this low-A image on the shared RV64IM M softfloat/softint runtime
(see `spec/notes/f26.6-rv64im-image.md`); its manifest, ELF/vk, `image_id` and
V-01 fixture/evidence hashes below are the refreshed post-F-26.6 values.

## Pinned image

- Manifest: [`manifest.json`](manifest.json) (canonical JSON, no trailing newline)
- `image_id = SHA-384("zksandbox/image/v1\0" || manifest_bytes)`:
  `54594194588dbd46f9c66cb831a8bc1d5cbf693efa09a0bb8d46450a91d39671d39f1e9dca94dc008d1beb125f7d36a4`
  (never `vk.digest()`).
- `backend.ram_log_words = 20` (8 MiB RAM), `backend.pcs = ligerito`,
  `pcs_profile = provable-120`, `hash_profile = sha384`.
- `compiler_image`:
  `573e6a9a455dd0d626fbf2be90e6a998e483d5b034a8611f46a71195aded92edf4893146c0faf647fd32113a023e40d1`.
- `artifact_hash`:
  `7a63632289b6de7231c49bd3e6952911316fe42c74df679944cbbd5187323f88adc38d7df75cbc3681fd4a5af89b03ac`.
- `payload_len = 8176`, `payload_sha384 =
  c3056028d85e6405183ed9e4faf27eb71f2ad4b40dce0943be8eab720da84c36008a32e74a185a76bdd0035cd00dbf38`.
- Package defaults (`package.py`): `run_memory_limit = 4_194_304` (receipt-v2
  region layout; no `step_limit`/`max_cycles`/`steps_used`).
- **No guest meter (F-27):** this minimal shim has no step/cycle counter;
  proof cost is public padded `T`.
- **Attested output (§3.3.1):** no hashing or claim JSON in the guest;
  `u64be(2) || [] || result_bytes`. Host/verifier derive all commitments natively.

## Checked-in recipe

| File | Role |
|---|---|
| `build.sh` | Deterministic local build: hello vector (or `ZKVM_SCRIPT=<path>` for a temp script/manifest) → `lower.mjs` WASM → RV64IM assembler (bridge) → ELF (A=20/I=12/O=8) → `zks keygen` (pinned profile) → canonical manifest/image_id → package artifact/region. Default build verifies the tracked manifest. |
| `package.py` | Pure-Python §3.2 artifact and §3.5 bound input-region packager. |
| `runtime_shim.c` | Minimal attested-output runtime entry: reads the receipt-v2 §3.5 bound region once (artifact ignored), runs the AOT-lowered script, captures program output separately, emits the §3.3.1 binary envelope (`outbound_len || outbound_bytes || result_bytes`) and status exit code; no guest step/cycle counter. |
| `link-a20.ld` | A=20 link layout: C runtime data/rodata/bss are placed above the bridge linear-memory arena (`0x807C0000`) and below the stack/IO window, so the lowered script's memory writes cannot corrupt runtime constants. |
| `manifest.json` | Canonical manifest for the pinned hello image. |
| `test_claim_runtime.py` | V-01a tests: clean build, real RV64IM runs, byte-exact minimal attested envelope, deterministic repeat, alternate-script result sensitivity, no guest claims/hashes. |

`build/` is generated and ignored by git.

## Commands

```bash
# V-01a claim-runtime tests (builds temp images; no tracked-manifest writes)
python3 images/js-v1-a20/test_claim_runtime.py

# V-01 full end-to-end artifact pipeline (A=20 only; real proof + receipt +
# zks verify + zkvm-backend verify + F-08 verifier.wasm + VR-B6 tamper reject)
node verifier/v01-e2e.mjs

# Deterministic image rebuild / manifest/image_id reproduction
bash images/js-v1-a20/build.sh
```

Plain local builds use whatever `clang-20`/`clang` and linker are present and
produce a custom image (different `image_id`/vk/proof are expected). The official
reference path requires the exact pinned `clang`/`lld`/`rustc` versions in
`compiler/toolchain-versions.json` (Ubuntu clang/lld 20.1.2; export
`OFFICIAL_IMAGE_BUILD=1` or run `images/check-build-repro.sh`). The pipeline uses
Node per `compiler/tool-versions.json`, Rust pinned by root `rust-toolchain.toml`,
and `engine/target/release/zks` (`cargo build --locked --release -p zks` in
`engine/`). Evidence is recorded in [`spec/notes/v01-evidence.md`](../../spec/notes/v01-evidence.md)
(F-23c minimal-attested refresh; production image evidence in
[`spec/notes/f23-minimal-attested-output.md`](../../spec/notes/f23-minimal-attested-output.md)).
