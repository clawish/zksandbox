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
  `ab8c093f2dde0735e9c749d623143dde5a78dc3d99ff95d6597e9da8f3c5f87d9a005aba335e30237e6d355f8e6ad8b8`
  (never `vk.digest()`).
- `backend.ram_log_words = 20` (8 MiB RAM), `backend.pcs = ligerito`,
  `pcs_profile = provable-120`, `hash_profile = sha384`.
- `compiler_image`:
  `34a6fcbe4d787814623ff0f515dbe60838e0f3ee1713adfea7df38ae62363ac5e4861b161f842dc3ebcb19de0f693826`.
- `artifact_hash`:
  `1e7066a5f6b7c546c7cc87529ac9d0cd8cb4183416cd88f1427449da8e08ef00e6240a8f5fbc2e1d9ba9f58c2d516af5`.
- `payload_len = 9336`, `payload_sha384 =
  f9b53983e71103ab82ceecabbe243840227d30de3811035c957db6be9eb8d68934da3ef9c09c4f806cdd9624445e9ed0`.
- Package defaults (`package.py`): `step_limit = 10_000_000`,
  `run_memory_limit = 4_194_304`, `max_cycles = 1_048_576` (unchanged V-01
  harness ceiling; the minimal attested image needs only ~1.25K cycles).
- **Metering scope:** this minimal shim's `steps_used` is a visible in-guest
  counter (entry only; `1` for the hello image), **not** the §4.3 per-wasm-op
  runtime counter. `step_limit` is only checked at shim boundaries and
  `max_cycles` is not enforced over lowered script execution; real runtime
  metering/limits remain V-02/V-04 or a real-runtime image.
- **Attested output (§3.3.1):** no hashing or claim JSON in the guest;
  `u64be(steps_used) || u64be(2) || [] || result_bytes`. Host/verifier derive
  all commitments natively.

## Checked-in recipe

| File | Role |
|---|---|
| `build.sh` | Deterministic local build: hello vector (or `ZKVM_SCRIPT=<path>` for a temp script/manifest) → `lower.mjs` WASM → RV64I assembler (bridge) → ELF (A=20/I=12/O=8) → `om keygen` (pinned profile) → canonical manifest/image_id → package artifact/region. Default build verifies the tracked manifest. |
| `package.py` | Pure-Python §3.2 artifact and §3.5 bound input-region packager. |
| `runtime_shim.c` | Minimal attested-output runtime entry: reads the §3.5 bound region once (artifact ignored), runs the AOT-lowered script, captures program output separately, emits the §3.3.1 binary envelope (`steps_used || outbound_len || outbound_bytes || result_bytes`) and status exit code, and records a minimal visibly self-counted `steps_used` (entry only; **not** §4.3 metering; limits not fully enforced over script execution). |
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
