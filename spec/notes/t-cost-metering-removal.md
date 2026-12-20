# F-27 — removing guest metering; charging public padded `T`

**Status:** DONE 2026-12-20/21 (slices 27.1–27.4). This note records the
contract/format change, de-metering implementation, host admission/verifier
policy, vectors/fixtures/gates and measured before/after evidence.

## 27.1 Contract/format (`v=2`)

The receipt `v` bump follows the spec version rule because the bound input
layout and the status map changed; historical `v=1` receipts are rejected
`VR-B4`, never silently reinterpreted. New receipt **`v=2`** has nine fields:

`{v, image_id, artifact_hash, seal, input_hash, run_memory_limit, output_hash,
status, outbound_requests}`

- Bound input region is `u64be(len(artifact))||artifact||u64be(len(input))||input||seed(32)||u64be(run_memory_limit)`
  (removed `step_limit` and `max_cycles`).
- Receipt removed `step_limit`, `max_cycles`, `steps_used`; `run_memory_limit`
  stays and is checked `VR-B8` against the region.
- Status map is nine values (`OK=0, ARRAY_BOUNDS=1, SHAPE_MISMATCH=2,
  STRING_BOUNDARY=3, UNCAUGHT=4, MEMORY_LIMIT=6, CALL_DEPTH_LIMIT=7,
  OUTPUT_LIMIT=8, INTERNAL_FAULT=9`); exit code 5 / `STEP_LIMIT` is retired.
  `Status::ALL`/`from_exit_code` reject 5.
- Attested output is `u64be(outbound_len)||outbound_bytes||result_bytes`
  (8-byte header; no `steps_used`). `VR-B9` checks the 8-byte header/length;
  native derivation still checks `VR-B2/B5/B6/B7/B8`.
- Updated `zkvm-runtime::Step0/Runtime`, `zkvm-receipt` region/receipt/attested
  codecs and verification, `zkvm-registry` dispatch/IO-B5, `zkvm-backend`,
  `verifier/src` and the F-08 browser/Node verifier wasm. Determinism law inputs
  are `(artifact_hash, input_hash, run_memory_limit)`.

## 27.2 Runtime/bridge de-metering

- Removed bridge `zkrt_op` injection from `zkvm-bridge` generic emission; call
  depth enter/leave remains (`zkrt_enter_call`/`zkrt_leave_call`) and
  `zkrt_memory_limit_fault` remains.
- Deleted `zkvm-runtime/src/cycle.rs` and all `cycle_cost`/`CYCLE_COST_TABLE`
  exports; removed `Step0/Runtime` step/cycle counters, `charge_step`,
  `charge_cycles`, `charge_op`, `charge_op_boundary`, `STEP_LIMIT`,
  `MSG_STEP_LIMIT`, `MSG_CYCLE_BUDGET`, `trip_step_limit`/`trip_cycle_budget`.
- Removed metering from all `images/*/runtime-abi` crates (`zkrt_op`,
  `zkrt_steps_used`, `zkrt_cycles_used`, `zkrt_step_limit`, `zkrt_max_cycles`,
  libm/bigint/number-format charge loops) and updated `images/*/runtime_shim.c`
  and `package.py` for the v2 region/envelope. `test_runtime_integration.py`
  now asserts real input/seed/slot/output semantics and retained
  memory/call-depth/output faults with no guest meter.
- Lowering (`compiler/tools/lower/lower.mjs`) removed loop step/cycle counters
  and `STEP_LIMIT` outcomes while keeping memory/call-depth checks. Vector
  adapter/loader/runner/differential removed `step_limit`, `max_cycles`,
  `STEP_LIMIT` and the two retired limit vectors

## 27.3 Host admission + verifier policy

- `om-sdk::prove_with_budget` (and `zkvm-backend::prove_with_budget`) executes/
  traces first, learns public padded `T`, then calls
  `HostProverConfig::admit(A,T)` against `prover.max_memory_bytes`; refusal is
  `SdkError::Resource`/`OutOfModelCategory::Resource` with the explicit
  out-of-model log and **no proof/receipt/status**. The normal `prove` path has
  no cap; another host with a larger budget can prove the same run.
- `om prove` gained optional `--max-memory-bytes <n>` (host proving config, not
  a receipt field); `max_cycles` was removed from `om`/SDK/prover/backend inputs
  and CLI help. The VM retains only an internal host-side trace storage guard.
- Optional verifier policy `T <= policy_max_T` uses the proof-authenticated
  `statement.t`/`log_t` (`verify_receipt_with_policy`,
  `zkvm-backend::verify_entry_with_policy`, `verifier::verify_seal_with_policy`),
  returning `POLICY-T`; no host-reported cost/steps field is trusted.

## 27.4 Evidence and measurements

### Before/after workload measurements

