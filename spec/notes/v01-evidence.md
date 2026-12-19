# V-01 evidence — end-to-end artifact pipeline (low-A A=20)

Non-normative acceptance evidence for `spec/zksandbox.md` §7 V-01 / task
`tasks/verify/V-01-tasks.md`. Commits: V-01a `64b5eca`, V-01b `8902547`,
V-01c docs/CI in the commit that adds this note.

## Command

```bash
node verifier/v01-e2e.mjs
```

The harness creates and removes a private temp dir, builds the real low-A image
via `images/js-v1-a20/build.sh` (script → `lower.mjs` → canonical WASM → RV64I
ELF → keygen/manifest), packages the §3.2 artifact and §3.5 bound region with
`V-01 input` and seed `000102…1f`, runs real `provable-120` proving, derives a
canonical §3.3 receipt from the actual proof/instance/claim tuple, and verifies
with `om verify`, `zkvm-backend::verify`, and shipping F-08 `verifier.wasm`.
It also supplies changed output bytes and asserts `VR-B6`.

## Captured result (local 12 GiB WSL host, 2026-12-19)

```json
{
  "image_id": "721817240212adf4e2ad230173a1a95d9268791d79f0aba2117ca589b84c93bf798a0bbb8fa69695756e9d65e976b200",
  "compiler_image": "1123af4f83bcad3919d5c28ea1b7a42a74ffba31ce40da26e80252c9f7d1b80422b4e844d7e6bdf95344b84623171472",
  "artifact_hash": "6bb70921006ec91533efd5c9993d1c82e0a31aa23fdd9c2f53160c67b59d9a5b1025eea6ea8cb229bbe2c2d7e78e78ee",
  "input_hash": "eee2d140adcda91f5e31ca9615398bbb88d77b04f846efb703f91caeb2799a46e4450c868f14dc8a697f558d9d1d7b5c",
  "output_hash": "f7b380da03a6bcf88bdd66d442589bc535224dd61004f8c598e48ab3722beb9d065063a533301ad8b46345c28970282b",
  "program_output_hex": "68656c6c6f",
  "status": "OK",
  "steps_used": 122,
  "step_limit": 10000000,
  "run_memory_limit": 4194304,
  "max_cycles": 1048576,
  "backend_T": 1048576,
  "exit_code": 0,
  "proof_bytes": 570918,
  "proof_sha384": "0ce9eaf5518ff7ec2503b63ed4a055978e5c2a62b613494d7a2a1577c20de3d439a5af695a3bcc9a6c45b51b911de494",
  "instance_sha384": "2291fff5573ad1d0d3d43fc08faf5beab187c946456ae3367e8bb5b71fde1dfee3fffd70c9b18914a6adc2c886cc024c",
  "receipt_bytes": 1142427,
  "receipt_sha384": "b53bc3eef10ffa4a7a51ab4d684f48ca269ae7051d263516e99742c7925a50c4317d8ecb403f2e21e7d6eca8fb3b0e53",
  "om_verify": "OK",
  "zkvm_backend_verify": "OK input_len=15147 output_len=671 exit_code=0",
  "f08_verifier": "OK seal verified",
  "tamper_output_reject": "VR-B6 supplied output bytes do not hash to output_hash"
}
```

Key acceptance points:

- The backend public output is the 10-field canonical claim tuple (671 bytes;
  receipt seal is the real 570,918-byte `OMPF` proof from `om prove`); raw
  program output `hello` is kept separate for `output_hash`/consumers.
- Receipt field values are derived from the actual claim tuple/instance and
  proof/seal, not copied constants.
- Both verifiers accept the real receipt; changed output bytes reject with
  exact `VR-B6`.
- No A=28 proving was performed; `ram_log_words = 20`.

### Metering limitation (important)

`steps_used = 122` in this V-01 fixture is **not** the §4.3 per-wasm-op runtime
step counter. The minimal `images/js-v1-a20/runtime_shim.c` counter increments
once at runtime entry and once per SHA-384 block compression (`118` artifact
blocks + `1` input + `1` output + `1` outbound + `1` entry = `122`). It is
self-counted in-guest (not the backend's `T`) and is sufficient for V-01 claim
plumbing, but it is **not** production runtime metering: `step_limit` is only
compared at those shim boundaries and `max_cycles` is not enforced over the
lowered script's execution. Real runtime step/cycle metering and limit
enforcement must be covered by `V-02`/`V-04` or a real-runtime image; do not
cite `122` as a §4.3 metering result.

## V-01a claim-runtime tests

```text
$ python3 images/js-v1-a20/test_claim_runtime.py
V-01a claim runtime tests PASS: byte-exact canonical tuple, deterministic, input/seed/limit/output field sensitivity
```

The test covers clean A=20 image rebuild, byte-exact canonical tuple output,
repeat determinism, input bytes/seed/run-limit field sensitivity, and a second
real script (`"world"`) through the same lowering→bridge→ELF→keygen→manifest
path to prove `output_hash`/`image_id`/`artifact_hash` sensitivity.

## CI decision

A dedicated `v01` CI job runs the same commands on `ubuntu-24.04`: installs
`clang-20`/`lld-20` and pinned Node 26.12.1 + parser (`npm ci`), builds the
backend release `om`, runs the V-01a claim-runtime tests, and runs
`node verifier/v01-e2e.mjs`. The real low-A proof takes ~1 minute on the local
multi-core host and fits 2 GiB peak RSS, so the job is feasible within a normal
CI timeout (45 min allowance); it remains low-A A=20 only and never attempts
A=28.
