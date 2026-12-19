# F-11 evidence — production A=24 runtime image (0.1.x default)

Non-normative acceptance evidence for `tasks/feature/F-11-tasks.md` and
`spec/zksandbox.md` §3.1/§3.2/§3.5/§8. Owner ruling 2026-12-19 selects **A=24**
as the 0.1.x production default after the P-02 A/T sweep
(`spec/notes/p02-sweep.md`). `images/js-v1/` is now that production image; the
former A=28 recipe is retained as the non-default high-memory profile in
`images/js-v1-a28/`, and the low-A A=20 integration image/evidence in
`images/js-v1-a20/` is unchanged.

## Production image (`images/js-v1/`)

- Manifest: `images/js-v1/manifest.json` (canonical JSON, no trailing newline)
- `image_id` (`SHA-384("zksandbox/image/v1\0" || manifest_bytes)`):
  `7bc8fc46245ea76ace1881db30e44e4d8f9c13042d7ac19ebb53e87163930554780979b46dbdbc7eeafc2c83677aa174`
- Profile: `backend.id = rv64i`, version `0.1.0`, `pcs = ligerito`,
  `pcs_profile = provable-120`, `hash_profile = sha384`,
  **`ram_log_words = 24`**, `language.id = js` (`floats = true`),
  `max_image_memory_bytes = 100663296` (96 MiB),
  default packaged `run_memory_limit = 67108864` (64 MiB),
  `step_limit = 10000000`, `max_cycles = 1048576`.
- `compiler_image`:
  `ceea1445e1e8ed03e9f770f661803fbe0e4891021755469400e22c30d9a18f5b20307301af90392ee2e03eeaeb3f1ef5`
- `artifact_hash`:
  `a501f7651611af5390cfaf9b119e7790fdff1c0e33d8e2b991332dbdc9c5596180e91311457b2c0b55cf9d3eb80966e1`
- `payload_len = 14656`;
  `payload_sha384 = 3ccae34fc1f3d858be1a8668680aaef1886403a5661a0ae1f61323eebff69b586f73f71a721da901cdfba5f08d4aa62b`
  (also `sha384(runtime.elf)`);
  `vk.bin` sha384 = `9a27ec8531b887f13db5b94b60387c098be05d153d4238a4f4e74df345726a7f36841c6b57ad687ad918d51cf272c31e`.
  Artifact bytes = 15,065; default region bytes = 15,137.

Recipe files updated in `images/js-v1/`: `build.sh` (A=24, pinned profile,
canonical manifest), `link-a24.ld` (code `0x10000000`, runtime data
`0x87FC0000` below stack/IO), `runtime_shim.c` (claim-emitting §3.3 path),
`package.py` (production defaults incl. `run_memory_limit = 67108864`),
`manifest.json`, `README.md`.

## Real A=24 proof + canonical receipt + verification

Command (same claim-emitting V-01 path, parameterized to the production image):

```bash
V01_IMAGE_DIR=images/js-v1 V01_A=24 V01_SAVE_DIR=/tmp/f11-a24-fixture \
  node verifier/v01-e2e.mjs
```

Captured result (real design/identities derived from actual proof/instance;
no hand-built seal or copied receipt fields):

```json
{
  "image_id": "7bc8fc46245ea76ace1881db30e44e4d8f9c13042d7ac19ebb53e87163930554780979b46dbdbc7eeafc2c83677aa174",
  "artifact_hash": "a501f7651611af5390cfaf9b119e7790fdff1c0e33d8e2b991332dbdc9c5596180e91311457b2c0b55cf9d3eb80966e1",
  "input_hash": "eee2d140adcda91f5e31ca9615398bbb88d77b04f846efb703f91caeb2799a46e4450c868f14dc8a697f558d9d1d7b5c",
  "output_hash": "f7b380da03a6bcf88bdd66d442589bc535224dd61004f8c598e48ab3722beb9d065063a533301ad8b46345c28970282b",
  "status": "OK", "exit_code": 0,
  "steps_used": 122, "step_limit": 10000000,
  "run_memory_limit": 67108864, "max_cycles": 1048576,
  "backend_T": 1048576,
  "proof_bytes": 572134,
  "proof_sha384": "a6e5ea05dcdd9f641cb4c2ffc5ace7aea39988c23bba0233ff5b93a3a3405dae73899292405f1a87e999c463ca093cb8",
  "instance_sha384": "99d6af63b300f9b10e6eed9c9ec4f0901175f7b1a5722739ce2866d0bf187ff3b8d72698e02e24dfd04b1908585594bc",
  "receipt_bytes": 1144860,
  "receipt_sha384": "f999c07dd0d4b175224daa4d629e64788178874cbd388bc1b7e041537a4ec1379997dbc281f6f82b7897d9378d0ef983",
  "prove_peak_rss_mib": 2859.8,
  "prove_wall_seconds": 63.372,
  "om_verify": "OK",
  "zkvm_backend_verify": "OK input_len=15147 output_len=672 exit_code=0",
  "f08_verifier": "OK seal verified",
  "tamper_output_reject": "VR-B6 supplied output bytes do not hash to output_hash"
}
```

- Real `om prove` under `ligerito/provable-120/sha384`, padded
  `T = 1,048,576` (claim-emitting SHA-384 runtime), peak RSS **2,859.8 MiB**
  (~2.79 GiB), wall **63.4 s**, proof **572,134 B** — consistent with the P-02
  A=24/T=2^20 prediction (2,852 MiB, 66.3 s).
- Verified independently by `om verify`, `zkvm-backend::verify`, and the
  shipping F-08 `verifier.wasm`; changed output bytes reject with exact `VR-B6`.
- Receipt uses real proof seal and actual claim-tuple fields; raw program output
  `hello` stays separate for `output_hash`/consumers.
- Metering caveat carried from V-01: `steps_used = 122` is the minimal shim
  counter (entry + SHA-384 blocks), not §4.3 per-wasm-op metering.

## Clean reproducible rebuild

From a clean source snapshot (`git archive` of the committed tree) extracted to
two independent temp paths, each with a fresh `CARGO_TARGET_DIR` and the same
pinned release `om`, `bash images/js-v1/build.sh <out>` produced byte-identical
`hello.wasm`, `hello.s`, `runtime.elf`, `vk.bin`, `vk.hex`, `image_id.txt`,
`artifact.bin`, `region.bin`, `meta.json`, and `hashes.json`. Both builds
matched the tracked `images/js-v1/manifest.json` byte-for-byte (build script
fails on mismatch), `manifest.backend.verifying_key` equals rebuilt `vk.bin`,
and `image_id`/`artifact_hash`/`payload_sha384`/`run_memory_limit` match the
hashes above.

## High-memory A=28 separation and low-A preservation

- `images/js-v1-a28/` contains the retained A=28 recipe (`build.sh`,
  `link-a28.ld`, `manifest.json`, `package.py`, `runtime_shim.c`, README) with
  the original A=28 manifest image_id
  `744ef4a0303ba01e95e6a4658e3e7a89b6751f557eeca48770d9476ef4a837d2d7be24b9c4750d4db9bea030f8e671f8`
  byte-unchanged. It is documented as a non-default high-memory profile only;
  no A=28 proof was attempted on this constrained 12 GiB host (prior OOM
  posture remains in its README).
- `images/js-v1-a20/` and its evidence remain intact for the low-A integration
  path; all existing strict gates are preserved (V-01 release gate remains
  green with its default A=20 image).
- No production manifest/spec profile was changed beyond materializing the
  already-ruled A=24 reference image.
