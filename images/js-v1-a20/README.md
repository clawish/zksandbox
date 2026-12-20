# Runtime image `js-v1-a20` — low-A minimal-attested integration image (A=20)

Distinct integration-test image allowed by the F-05a low-A exception
(`spec/zksandbox.md` §3.1), retained as V-01 low-A evidence. The **0.1.x
production default is now A=24** in [`../js-v1/`](../js-v1/README.md) per the
owner ruling after the P-02 sweep (F-11, `spec/notes/f11-a24-image.md`); this
A=20 image remains the real RV64I low-A integration path used by V-01a/b
(see `spec/notes/v01-evidence.md`).

## Pinned image

- Manifest: [`manifest.json`](manifest.json) (canonical JSON, no trailing newline)
- `image_id = SHA-384("zksandbox/image/v1\0" || manifest_bytes)`:
  `71601d387513f69356841b2e485912a01be51a515f673382e1a55a865f08e37a232cd7a00d080dbb3a1f794e9656653d`
  (never `vk.digest()`).
- `backend.ram_log_words = 20` (8 MiB RAM), `backend.pcs = ligerito`,
  `pcs_profile = provable-120`, `hash_profile = sha384`.
- `compiler_image`:
  `f74ccfa6eedc2a19e1e7b720c2697d3a24c4ee5557cca0f81378e4f39369ea500549f971186c61e6f9b686a730e4d933`.
- `artifact_hash`:
  `0f997bb0d3b54be6c530ff6e80f5e228b41967d7dcbd270a47a63446e9b19de807b36479f2f0af6fcfd0c341c9622bfb`.
- `payload_len = 8248`, `payload_sha384 =
  b8d932244dbc16c32783fcd1ff33d16584c1708c0446d7c10d77d3a48a2922399c50eb6844d7f9c858bdf527a5c8144e`.
- Package defaults (`package.py`): `run_memory_limit = 4_194_304` (receipt-v2
  region layout; no `step_limit`/`max_cycles`/`steps_used`).
- **No guest meter (F-27):** this minimal shim has no step/cycle counter;
  proof cost is public padded `T`.
- **Attested output (§3.3.1):** no hashing or claim JSON in the guest;
  `u64be(2) || [] || result_bytes`. Host/verifier derive all commitments natively.

## Checked-in recipe

| File | Role |
|---|---|
| `build.sh` | Deterministic local build: hello vector (or `ZKVM_SCRIPT=<path>` for a temp script/manifest) → `lower.mjs` WASM → RV64I assembler (bridge) → ELF (A=20/I=12/O=8) → `om keygen` (pinned profile) → canonical manifest/image_id → package artifact/region. Default build verifies the tracked manifest. |
| `package.py` | Pure-Python §3.2 artifact and §3.5 bound input-region packager. |
| `runtime_shim.c` | Minimal attested-output runtime entry: reads the receipt-v2 §3.5 bound region once (artifact ignored), runs the AOT-lowered script, captures program output separately, emits the §3.3.1 binary envelope (`outbound_len || outbound_bytes || result_bytes`) and status exit code; no guest step/cycle counter. |
| `link-a20.ld` | A=20 link layout: C runtime data/rodata/bss are placed above the bridge linear-memory arena (`0x807C0000`) and below the stack/IO window, so the lowered script's memory writes cannot corrupt runtime constants. |
| `manifest.json` | Canonical manifest for the pinned hello image. |
| `test_claim_runtime.py` | V-01a tests: clean build, real RV64I runs, byte-exact minimal attested envelope, deterministic repeat, alternate-script result sensitivity, no guest claims/hashes. |

`build/` is generated and ignored by git.

## Commands

```bash
# V-01a claim-runtime tests (builds temp images; no tracked-manifest writes)
python3 images/js-v1-a20/test_claim_runtime.py

# V-01 full end-to-end artifact pipeline (A=20 only; real proof + receipt +
# om verify + zkvm-backend verify + F-08 verifier.wasm + VR-B6 tamper reject)
node verifier/v01-e2e.mjs

# Deterministic image rebuild / manifest/image_id reproduction
bash images/js-v1-a20/build.sh
```

The live pipeline requires `clang-20` (Ubuntu clang 20.1.2), Node per
`compiler/tool-versions.json`, Rust pinned by root `rust-toolchain.toml`, and
`backend/target/release/om` (`cargo build --locked --release -p om` in
`backend/`). Evidence is recorded in [`spec/notes/v01-evidence.md`](../../spec/notes/v01-evidence.md)
(F-23c minimal-attested refresh; production image evidence in
[`spec/notes/f23-minimal-attested-output.md`](../../spec/notes/f23-minimal-attested-output.md)).
