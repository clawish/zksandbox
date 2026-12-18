# F-RT — runtime library task split

Date: 2026-12-18 (refined 2026-12-19). Source of truth for runtime slice order. Each
slice is ≤1 commit with tests; do not tick before green + `TASKS.md` updated. Crate:
`compiler/crates/zkvm-runtime/`. All output-affecting values are computed in-runtime; no
host supplied builtin/slot/float.

## RT-1 — entry, memory64 ABI, meters, status skeleton (DONE)
- `Step0::parse` / `Runtime::enter` parse normative input region
  (`u64be(len artifact)|artifact|u64be(len input)|input|seed32|u64be step_limit|
  u64be run_memory_limit|u64be max_cycles`), rejecting truncated, oversized or
  trailing-byte regions deterministically.
- Deterministic memory64 heap/allocator, reserved address 0, `run_memory_limit`
  enforcement with pinned `MEMORY_LIMIT` messages (`memory limit exceeded`,
  `allocation size overflow`).
- Step meter (`step_limit` → `STEP_LIMIT`/`step limit exceeded`); conservative
  software cycle meter with pinned per-op cost table (`max_cycles` →
  `STEP_LIMIT`/`cycle budget exhausted`, charged ≥ actual trace cycles).
- Ten statuses, total injective exit-code map 0..9, pinned fault messages, canonical
  outcome-document bytes.
- **Acceptance:** `tests/rt1.rs`; no input/artifact read after step 0.

## RT-2 — I/O + slot ABI (DONE)
- `readInput`, `__seed` (64 lowercase hex, idempotent), `output.write`,
  `crypto.sha256` in-runtime no_std, `outbound.request` canonical JSON append order;
  literal-only closed slot dispatch; R-17 non-JSON arg message byte-exact.
- **Acceptance:** `tests/rt2.rs`; `slot/` outputs match.

## RT-3a — UTF-8 string core (DONE — `src/strings.rs`, `tests/rt3.rs`)
- Byte length, byte indexing, codepoint boundary scanning; `slice`/`substring` dynamic
  misalignment → `STRING_BOUNDARY` with exact R-03 message; concat/toString/valueOf.
- **Acceptance:** byte-length/indexing/boundary tests incl. 1/2/3/4-byte codepoints.

