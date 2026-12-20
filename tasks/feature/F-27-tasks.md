# F-27 — Remove guest metering; charge public padded T (2026-12-20(e))

Status: **DONE 2026-12-20/21 — all slices 27.1–27.4 complete; evidence `spec/notes/t-cost-metering-removal.md`.**
Normative references: `spec/zksandbox.md` §1.1, §3.3, §3.3.1, §3.5, §3.7,
§3.8, §4.3 and changelog 2026-12-20(e); `spec/language/js.md` §4, §5, annex D.
This brief is instructions; the spec is the contract.

## Job

Delete the module's guest metering layer and depend on the proof's public
padded trace length `T` for cost/capacity. This is our wrapper design, not OM
core. Host executes/traces first; once `T` is known it admits `(A,T)` against
its prover memory/scratch and refuses pre-proof with an out-of-model failure
(no receipt) if insufficient; another host with enough capacity may prove the
same run. No per-op `zkrt_op`, no guest step/cycle counters, no `steps_used`,
`step_limit`, `max_cycles`, `STEP_LIMIT`, or cycle-budget outcomes.

Keep semantic cheap limits in guest: `run_memory_limit`, `max_call_depth`,
`max_output_bytes` (statuses `MEMORY_LIMIT`, `CALL_DEPTH_LIMIT`,
`OUTPUT_LIMIT`). Keep proof/public-output semantics unchanged.

## Slices

- [x] **F-27.1 — contract + format cleanup.**
  - Bound input region layout becomes `u64be(len(artifact)) || artifact ||
    u64be(len(input)) || input || seed(32) || u64be(run_memory_limit)` only;
    remove `step_limit` and `max_cycles` from `Step0`/region parsers and `IO-B5`.
  - Receipt removes `step_limit`, `max_cycles`, `steps_used`; keeps
    `run_memory_limit`; update canonical receipt/claim schemas, status map
    (retire exit code 5 / `STEP_LIMIT`, keep other numeric codes), `VR-B7`,
    `VR-B8` memory-only, native derivations, and all serializers/parsers
    including `zkvm-receipt`, `zkvm-backend`, `zkvm-registry`, verifier wasm.
  - Attested output becomes `u64be(outbound_len) || outbound_bytes ||
    result_bytes` (remove 8-byte `steps_used` header); update `VR-B9` header
    checks, fixtures, and evidence. Apply the spec version-bump rule for the
    changed layout/status map and document the chosen format version.
  - Determinism law/inputs become `(artifact_hash, input_hash,
    run_memory_limit)`; remove stale `step_limit`/`max_cycles`/`steps_used`
    references from active docs/tests.
- [x] **F-27.2 — runtime/bridge de-metering.**
  - Remove `zkrt_op` injection from bridge emitters (`generic.rs`, fast/stack
    paths, mapping if any), remove `zkrt_op`/`zkrt_steps_used`/`step_limit`/
    `max_cycles` from runtime-abi and runtime `Step0`/`Runtime`; delete the guest
    `cycle_cost`/`cycle.rs` table and step/cycle counters.
  - Keep memory-limit, call-depth and output-limit checks and their outcome
    documents; remove `STEP_LIMIT`/`cycle budget exhausted` paths and exit code
    5 emission. Guest emits only outbound/result bytes.
  - Update `images/*/runtime_shim.c`, `runtime-abi`, `zkvm-runtime`, bridge
    tests, and integration tests; remove obsolete step/cycle metering unit
    tests and add checks that no metering call/instruction is emitted.
- [x] **F-27.3 — host admission + verifier T policy.**
  - Host/VM executes/traces with bounded trace storage/scratch; computes `T`;
    admits `(A,T)` against `prover.max_memory_bytes` and scratch. If it cannot
    fit, return documented out-of-model resource refusal with **no receipt**
    (not `STEP_LIMIT`). Another host with enough capacity can prove the same
    run. Remove `max_cycles` from `om`/SDK run inputs/region/CLI docs.
  - Make `T`/`log_t` available as the public cost parameter; optional verifier
    policy check `T <= policy_max_T` (using proof `log_t`); never trust a
    host-reported cost/steps field. Update `zkvm-backend`/registry/verifier
    rules and gas/cost docs: charge by padded `T`.
- [x] **F-27.4 — vectors, fixtures, gates, evidence.**
  - Remove/retire step-limit and cycle-budget limit vectors (and their
    expectations/status entries); keep memory/call-depth/output limit cases;
    update vector coverage counts, oracle/fuzz matrices, F-08 fixtures/verifier
    hashes and release-gate expectations. Keep historical notes/changelog
    references intact.
  - Add `spec/notes/t-cost-metering-removal.md`: before/after measured real
    cycles and padded `T`, proof bytes/RSS/wall on hello, complex text,
    float-math loop, numberToString; verify no guest `zkrt_op` remains; test
    resource-refusal-no-receipt path; record fixture/image hashes and gate
    results.
  - Update `TASKS.md`/`tasks/PLAN.md` and close F-27 when all gates pass.
    Coordinate with F-26.6 (same runtime/image rollout; no M macro changes
    here). If a spec/implementation conflict appears, report it rather than
    weakening the ruling.

## Constraints

- Do not remove memory/output/call-depth semantic limits.
- Do not move semantic computation/float/string work to the host; only the
  metering policy is removed.
- No fake receipts for host resource failures; they are out-of-model with no
  receipt, like other pre-proof failures.
- Preserve historical evidence/receipt formats by versioning, never by
  silently reinterpreting them.
