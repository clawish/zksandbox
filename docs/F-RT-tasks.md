# F-RT — runtime library task split

Date: 2026-12-18. Source of truth for the runtime slice order. Each slice is ≤1
commit with tests; do not tick a slice before its test is green and `TASKS.md` updated.
Runtime crate: `compiler/crates/zkvm-runtime/` (WORK-ORDER file tree). Every value the
output depends on is computed in-runtime; no host-supplied builtins/slots/floats.

## Status
- **RT-1 DONE** (`compiler/crates/zkvm-runtime/`): see `tests/rt1.rs` (parsing/malformed sizes, heap bounds + reserved 0 + pinned MEMORY_LIMIT reasons, step/cycle halt outcomes, ten-status map + exact outcome bytes, step-0 copy invariant).
- **RT-2 DONE** (`tests/rt2.rs`): readInput/__seed/idempotent hex, output.write ordering, in-runtime SHA-256 KAT abc, outbound.request canonical append order, literal closed-slot dispatch, R-17 byte-exact. **RT-3 next.** RT-3..6 open.

## RT-1 — entry, memory64 ABI, meters, status skeleton
- Runtime entry called by the artifact with the input region: parse
  `len(artifact)|artifact|len(input)|input|seed(32)|step_limit|run_memory_limit|max_cycles`
  (all u64be as in zksandbox §3.5); reject malformed sizes.
- Deterministic heap/allocator inside memory64 runtime memory; reserved address 0
  invariant; respect `run_memory_limit` and report `MEMORY_LIMIT` with pinned message
  (`memory limit exceeded` / `allocation size overflow`).
- Step counter (one increment per wasm-instruction boundary) + `step_limit` halt.
- Conservative software cycle counter: charge each wasm op/runtime call from the bridge's
  pinned cycle-cost table; next charge over `max_cycles` halts cleanly with
  `STEP_LIMIT` + `cycle budget exhausted` (no hardware CSR required; actual trace cycles
  ≤ charged cycles).
- Outcome document/exit-code/status skeleton: all ten status values and pinned error
  messages path; deterministic serialization.
- **Acceptance:** unit tests for input parsing, limits, heap bounds, step/cycle halt and
  outcome bytes; no artifact/host reads outside the input region at step 0.

## RT-2 — I/O + slot ABI
- `readInput`, `__seed` (64 lowercase hex, idempotent), `output.write`,
  `crypto.sha256` (KAT abc), `outbound.request` append order, literal-only `__call`
  dispatch against the closed slot table; all data in runtime memory.
- **Acceptance:** `slot/` vectors pass against the runtime implementation; fault R-17
  message byte-exact.

## RT-3 — UTF-8 strings
- byte length/indexing, slice/substring alignment (constant reject, dynamic
  `STRING_BOUNDARY`), split (non-empty sep), replace/replaceAll `$` patterns,
  trim/trimStart/trimEnd exact Unicode whitespace, repeat, padStart/padEnd, at,
  codePointAt, includes/indexOf/startsWith/endsWith, concat/toString/valueOf,
  `String.fromCodePoint`.
- Pinned Unicode case-mapping tables (annex B.4; Final_Sigma, ß→SS, İ→4 bytes, ﬁ→FI).
- **Acceptance:** string/vector families pass; multibyte boundary cases byte-exact.

## RT-4 — arrays, records, canonical JSON
- dynamic arrays: bounds (`ARRAY_BOUNDS`), push/pop/growth, `for..of`,
  map/filter/forEach/some/every/find/findIndex/reduce with `(el,index,array)`, stable
  merge sort with pinned comparator.
- static shape checks at runtime (`SHAPE_MISMATCH`), optional fields serialize as null,
  canonical `JSON.parse`/`JSON.stringify` key order (annex B.3), `Object.assign` merge,
  JSON nesting depth 64 (R-21), cyclic stringify (R-08).
- **Acceptance:** `control/` + shape/JSON vector coverage green.

## RT-5 — math, conversions, floats, faults
- Math whitelist + constants; Number/String/Boolean/parseInt/parseFloat; exact
  shortest-roundtrip `numberToString`; softfloat library pinned by `softfloat.hash`
  (no host FPU; canonical NaN `0x7FF8000000000000`); precompile and soft paths
  byte-identical.
- `Error`/throw/try/catch/finally; fault table annex C.2 messages byte-exact; all ten
  status exit codes.
- **Acceptance:** `float/` + `limits/` vectors (reachable) pass; f64 ELF legs enabled;
  no host-state dependence.

## RT-6 — hello artifact, F-04.4 measurements, vector execution
- Build a minimal hello-world runtime artifact/image through the AOT pipeline; measure
  (a) startup cycles before first script step, (b) cycles per runtime step with `om run`;
  write `docs/runtime-costs.md` numbers and update TASKS/F-04.4.
- Wire executable adapter for F-07 vector runner: all seven classes can assert
  `expected_output_hash` + `expected_status`.
- **Acceptance:** reproducible commands + raw numbers; F-04.4 report complete; F-07 can
  execute the corpus against the runtime.