Production-like A=24 runtime images (`images/js-v1` build recipe with
`ZKVM_SCRIPT` temp scripts, `provable-120`/`ligerito`/`sha384`, `om prove`
production profile; same host). "Before" uses detached commit `01a47d7`; its
old `max_cycles` guest budget was raised to 10,000,000 for text/float so the
old meter completed instead of halting `STEP_LIMIT` (that halt itself is the
removed behavior). Real cycle counts are unpadded VM trace lengths; proof bytes
are the encoded OMPF blob; RSS is peak `/usr/bin/time -v` KiB; wall seconds.

| workload | side | real trace slots | padded `T` | proof bytes | RSS KiB | wall s |
|---|---|---:|---:|---:|---:|---:|
| hello | before | 8,211 | 16,384 | 287,822 | 2,163,908 | 10.70 |
| hello | **after** | **6,498** | **8,192** | **246,254** | **2,161,468** | **7.58** |
| complex text (`trim`/`replace`/concat) | before | 96,602 | 131,072 | 449,614 | 2,253,100 | 14.23 |
| complex text | **after** | **14,599** | **16,384** | **287,806** | **2,176,216** | **9.11** |
| float-math loop | before | 50,284 | 65,536 | 391,102 | 2,207,216 | 10.65 |
| float-math loop | **after** | **24,556** | **32,768** | **336,670** | **2,183,500** | **9.35** |
| numberToString | before | 12,322 | 16,384 | 284,878 | 2,170,372 | 8.69 |
| numberToString | **after** | **7,739** | **8,192** | **245,086** | **2,163,012** | **9.36** |

All four after workloads exit 0 under the pinned profile and verify with
`om verify`; the removed meter no longer charges huge synthetic per-op costs.
The measured padded `T` is the cost/ceiling: after runs drop one or more
power-of-two padding steps on hello/text/numberToString and one on float.

### No `zkrt_op` / resource refusal / gates

- `zkvm-bridge` test `runtime_abi_emission_has_no_guest_metering_call` emits a
  runtime-ABI module and asserts no `zkrt_op`/`zkrt_steps_used`/
  `zkrt_step_limit`/`zkrt_max_cycles` call is emitted; runtime integration
  passes with real input/seed/slot/output and memory/call-depth/output faults.
- Resource refusal: `om prove ... --max-memory-bytes 1` refuses after execution
  before proof, prints `out-of-model host failure: prover.max_memory_bytes
  exceeded before proving: ... no proof and no receipt produced`, writes no
  proof/receipt, and fails nonzero (`om/tests/cli.rs::
  prove_with_insufficient_host_memory_refuses_pre_proof_without_receipt`).
  `zkvm-backend` maps it to `OutOfModelCategory::Resource`; receipt carries no
  host cost field. Optional `POLICY-T` test verifies `T > policy_max_T` refusal.
- F-07 vectors: retired `limits-step-limit` and `limits-cycle-budget`; remaining
  limits memory/call-depth/output retained. Corpus **100 vectors** (76 runtime,
  24 explicit gaps); loader tests 6/6; strict runner **100/100** guard-free.
- V-03 oracle **39/39**; semantic differential **77/81 covered** + 4 explicit
  skips (2 retired metering scenarios removed).
- V-04a boundary fuzz **2,420 cases** at F-27 (2,416 after F-26.6 fixture refresh); V-04b **14,968 checks** (step/cycle
  categories removed); 0 skips.
- F-08 fixtures refreshed for receipt v2 / new envelope: `ok` T=64, 53,998 B
  proof, 108,620 B receipt; `internal_fault` T=1024, 148,614 B proof, 297,864 B
  receipt. `verifier.wasm`: 756,056 B, sha256
  `a196095121f7d95ee87cd7de7f184051cc25715682ddcab65969ee0957ec2d00`;
  Node/browser **20/20** (VR-B1…B9), dep-check/bundle-scan PASS.
- Low-A V-01 image (`images/js-v1-a20`) rebuilt for v2 region/envelope:
  `image_id=71601d387513f69356841b2e485912a01be51a515f673382e1a55a865f08e37a232cd7a00d080dbb3a1f794e9656653d`,
  `artifact_hash=0f997bb0d3b54be6c530ff6e80f5e228b41967d7dcbd270a47a63446e9b19de807b36479f2f0af6fcfd0c341c9622bfb`,
  T=2048, proof 194,678 B; `verifier/fixtures/v01` and
  `spec/notes/v01-evidence.md` refreshed; V-05a matrix line PASS
  (121 total, 41 matrix, 20 malformed, 60 fuzz, cross-verifier
  wasm+host+backend).
- V-02/V-03/V-04/V-05 release-gate expectations updated to the new counts;
  `verifier/check-deterministic.sh` PASS after commit; no layout, witness
  columns/fields, `backend.id`/wire-format change or new A24 production image
  pin; F-26.6 remains next.