## RT-3b — string search/split/replace (DONE — `src/strings.rs`, `tests/rt3.rs`)
- `includes`, `indexOf`, `lastIndexOf`, `startsWith`, `endsWith`; `split` with
  non-empty separator; `replace`/`replaceAll` with ECMAScript `$` replacement patterns
  (`$&`, `$$`, `$``, `$'`); `repeat` with overflow guard.
- **Acceptance:** string vectors for search/split/replace/repeat.

## RT-3c — whitespace, padding, offsets, code points (DONE — `src/strings.rs`, `tests/rt3.rs`)
- `trim`/`trimStart`/`trimEnd` exact ECMAScript whitespace codepoint set; `padStart`/
  `padEnd`; `at`; `codePointAt`; `String.fromCodePoint`; UTF-8 encode/decode helpers.
- **Acceptance:** Unicode trim/padding/codePoint tests; all string vector cases that do not
  need JSON/arrays pass.

## RT-3d — case mapping + number→string (case mapping DONE; exact `numberToString` deferred to RT-5a — see status note)
- Embed pinned Unicode case tables (annex B.4) with locale-independent
  `toUpperCase`/`toLowerCase`: `ß→SS`, `İ` lowercase 4 bytes, Final_Sigma `ΑΣ→ας`,
  `ﬁ→FI`; table hash wired for image manifest.
- Exact shortest-roundtrip `numberToString(x,10)` (annex A.3) shared with RT-5.
- **Acceptance:** case known-answers byte-exact; float-edge formatting subset exact;
  document any still-deferred float edge cases.

> RT-3 status: `src/strings.rs` + `tests/rt3.rs` implement full UTF-8 strings, all
> `String`/`String.prototype` methods, alignment/R-03, and pinned Unicode 15.0.0
> case tables (hash/version manifest at `tables/manifest.unicode.json`) covering
> `ß→SS`, 4-byte `İ` lowercase, Final_Sigma and `ﬁ→FI`. Exact shortest-roundtrip
> `numberToString` (annex A.3) is deferred to RT-5a as permitted by the work order;
> current lowering and RT-4 JSON/sort handle integers/decimals only.

## RT-4a — arrays + array methods (DONE — `src/values.rs`, `tests/rt4.rs`)
- Dynamic arrays, bounds (`ARRAY_BOUNDS`), push/pop/growth, `for..of`,
  `map/filter/forEach/some/every/find/findIndex/reduce` with `(el,index,array)`;
  stable merge sort with default ToString order and comparator closures.
- **Acceptance:** `control/` + array-method tests.

## RT-4b — records, shapes, canonical JSON (DONE — `src/values.rs`, `tests/rt4.rs`)
- Static shape enforcement at runtime (`SHAPE_MISMATCH`); optional fields serialize null;
  canonical `JSON.parse`/`JSON.stringify` key order (annex B.3); `Object.assign` merge;
  R-08 cyclic stringify; R-21 nesting depth 64; R-09 invalid JSON at offset N.
- **Acceptance:** shape/JSON vector cases; exact fault messages.

> RT-4 status: `src/values.rs` + `tests/rt4.rs` implement dynamic arrays
> (ARRAY_BOUNDS/R-02, push/pop/growth, for..of helpers, map/filter/forEach/some/
> every/find/findIndex/findLast/reduce/reduceRight with `(el,index,array)`, pinned
> stable top-down merge sort, control-sort-lex), static shape conformance with
> optional-null materialization, canonical JSON.parse/stringify with OwnPropertyKeys
> order, R-01/R-08/R-09/R-21 byte-exact outcomes, and shape-restricted Object.assign.
> Exact annex A.3 `numberToString` remains deferred to RT-5a; RT-4 JSON/default sort
> use the documented integer/decimal helper. Existing control lowering vectors stay
> green. **Next: RT-5a.** RT-5b..RT-6b open.

## RT-5a — math + conversions
- Math whitelist/constants (abs/floor/ceil/round/trunc/sign/sqrt/min/max); String/Number/
  Boolean/parseInt/parseFloat; exact ToInt32/ToUint32, number formatting shared with RT-3d.
- **Acceptance:** conversion/math tests; `float/` vectors green.

## RT-5b — softfloat + precompiles
- Pinned softfloat library implementation (no host FPU; canonical NaN
  `0x7FF8000000000000`); `+ - * / %`, comparisons, unary/rounding, conversions;
  mul64/divrem64 precompile and soft paths byte-identical.
- **Acceptance:** differential soft vs precompile; f64 ELF bridge tests enabled.

## RT-5c — faults/errors/try-catch-finally
- `Error`/throw/try/catch/finally runtime control; all pinned annex C.2 messages;
  catchability split (ARRAY_BOUNDS/SHAPE_MISMATCH/STRING_BOUNDARY catchable; limits
  terminal); outcome docs and exit codes exact.
- **Acceptance:** `limits/` vectors reachable; R-fault table tests.

## RT-6a — hello artifact + F-04.4 measurements
- Build minimal hello-world runtime artifact/image through AOT pipeline; measure with
  `om run`: (a) startup cycles before first script step, (b) cycles per runtime step;
  write numbers/commands into `docs/runtime-costs.md`; update TASKS F-04.4.
- **Acceptance:** reproducible numbers; no placeholders.

## RT-6b — executable adapter for F-07 vector runner
- Provide runtime execution adapter/harness used by F-07 to execute compiled vector WASM
  and compare `expected_output_hash` + `expected_status` across all seven classes.
- **Acceptance:** runner can execute vectors; remaining class gaps explicitly listed.
