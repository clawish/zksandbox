# V-03 evidence — independent oracle and semantic differential

Non-normative acceptance evidence for `spec/zksandbox.md` §7 V-03 / task
`tasks/verify/V-03-tasks.md`. Slices: V-03a `e8c7bfe`, V-03b `7cef2ba`, V-03c
in the commit that adds this note.

## One documented gate command

```bash
node compiler/tools/v03-gate.mjs
```

Also wired into `.github/workflows/ci.yml` as the `v03` job (pinned Node
26.12.1 + parser `npm ci`) together with the negative/differential tests:

```bash
node --test compiler/tools/v03.test.mjs
node compiler/tools/v03-gate.mjs
```

Local result:

```text
ORACLE: oracle_true=39 pass=39 fail=0 gaps=0 out_of_scope=63
DIFF == softfloat/float-edge (spec oracle): 37
DIFF == UTF-8/string standard intersection (Node V8): 10
DIFF == fault/limit status mapping (spec table): 19
DIFF == arrays/shapes/canonical JSON: 1
DIFF == control/arrays/sort (Node V8): 7
DIFF == slot/seed/output paths (Node V8): 3
DIFF == determinism/output paths (Node V8): 2
DIFF SKIP string-byte-indexing-utf8 [string]: pinned UTF-8 byte indexing is not JS UTF-16 string indexing
DIFF SKIP string-byte-length-utf8 [string]: pinned UTF-8 byte .length differs from JS UTF-16 .length
DIFF SKIP string-byte-length-widths [string]: pinned UTF-8 byte .length differs from JS UTF-16 .length
DIFF SKIP string-case-mapping [string]: pinned Unicode version tables; Node/V8 host Unicode version is host-dependent
DIFF REFS: {"node_v8":22,"spec_oracle":39,"spec_fault_limit":19,"spec_shape_canonical":1}
DIFFERENTIAL: non_reject=83 covered=79 skipped=4 reject_out_of_scope=19 fail=0
RESULT: PASS (oracle 39/39, differential 77/81 covered, 4 explicit skips)
```

## V-03a — independent vector oracle

`compiler/tools/vector-oracle.py` is standalone (no JS engine, no
zkvm-runtime/lowering/adapter code) and reads the corpus through
`compiler/tools/vector-loader.mjs --json`. It derives output bytes from the
pinned laws and only then compares the derived SHA-384 hash with
`expected_output_hash`; `oracle_output` is never used as input.

- Exact-rational implementation of annex A.3 `Number::toString` plus a small
  independent binary64 literal/arithmetic expression evaluator for all 37
  `float-edge` oracle vectors.
- Independent JS string-literal UTF-8 decoder for the 2 oracle-true `string`
  vectors (`string-ascii-hello`, `string-utf8-arche`).
- Result: **39 `oracle: true` cases: 39 pass, 0 fail, 0 gaps**. The **63
  `oracle: false`** vectors are listed as out of scope and never counted as
  oracle passes.
- Negative test (`compiler/tools/v03.test.mjs`): a temp corpus copy with one
  stale `expected_output_hash` fails with 38 pass / 1 fail and reports the
  independently computed hash (not the planted expected value).

## V-03b — extended semantic differential

`compiler/tools/semantic-differential.mjs` compares actual stage-3 lowered
WASM artifact behavior (executed in Node/V8 WebAssembly through the vector
adapter) against independent references; the runtime under test is never used
as its own expectation.

Covered families (77/81 non-reject vectors, 0 failures):

| Family | Reference | Count |
|---|---|---:|
| softfloat/float-edge | V-03a independent spec oracle | 37 |
| UTF-8/string standard intersection | Node/V8 native JS + host shim | 10 |
| fault/limit status mapping | annex C.2 / §4.3 spec fault+limit tables | 19 |
| arrays/shapes/canonical JSON | pinned optional-field shape law | 1 |
| control/arrays/sort | Node/V8 native JS + host shim | 7 |
| slot/seed/output paths | Node/V8 native JS + host shim | 3 |
| determinism/output paths | Node/V8 native JS + host shim | 2 |

Reference checks executed: Node/V8 22, spec oracle 39 (37 float + 2 string
literals also cross-checked under Node), spec fault/limit 19, spec shape 1.
The `limits-uncaught-throw` message is extracted from its vector script rather
than copied.

Explicit skipped host-dependent cases (4, listed and **not counted as passed**):

- `string-byte-indexing-utf8` — pinned UTF-8 byte indexing is not JS UTF-16 indexing.
- `string-byte-length-utf8` — pinned UTF-8 byte `.length` differs from JS UTF-16 `.length`.
- `string-byte-length-widths` — same UTF-8 byte-length divergence.
- `string-case-mapping` — pinned Unicode-version tables; Node/V8 host Unicode version is host-dependent.

The 19 compile-time `reject` vectors are reported as out of scope for runtime
differential (`non_reject_total=83 = covered 79 + skipped 4`; `102 = 83 + 19`).

## Tests

`node --test compiler/tools/v03.test.mjs` — 4/4 pass: oracle positive,
oracle stale-hash mismatch negative, differential coverage/skip/reference
assertions, and the one-command gate (`--allow-gaps` refused).


**F-27 update (2026-12-20):** two retired metering limit scenarios removed; differential is 77/81 covered with 4 explicit skips (oracle 39/39 unchanged).

**F-33 update (2026-12-21):** added `string-json-array-record` (Node/V8 reference) and `limits-array-shape-mismatch` (spec fault R-01) vectors; differential covers 79/83 non-reject with 4 explicit skips (oracle 39/39 unchanged).
