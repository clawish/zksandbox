# Runtime image `js-v1` — production A=24 profile (0.1.x default)

`images/js-v1/` is the **0.1.x reference production runtime image**: A=24
(`ram_log_words = 24`), selected by the owner ruling after the P-02 A/T sweep
(`spec/notes/p02-sweep.md`). It uses the claim-emitting runtime shim and the
pinned `ligerito` / `provable-120` / `sha384` backend profile.

The former A=28 recipe is retained as the non-default high-memory profile in
[`../js-v1-a28/`](../js-v1-a28/README.md); A=28 is not proved on constrained
hosts.

## Pinned image

- Manifest: [`manifest.json`](manifest.json) (canonical JSON, no trailing newline)
- `image_id = SHA-384("zksandbox/image/v1\0" || manifest_bytes)`:
  `7bc8fc46245ea76ace1881db30e44e4d8f9c13042d7ac19ebb53e87163930554780979b46dbdbc7eeafc2c83677aa174`
- `backend`: `rv64i` v0.1.0, `pcs = ligerito`, `pcs_profile = provable-120`,
  `hash_profile = sha384`, `ram_log_words = 24` (128 MiB backend RAM).
- `limits.max_image_memory_bytes = 100663296` (96 MiB); default packaged
  `run_memory_limit = 67108864` (64 MiB); `step_limit = 10_000_000`;
  `max_cycles = 1_048_576`.
- `compiler_image`:
  `ceea1445e1e8ed03e9f770f661803fbe0e4891021755469400e22c30d9a18f5b20307301af90392ee2e03eeaeb3f1ef5`.
- `artifact_hash`:
  `a501f7651611af5390cfaf9b119e7790fdff1c0e33d8e2b991332dbdc9c5596180e91311457b2c0b55cf9d3eb80966e1`.
- `payload_len = 14656`, `payload_sha384 =
  3ccae34fc1f3d858be1a8668680aaef1886403a5661a0ae1f61323eebff69b586f73f71a721da901cdfba5f08d4aa62b`.

## Checked-in recipe

| File | Role |
|---|---|
| `build.sh` | Deterministic build: hello script → `lower.mjs` → canonical WASM → RV64I assembler → ELF (A=24/I=12/O=8) → `om keygen` (pinned profile) → canonical manifest/image_id → package artifact/region. Default build verifies the tracked manifest. |
| `package.py` | Pure-Python §3.2 artifact and §3.5 bound input-region packager (`step_limit=10M`, `run_memory_limit=min(64MiB, image ceiling)`, `max_cycles=1,048,576`). |
| `runtime_shim.c` | Claim-emitting production runtime entry (same §3.3 claim-tuple path as V-01): reads the bound region once, runs the AOT script, hashes artifact/input+seed/output with §3.4 labels, takes `image_id` from artifact meta, commits the ten-field claim tuple, returns status exit code. Metering caveat: `steps_used` is the minimal shim counter (entry + SHA-384 blocks), not §4.3 per-wasm-op metering; real metering remains a separate runtime task. |
| `link-a24.ld` | A=24 link layout: code at `0x10000000`, runtime data at `0x87FC0000` above the bridge arena and below the stack/IO window. |
| `manifest.json` | Canonical A=24 production manifest. |
| A=20 low-A test suite | Preserved unchanged at `../js-v1-a20/test_claim_runtime.py`; A=24 live proof evidence is in `spec/notes/f11-a24-image.md`. |

## Commands

```bash
# clean rebuild (verifies tracked manifest bytes/image_id)
bash images/js-v1/build.sh /tmp/js-v1-a24

# real A=24 claim-emitting proof + canonical receipt, verified by
# om verify + zkvm-backend::verify + F-08 verifier.wasm (VR-B6 tamper check)
V01_IMAGE_DIR=images/js-v1 V01_A=24 node verifier/v01-e2e.mjs
```

Evidence: [`spec/notes/f11-a24-image.md`](../../spec/notes/f11-a24-image.md).
High-memory A=28 profile: [`../js-v1-a28/README.md`](../js-v1-a28/README.md).
