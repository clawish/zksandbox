# vectors/ — conformance vectors

The determinism gate. Every vector is a program + input + expected outcome
(byte-exact). CI runs them in **this repo** (compiler + backend) and in **every
embedding host's CI** against its verifier — one contract, shared truth
(zksandbox.md §7).

| Class | Path | Owned by |
|---|---|---|
| float-edge | `float/` | language/js.md §5, annex A |
| string | `string/` | language/js.md §5, §2.1, §2.8, annex B.3/B.4 |
| control | `control/` | language/js.md §5, annex B.2 |
| slot | `slot/` | language/js.md §5 + zksandbox.md §3.5 |
| reject-cases | `reject/` | language/js.md §3 — one case per rule **JS-B1…JS-B19** |
| determinism | `determinism/` | zksandbox.md §4 — cross-implementation byte-identity |
| limits | `limits/` | language/js.md §4 + annex C.2 — defined outcomes and status values |

Annex D **extension vectors** (2.0.0 manifests only — `map-set`, `bigint`, `libm`, `number-formats`, `f20-json-number`, with their `*-reject` sets) live under [`extensions/`](extensions/README.md). The v1 loader/gates above see only the seven v1 classes (102 cases); extension gates read `vectors/extensions/`.

**Executable vectors land with P1 compiler code.** This folder ships first as
structure + the harness contract below.

## 1. Harness contract (v0.3)

- Each vector directory holds `case.json` + `script.js` (+ `input.bin` when the case
  has non-empty input).
- `expected_output_hash` = SHA-384 of `output_bytes` under the domain separation in
  zksandbox.md §3.4 — **the only field CI asserts about output**.
- `expected_status` is asserted alongside the hash.
- The oracle field (`oracle_output`) is documentation; the hash is the truth.
- Reject vectors: `{ name, class, rule, script }` → compile MUST fail citing that exact
  rule ID **and** a location.
- Adding a rule to a language spec REQUIRES adding its reject vector in the same
  commit. Adding a runtime fault or a status value to a language spec REQUIRES adding
  its `limits` vector in the same commit. A rule without a vector is not enforced.

## 2. `case.json` schema

**This file is the single source of truth for the case schema.** Other specs reference
it and do not restate it.

```jsonc
{
  "name": "float-0.1-plus-0.2",     // unique within its class
  "class": "float-edge",            // one of the seven classes above
  "rule": null,                     // reject cases only: "JS-B7"
  "script": "script.js",            // relative path
  "input": "input.bin",             // relative path to raw input_bytes; omit for empty input
  "seed": "0000…00",                // 64 lowercase hex chars = 32 bytes; omit for all-zero
  "run_memory_limit": null,          // optional; null = image manifest ceiling
  "max_output_bytes": 50,            // optional; harness override for output-cap vectors
  "expected_status": "OK",          // OK | ARRAY_BOUNDS | SHAPE_MISMATCH | STRING_BOUNDARY
                                    // | UNCAUGHT | MEMORY_LIMIT
                                    // | CALL_DEPTH_LIMIT | OUTPUT_LIMIT | reject
  "expected_output_hash": "9f86…",  // 96 lowercase hex; omitted for reject cases
  "oracle": true,                   // is this vector inside the oracle's scope? (§3)
  "oracle_output": "0.30000000000000004"  // documentation only, never asserted
}
```

Field notes:

- `input` is a **path to raw bytes**, not inline JSON — byte-exactness is the point.
  Bytes MUST be well-formed UTF-8 (`IO-B1`).
- `seed` is required for any case touching `__seed()`; omit it only when the program
  does not read the seed, in which case the harness supplies 32 zero bytes.
- `expected_status` is asserted alongside the hash. A case expecting a non-`OK` status
  asserts the committed **outcome document** hash from language/js.md §4.3.
