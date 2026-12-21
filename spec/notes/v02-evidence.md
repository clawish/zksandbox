# V-02 evidence — vector-driven conformance gate

Non-normative acceptance evidence for `spec/zksandbox.md` §7 V-02 / task
`tasks/verify/V-02-tasks.md`. Slices: V-02a `2c54c61`, V-02b `a1f9980`, V-02c
in the commit that adds this note.

## Single documented command set

```bash
node --test compiler/tools/vector-loader.test.mjs
node compiler/tools/vector-loader.mjs
(cd compiler && cargo test --locked -p zkvm-runtime)
(cd compiler && cargo test --locked -p zkvm-subset --test vector_runner)
node compiler/tools/vector-runner.mjs
```

All five commands exit 0 locally and are wired into the `vectors` job in
`.github/workflows/ci.yml`.

## Loader / exhaustive coverage (V-02a)

`compiler/tools/vector-loader.mjs` is the one shared loader used by the F-07
runner, the execution adapter, and the `zkvm-runtime` tests (the Rust tests
invoke `--json` through `compiler/crates/zkvm-runtime/tests/support/mod.rs`).

Loaded corpus: **102 cases** across all seven classes — float-edge 37, string
17, control 7, slot 3, reject 19, determinism 2, limits 17. It validates schema
fields (rejecting undocumented fields so no second expectation format can
appear), input bytes/path, seed hex, effective limits, `expected_status`,
`expected_output_hash`, and reject `rule`/`expected_line`/`expected_column`.
It fails on any missing/unreadable/malformed/duplicate/unaccounted case and on
missing/stale/duplicate/malformed coverage mapping.

`vectors/coverage.json` accounts for all 102 cases:

- **76 runtime** — exercised directly through `zkvm-runtime` APIs with loaded
  expectations: 37 float-edge (`rt5a.rs`), 17 string, 3 slot, 2 determinism,
  17 limits, 2 control (`rt_vectors.rs`).
- **24 explicit gaps** — not counted as passed:
  - 19 reject vectors are compile-time JS-B1…JS-B19 rejects validated by
    `zksandbox check-vectors` / the F-07 reject class (no runtime API path).
  - 5 control vectors (`control-break-continue`, `control-closures-loop`,
    `control-loop-sum`, `control-rest-spread`,
    `control-switch-fallthrough`) are stage-3 lowering/control-flow semantics;
    no direct `zkvm-runtime` API path exists for them.

## Vector-driven runtime tests (V-02b)

- `compiler/crates/zkvm-runtime/tests/rt_vectors.rs` loops every coverage
  `runtime` vector from the shared loader and asserts the loaded status and
  `expected_output_hash` (SHA-384 domain-separated) against the actual runtime
  API result; it asserts `executed == 78`.
- `rt5a.rs` loops all 37 float-edge scripts, extracts/evaluates each numeric
  expression from the vector's `script.js` (`support::eval_float_vector`), runs
  the runtime `number_to_string`, and compares the hash to the loaded
  `expected_output_hash`.
- String/slot/limits/control drivers extract their literal inputs from the
  vector script (`support::string_literals`/`number_literals`) and execute the
  runtime primitives; hand-copied vector hashes/statuses/messages were removed
  from `rt2.rs`/`rt3.rs`/`rt4.rs`/`rt5a.rs`/`rt5c.rs`. Remaining direct-message
  assertions are API-only unit tests (fault table/limits/step0/UTF-8/JSON API
  edges) without vector copies.
- `readInput()`/`__seed()`: runtime tests call `Runtime::read_input()` and
  `Runtime::__seed()` directly with the loaded `determinism-readinput` input
  bytes and `slot-seed-idempotent` seed and match the vector hashes. The
  F-07 adapter's literal substitution for `readInput()`/`__seed()` is
  explicitly disclosed in `vectors/coverage.json` notes and is **not** counted
  as runtime binding coverage.

Runtime test results (all green): `rt_vectors` 2/2, `rt1` 5/5, `rt2` 5/5,
`rt3` 8/8, `rt4` 7/7, `rt5a` 4/4, `rt5b` 3/3, `rt5c` 4/4, `rt6b` 1/1.

## Gate behavior and CI (V-02c)

- Runner/adapter use the shared loader; strict F-07 command remains gap-free:

```text
COVERAGE: total=102 runtime=78 gaps=24
== float-edge: total=37 pass=37 fail=0 gap=0
== string: total=17 pass=17 fail=0 gap=0
== control: total=7 pass=7 fail=0 gap=0
== slot: total=3 pass=3 fail=0 gap=0
== reject: total=19 pass=19 fail=0 gap=0
== determinism: total=2 pass=2 fail=0 gap=0
== limits: total=17 pass=17 fail=0 gap=0
TOTAL: total=102 pass=102 fail=0 gap=0
RESULT: PASS (100/100)
```

- Loader negative tests (`node --test compiler/tools/vector-loader.test.mjs`,
  6/6 pass) cover missing case/script/input, malformed JSON/schema/undocumented
  field/bad limit/bad reject rule, duplicate case name, unaccounted case/class,
  missing coverage file, missing/stale/duplicate mapping, and a newly added
  vector without mapping.
- Runner negative tests (`cargo test -p zkvm-subset --test vector_runner`,
  12/12 pass) cover wrong expected hash (stale expectation) and status, missing
  and malformed case.json, reject wrong rule/location, missing/empty class,
  adapter gap non-zero, compile-only non-acceptance, `--allow-gaps` refusal,
  missing/stale/missing-file coverage mapping, duplicate case name, removed
  vector leaving stale mapping, unreadable/missing input, and unaccounted
  case.json.
- `vectors` CI job runs loader tests, `cargo test -p zkvm-runtime`,
  `cargo test -p zkvm-subset --test vector_runner`, and the strict runner.


**F-27 update (2026-12-20):** step-limit and cycle-budget vectors retired; corpus is now 100 vectors (76 runtime, 24 explicit gaps), strict runner 100/100.

**F-33 update (2026-12-21):** added two array-shape JSON vectors (`string-json-array-record`, `limits-array-shape-mismatch`); corpus is now 102 vectors (78 runtime, 24 explicit gaps), strict runner 102/102. Loader class counts: float-edge 37, string 18, control 7, slot 3, reject 19, determinism 2, limits 16.
