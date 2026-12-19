# V-01 evidence — end-to-end artifact pipeline (low-A A=20)

Non-normative acceptance evidence for `spec/zksandbox.md` §7 V-01 / task
`tasks/verify/V-01-tasks.md`. Commits: V-01a `64b5eca`, V-01b `8902547`,
V-01c docs/CI in the commit that adds this note. Refreshed by F-23c for the
§3.3.1 minimal binary attested output / native receipt derivation (no guest
claim tuple or hashing).

## Command

```bash
node verifier/v01-e2e.mjs
```

The harness creates and removes a private temp dir, builds the real low-A image
via `images/js-v1-a20/build.sh` (script → `lower.mjs` → canonical WASM → RV64I
ELF → keygen/manifest), packages the §3.2 artifact and §3.5 bound region with
`V-01 input` and seed `000102…1f`, runs real `provable-120` proving, derives a
canonical §3.3 receipt natively from the actual §3.3.1 attested output,
supplied bytes and proof instance/seal, and verifies with `om verify`,
`zkvm-backend::verify`, and shipping F-08 `verifier.wasm`. It also supplies
changed result bytes inside the attested output and asserts `VR-B6`.

## Captured result (local 12 GiB WSL host; F-23c refresh 2026-12-20)

```json
{
  "image_id": "ab8c093f2dde0735e9c749d623143dde5a78dc3d99ff95d6597e9da8f3c5f87d9a005aba335e30237e6d355f8e6ad8b8",
  "compiler_image": "34a6fcbe4d787814623ff0f515dbe60838e0f3ee1713adfea7df38ae62363ac5e4861b161f842dc3ebcb19de0f693826",
  "artifact_hash": "1e7066a5f6b7c546c7cc87529ac9d0cd8cb4183416cd88f1427449da8e08ef00e6240a8f5fbc2e1d9ba9f58c2d516af5",
  "input_hash": "eee2d140adcda91f5e31ca9615398bbb88d77b04f846efb703f91caeb2799a46e4450c868f14dc8a697f558d9d1d7b5c",
  "output_hash": "f7b380da03a6bcf88bdd66d442589bc535224dd61004f8c598e48ab3722beb9d065063a533301ad8b46345c28970282b",
  "program_output_hex": "68656c6c6f",
  "attested_output_sha384": "68352d6f6adc1ee04527728b18a0c6285b2efe6d13785429366b4337e3863e57532eefff8fc884abdcb7f7ce8cf98188",
  "status": "OK",
  "steps_used": 1,
  "step_limit": 10000000,
  "run_memory_limit": 4194304,
  "max_cycles": 1048576,
  "backend_T": 2048,
  "exit_code": 0,
  "proof_bytes": 192886,
  "prove_peak_rss_kib": 267768,
  "prove_peak_rss_mib": 261.5,
  "prove_wall_seconds": 2.201,
  "proof_sha384": "763abc102c12d544e974d658fafdccc5e40bc881b5aa82fc8a6380c1011beceaee960cacbec5256e5d4c5cecef557d56",
  "instance_sha384": "f39d6f934af07dbbc849933c2ddf94477a94323390bf8b29702f50abb7fe116d394f28e75c727e2dd164445256dce2bd",
  "receipt_bytes": 386457,
  "receipt_sha384": "31111faa003b1df2e2a69e00cff2034b9edc67dbf3797884ee7a1e23b2f7dc81637fb8cf4fa796a1dbbf666f94c51186",
  "om_verify": "OK",
  "zkvm_backend_verify": "OK input_len=9826 output_len=23 exit_code=0",
  "f08_verifier": "OK seal verified",
  "tamper_output_reject": "VR-B6 VR-B6: supplied output bytes do not hash to output_hash",
  "pack_output": [
    "image_id: ab8c093f2dde0735e9c749d623143dde5a78dc3d99ff95d6597e9da8f3c5f87d9a005aba335e30237e6d355f8e6ad8b8",
    "artifact_hash: 1e7066a5f6b7c546c7cc87529ac9d0cd8cb4183416cd88f1427449da8e08ef00e6240a8f5fbc2e1d9ba9f58c2d516af5",
    "artifact_bytes: 9744",
    "region_bytes: 9826"
  ],
  "prove_summary": [
    "T: 2048",
    "exit_code: 0",
    "input_len: 9826",
    "output_len: 23",
    "proof_bytes: 192886"
  ]
}
```

Key acceptance points:

- The backend public output is the §3.3.1 minimal binary attested output
  `u64be(steps_used) || u64be(outbound_len) || outbound_bytes || result_bytes`
  (23 bytes for hello: steps=1, outbound=`[]`, result=`hello`), not a guest
  claim tuple; all commitments/hashes and receipt fields are derived natively
  by the harness/verifier from the attested bytes and supplied bytes.
- Receipt `outbound_requests` is the lowercase-hex SHA-384 digest of
  `outbound_bytes` (`SHA-384("[]")` for hello); `output_hash` commits to the
  attested `result_bytes`; `status` comes from the attested exit code;
  `steps_used` comes from the attested header (never backend `T`).
- Both verifiers accept the real receipt; changed result bytes inside the
  attested envelope reject with exact `VR-B6` (the fixture `output.bin` is the
  attested envelope). The `v01` fixture/seal is refreshed in
  `verifier/fixtures/v01/`.
- No A=28 proving was performed; `ram_log_words = 20`.

### Metering limitation (important)

`steps_used = 1` in this V-01 fixture is **not** the §4.3 per-wasm-op runtime
step counter. The minimal `images/js-v1-a20/runtime_shim.c` counter increments
once at runtime entry (SHA-384 hashing was removed by F-23). It is
self-counted in-guest (not the backend's `T`) and is sufficient for V-01
attestation plumbing, but it is **not** production runtime metering:
`step_limit` is only compared at shim boundaries and `max_cycles` is not
enforced over the lowered script's execution. Real runtime step/cycle metering
and limit enforcement are covered by the production `images/js-v1/` image
(V-02/V-04 / F-12b); do not cite `1` as a §4.3 metering result.

## V-01a claim-runtime tests

```text
$ python3 images/js-v1-a20/test_claim_runtime.py
V-01a minimal attested runtime tests PASS: exact envelope, deterministic, alternate-script result, no guest claims/hashes
```

The test covers clean A=20 image rebuild, byte-exact §3.3.1 minimal attested
envelope output, repeat determinism, alternate-script result sensitivity, and
absence of guest-side claims/hashes; a second real script (`"world"`) goes
through the same lowering→bridge→ELF→keygen→manifest path.

## CI decision

A dedicated `v01` CI job runs the same commands on `ubuntu-24.04`: installs
`clang-20`/`lld-20` and pinned Node 26.12.1 + parser (`npm ci`), builds the
backend release `om`, runs the V-01a claim-runtime tests, and runs
`node verifier/v01-e2e.mjs`. The real low-A proof takes ~1 minute on the local
multi-core host and fits 2 GiB peak RSS, so the job is feasible within a normal
CI timeout (45 min allowance); it remains low-A A=20 only and never attempts
A=28.