- `memory_limit` may only lower the image ceiling, never raise it (`IO-B5`).
- **Absent ≠ null.** An optional field that does not apply is **omitted** from
  `case.json`, never written as `null` — except `memory_limit`, where `null` is the
  documented sentinel for "use the image ceiling". The same rule governs module-level
  canonical serialization (zksandbox.md §3.4).

## 3. Oracle scope

**The oracle is an independent vector generator, not a JS runtime.** It is a throwaway
reference implementation of the pinned laws that produces `expected_output_hash` values
— for annex A.3 it only needs a correctly-rounded shortest-roundtrip printer; for
canonical JSON it only needs the pinned key order and escaping. No JS engine is adopted
as the reference, and none may become one.

**The oracle applies only to programs in the intersection of provable-JS and standard
JS semantics** — i.e. programs using no shape-freeze-dependent behavior, no
byte-indexing-visible operations, no `__seed()`. Intersection membership is decided
**per vector** by the `oracle: true|false` flag in `case.json`.

`oracle: false` vectors are checked by `expected_output_hash` alone (produced by the
reference implementation of the language spec). This kills false failures and documents
the boundary honestly.

The oracle never applies to: shape-freeze behaviour, byte indexing and string
boundaries, banned constructs, runtime fault messages, limits, status values,
`__seed()`, or `outbound.request`.


## 4. Running the vectors (F-07)

F-07 ships one deterministic command over all seven classes:

```bash
# prerequisites (same pinned versions as CI; see compiler/tool-versions.json)
npm --prefix compiler/tools/parser ci
(cd compiler && cargo build --locked -p zkvm-subset --bin zksandbox)
node compiler/tools/vector-runner.mjs
```

Strict/default mode runs the verified stage-3 execution adapter
(`compiler/tools/vector-adapter.mjs`) without gap allowance. It asserts both
`expected_status` and `expected_output_hash` for every non-reject case (including
caught-fault output), and exact rule ID + source location for every reject case.
It requires all seven classes to exist and total > 0, sorts cases
deterministically, performs no network access, prints per-class summaries plus
explicit per-case failure detail (`name`, `class`, expected/got status, hash, or
rule/location), and exits 0 only when every selected case passes.

Local-development options:

```bash
node compiler/tools/vector-runner.mjs --class limits     # one class; still strict, no gaps
node compiler/tools/vector-runner.mjs --compile-only      # NON-ACCEPTANCE ONLY (exits non-zero)
```

`--allow-gaps` is refused by the runner. `--compile-only` only lowers
non-reject scripts / runs reject diagnostics; it is labelled
`NON-ACCEPTANCE MODE`, does not assert hashes or statuses, and exits non-zero so
it can never count as an F-07 or CI pass. Runner negative tests live in
`compiler/crates/zkvm-subset/tests/vector_runner.rs`. The `vectors` job in
`.github/workflows/ci.yml` runs the same strict command on push/PR with Node
pinned to `compiler/tool-versions.json` (26.12.1) and the pinned parser
installed via `npm ci`.

### Shared loader and conformance coverage (V-02)

`compiler/tools/vector-loader.mjs` is the single loader for the F-07 runner,
the execution adapter, and the `zkvm-runtime` tests. It reads every
`vectors/*/*/case.json` across all seven classes, validates the schema (no
undocumented fields / second expectation format), loads `input` bytes, `seed`,
limits, `expected_status`, `expected_output_hash`, and reject
`rule`/`expected_line`/`expected_column`. It fails on missing, malformed,
unreadable, duplicate, or unaccounted cases and on missing/stale/duplicate
coverage mappings.

`vectors/coverage.json` maps every loaded `class/name` to either:

- `runtime` — exercised through the actual `zkvm-runtime` API, with the
  `path` naming the conformance test; expectations/hashes/status come from the
  shared loader, never copied constants; or
- `gap` — explicitly not counted as runtime coverage, with a required
  `reason`. Current gaps are the 19 compile-time reject vectors (covered by
  `zksandbox check-vectors`) and 5 control-flow vectors executed only by
  stage-3 lowering.

