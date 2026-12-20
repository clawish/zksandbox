# V-01 evidence — end-to-end artifact pipeline (low-A A=20)

Non-normative acceptance evidence for `spec/zksandbox.md` §7 V-01 / task
`tasks/verify/V-01-tasks.md`. Commits: V-01a `64b5eca`, V-01b `8902547`,
V-01c docs/CI in the commit that adds this note. Refreshed by F-23c for the §3.3.1 minimal binary attested output / native
receipt derivation (no guest claim tuple or hashing), by F-27 for receipt
`v=2`, the metering-free bound-input layout, and the `outbound_len || outbound_bytes ||
result_bytes` attested envelope, and by F-26.6 for the RV64IM M softfloat/softint
runtime (new ELF/vk/image identity).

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
  "image_id": "03b747124a0fcdc76b0892fdc42a0a040a38781fff0153f0f972948a58ab0f8afaf0479bdb16f64bee955ba4038f2b42",
  "compiler_image": "f74ccfa6eedc2a19e1e7b720c2697d3a24c4ee5557cca0f81378e4f39369ea500549f971186c61e6f9b686a730e4d933",
  "artifact_hash": "ef35a445307ebc38425f83decbc0df1e46cf4772e57688f02a0fd9d6af0b401d7794318b63d75da0838f20fb32df0f7a",
  "input_hash": "eee2d140adcda91f5e31ca9615398bbb88d77b04f846efb703f91caeb2799a46e4450c868f14dc8a697f558d9d1d7b5c",
  "output_hash": "f7b380da03a6bcf88bdd66d442589bc535224dd61004f8c598e48ab3722beb9d065063a533301ad8b46345c28970282b",
  "program_output_hex": "68656c6c6f",
  "attested_output_sha384": "ff1e546a62adc2fc1bfebf5626fa953bd7dd6408a8189e6fa5619574177a8b597361ffb25c052334fcbe6702079b21d7",
  "status": "OK",
  "run_memory_limit": 4194304,
  "backend_T": 2048,
  "exit_code": 0,
  "proof_bytes": 195782,
  "prove_peak_rss_kib": 221064,
  "prove_peak_rss_mib": 215.9,
  "prove_wall_seconds": 2.861,
  "proof_sha384": "6ad17b38d48eb4cb0e7942278192ec4432032659aad87a5d3b3b2294ed3f7dda04fc2dcd791e136b2970acfec1196cc7",
  "instance_sha384": "87788752f1bdc9c1baeba0b811a0bc01ae5067262809462d2757fb6a0480312a3f35f0084d3ab4970a7d576ca686c039",
  "receipt_bytes": 392191,
  "receipt_sha384": "690acd3e65cbbfd7d4cc7f5944e874a0330073e873c4ee1f08b1224055e76c3c729d5097c7b1a6515a50eb96dc8d28ef",
  "zks_verify": "OK",
  "zkvm_backend_verify": "OK input_len=8651 output_len=15 exit_code=0",
  "f08_verifier": "OK seal verified",
  "tamper_output_reject": "VR-B6 VR-B6: supplied output bytes do not hash to output_hash",
  "pack_output": [
    "image_id: 03b747124a0fcdc76b0892fdc42a0a040a38781fff0153f0f972948a58ab0f8afaf0479bdb16f64bee955ba4038f2b42",
    "artifact_hash: ef35a445307ebc38425f83decbc0df1e46cf4772e57688f02a0fd9d6af0b401d7794318b63d75da0838f20fb32df0f7a",
    "artifact_bytes: 8585",
    "region_bytes: 8651"
  ],
  "prove_summary": [
    "T: 2048",
    "exit_code: 0",
    "input_len: 8651",
    "output_len: 15",
    "proof_bytes: 195782"
  ]
}
```

Key acceptance points:

- The backend public output is the §3.3.1 minimal binary attested output
  `u64be(outbound_len) || outbound_bytes || result_bytes` (15 bytes for hello:
  outbound_len=2, outbound=`[]`, result=`hello`), not a guest claim tuple; all
  commitments/hashes and receipt fields are derived natively by the
  harness/verifier from the attested bytes and supplied bytes.
- Receipt `outbound_requests` is the lowercase-hex SHA-384 digest of
  `outbound_bytes` (`SHA-384("[]")` for hello); `output_hash` commits to the
  attested `result_bytes`; `status` comes from the attested exit code. Receipt
  `v=2` carries no step/cycle fields; proof cost is public padded `T`.
- Both verifiers accept the real receipt; changed result bytes inside the
  attested envelope reject with exact `VR-B6` (the fixture `output.bin` is the
  attested envelope). The `v01` fixture/seal is refreshed in
  `verifier/fixtures/v01/`.
- No A=28 proving was performed; `ram_log_words = 20`.

### Metering note (F-27)

The earlier shim-only entry step count was removed by F-27 together with the
rust guest meter; receipt `v=2` carries no `steps_used`/`step_limit`/`max_cycles`.
No guest step/cycle counter exists; host admission and verifier policy use the
proof's public padded `T` (`log_t`).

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