The adapter's `readInput()`/`__seed()` literal rewrite is disclosed and is
**not** counted as runtime binding coverage; the runtime tests call
`Runtime::read_input()`/`Runtime::__seed()` directly with loader inputs/seeds.

Commands (also wired into the CI `vectors` job):

```bash
node compiler/tools/vector-loader.mjs --json       # loader/coverage gate + JSON view
node --test compiler/tools/vector-loader.test.mjs  # positive + negative loader tests
(cd compiler && cargo test --locked -p zkvm-runtime)
(cd compiler && cargo test --locked -p zkvm-subset --test vector_runner)
node compiler/tools/vector-runner.mjs               # strict 100/100, coverage shown, exit 0
```

Evidence: `spec/notes/v02-evidence.md`.


### Independent oracle and semantic differential (V-03)

The V-03 gate is one strict command (no `--allow-gaps`):

```bash
node compiler/tools/v03-gate.mjs
```

It runs two independent checks:

- **V-03a — `compiler/tools/vector-oracle.py`:** standalone from-spec oracle
  (no JS engine, no zkvm-runtime/lowering code, no expected-hash input) over
  every `oracle: true` vector. The current scope is all 37 float-edge cases
  (annex A.3 exact-rational `Number::toString`) plus 2 literal UTF-8 string
  cases = **39/39 pass**, 0 gaps; the 63 `oracle: false` cases are reported out
  of scope, never as oracle passes. Supports `--json`; a stale expected hash is
  a failing mismatch (`compiler/tools/v03.test.mjs`).
- **V-03b — `compiler/tools/semantic-differential.mjs`:** compares actual
  stage-3 lowered WASM artifact behavior against independent references:
  Node/V8 native JS + host shim for standard-intersection programs (control/
  arrays/sort, slot/seed/output, determinism, 10 UTF-8/string cases), the V-03a
  spec oracle for all 37 float-edge + 2 literal string cases, annex C.2/§4.3
  spec fault/limit tables for 19 fault/limit status cases, and the pinned
  optional-field shape law for 1 canonical-JSON shape case. **79/83 non-reject
  vectors covered, 0 failures, 4 explicit host-dependent string skips** (byte
  indexing/byte length/Unicode table version) that do not count as passes; 19
  compile-time reject vectors are out of scope for runtime differential.

Evidence: `spec/notes/v03-evidence.md`.


### Negative and edge-case fuzzing (V-04)

One deterministic strict gate (fixed seeds, bounded iterations, no
`--allow-gaps`):

```bash
node compiler/tools/v04-gate.mjs
```

- **V-04a — `compiler/crates/zkvm-receipt/tests/v04_boundary_fuzz.rs`:** seeded
  boundary fuzzing of the bound input region (`InputRegion::parse` and runtime
  `Step0::parse`), §3.2 artifact envelope/meta (`zkvm_receipt::artifact::
  Artifact::parse`), canonical receipt bytes and shipped manifest bytes:
  truncations/trailing bytes, huge/overflow length fields, boundary offsets,
  invalid UTF-8/non-canonical/absent/extra/wrong-type fields, oversized meta,
  seeded mutations. **2,700 cases**, seed `0x5630344100000001`, 0 failures;
  failures print seed + reproducer hex.
- **V-04b — `compiler/crates/zkvm-runtime/tests/v04_runtime_fuzz.rs`:** seeded
  runtime semantic edges against independent references: softfloat/NaN/±Inf/±0/
  subnormal edges + 246-value annex A.3 oracle sweep, i64/mul64/divrem64
  boundaries, UTF-8 1–4 byte codepoints and byte-boundary slice matrix, array/
  shape models, canonical JSON depth 64/65 + cycles + bad offsets, step/cycle/
  memory/call-depth/output/internal-fault limits, and every reachable annex C.2
  fault message byte-exactly. **14,981 checks**, seed `0x5630344200000002`, 0
  failures; no skipped categories.

Evidence: `spec/notes/v04-evidence.md`.
