# zkvm-runtime (F-RT)

Deterministic in-runtime library for zksandbox. RT-1 implements:

- `Runtime::enter(input_region)` / `runtime_entry` parsing the normative u64be
  layout `len(artifact)|artifact|len(input)|input|seed(32)|step_limit|run_memory_limit|max_cycles`
  once at step 0 and copying all fields out of the input region.
- `Memory64` bump allocator (`HEAP_START = 1024`, reserved address 0) bounded by
  `run_memory_limit`; pinned failures `memory limit exceeded` / `allocation size overflow`.
- Step counter (`charge_step`) at wasm-instruction boundaries and conservative
  software cycle counter (`charge_cycles` / `charge_op`) charged from the pinned
  table in `src/cycle.rs` against `max_cycles` (cycle-budget halt: `STEP_LIMIT` +
  `cycle budget exhausted`).
- All ten `Status` names, exit codes `0..9`, pinned messages, and canonical
  compact outcome document bytes (`outcome_document` / `Runtime::outcome_bytes`).

`src/cycle.rs` costs are conservative upper bounds for emitted RV64I trace cycles:
`mul64=256` (230 measured), `divrem64=800` (779 measured), f64 softfloat `2048`
(max 1688 measured), conversions `2048`, memory `64`, unknown `4096`.


## RT-2 additions

- `readInput()` / `__seed()` allocate runtime-memory strings (`StringRef` =
  `[u32 LE len][UTF-8 bytes]` in `Memory64`), seed is 64 lowercase hex and idempotent.
- Closed slot table `SlotName::{OutputWrite, CryptoSha256, OutboundRequest}` with
  literal-only `call_slot_literal`; unknown names return `SlotError::UnknownSlot`.
- `output.write` appends UTF-8 bytes in call order; `crypto.sha256` uses an
  in-runtime no_std SHA-256 and returns 64 lowercase hex; `outbound.request`
  validates JSON-shaped object args, serializes canonical JSON (integer-like key
  order first), and appends in call order.
- Non-JSON-shaped slot args (NaN/Infinity, wrong arity/type, non-object outbound)
  halt `UNCAUGHT` with the byte-exact R-17 message `slot argument is not JSON-shaped`.
- Tests in `tests/rt2.rs` cover the `vectors/slot` outputs (`first second`,
  seed idempotence, SHA-256("abc")), outbound ordering, R-17, and closed-table names.

## RT-3 additions

- `src/strings.rs`: UTF-8 byte primitives (`byte_len`, `byte_at`, `is_char_boundary`,
  `decode_char_at`, `encode_code_point`, `from_code_points`) and all
  `String`/`String.prototype` methods from `language/js.md` §2.1/§2.4:
  `slice`, `substring`, `split` (non-empty separator), `replace`, `replaceAll`
  (ECMAScript `$$`, `$&`, ``$` ``, `$'` patterns; no capture groups),
  `trim`/`trimStart`/`trimEnd` over the exact ECMAScript WhiteSpace +
  LineTerminator set, `repeat`, `padStart`/`padEnd`, `at`, `codePointAt`,
  `includes`, `indexOf`, `lastIndexOf`, `startsWith`, `endsWith`, `concat`,
  `toString`, `valueOf`, `String.fromCodePoint`, plus `Runtime::str_*` wrappers
  operating on memory64 `StringRef`s.
- Dynamic codepoint misalignment on `slice`/`substring`/`split`/`at`/`codePointAt`
  returns the R-03 fault and halts `STRING_BOUNDARY` with the byte-exact message
  `string offset is not on a codepoint boundary`.
- Pinned Unicode 15.0.0 full case tables are embedded from
  `tables/case_mappings.bin`; `tables/generate_case_tables.py` regenerates the
  blob, `src/case_tables.rs` ranges, and `tables/manifest.unicode.json` carrying
  `language.unicode_version` + `tables.case_mapping` (SHA-384) for the runtime
  image manifest. Locale-independent `toUpperCase`/`toLowerCase` include
  `ß → SS`, `ﬁ → FI`, the pinned 4-byte `İ` lowercase, and Final_Sigma
  (`ΑΣ → ας`). The runtime never consults host Unicode/ICU.
- **Number → string deferral:** exact shortest-roundtrip `numberToString`
  (annex A.3) belongs to **RT-5** and is not implemented here. Current lowering
  handles integer/decimal conversions only; RT-5 must replace it with the
  pinned shortest-roundtrip algorithm and keep `number` as the only numeric type.
- Tests in `tests/rt3.rs` cover every runtime-level `vectors/string/*` family
  byte-exactly (concat, trim, repeat, starts/ends, includes/indexOf, byte
  lengths/indexing, case mapping, split, replace `$` patterns), multibyte
  boundary cases, the byte-exact R-03 outcome matching
  `vectors/limits/limits-string-boundary`, `String.fromCodePoint`, and the
  manifest/table hash pin.

## RT-4 additions

- `src/values.rs`: runtime value model (`Undefined`, `Null`, `Bool`, `Number`,
  `Str(StringRef)`, `Array(Rc<RefCell<Vec<Value>>>)`, `Record`) plus statically
  declared shapes (`Shape::{Number,String,Boolean,Null,ArrayOf,Record}`,
  `RecordShape`, required/optional fields).
- Arrays: bounds-checked writes (`ARRAY_BOUNDS` / R-02 for index > length or
  non-integer/negative index), push/pop/growth, shift/unshift, at, slice, concat,
  reverse, fill, copyWithin, flat/flatMap, includes/indexOf/lastIndexOf
  (SameValueZero), join/toString, and `for..of`-style iteration helpers
  `array_for_each`, `map`, `filter`, `some`, `every`, `find`, `findIndex`,
  `findLast`, `findLastIndex`, `reduce`, `reduceRight` passing
  `(element, index, array)`.
- Pinned stable top-down merge sort (annex B.2): recursive split/merge, left
  run taken when `Compare(a[i], a[j]) <= 0`, NaN treated as +0, `undefined`
  sorted last without invoking the comparator. Default comparator is
  ToString(x) vs ToString(y) (control-sort-lex `[10,2,1]` → `1,10,2`).
- Records + canonical JSON: `JSON.parse` with declared shape, duplicate keys
  last-wins, byte-offset R-09 errors (`invalid JSON at offset N`), R-01 shape
  mismatch and optional-field materialization as `null`; `JSON.stringify` compact
  canonical form with `OwnPropertyKeys` order (annex B.3), exact string escaping
  (raw UTF-8 non-ASCII), undefined omission/null rules, R-08 cycle detection,
  and R-21 nesting depth limit 64. `Object.assign` is restricted to a declared
  target shape; `Object.keys/values/entries/hasOwn/is` and `Array.isArray` are
  provided.
- **Number serialization state:** RT-4 uses `number_to_string_basic` for JSON
  numbers/default array sort (integers/ordinary decimals); exact annex A.3
  shortest-roundtrip `numberToString` remains deferred to **RT-5**. Current
  lowering likewise handles integers/decimals only.
- Tests in `tests/rt4.rs` cover array bounds/R-02, all list methods/callbacks,
  pinned merge sort and control-sort-lex, shape mismatch/R-01, optional null,
  integer-key JSON order, R-09 offsets, R-08 cycles, R-21 depth (64 ok, 65
  faults), exact outcome bytes matching `vectors/limits/*` and
  `vectors/string/string-json-*` expected outputs. Existing control lowering
  vectors remain green in the lowering suite.

## RT-5 additions

- **RT-5a (`src/math.rs`, `tests/rt5a.rs`)**:
  - Math whitelist + constants (E/PI/LN2/LN10/LOG2E/LOG10E/SQRT2/SQRT1_2 pinned bits);
    `abs/floor/ceil/trunc/round/sign/sqrt/min/max/fround` over soft-float bits
    (JS `Math.round` ties toward `+∞`, `-0` preserved; `min/max` NaN/-0 rules).
  - `String`/`Number`/`Boolean` conversions, ECMAScript `parseInt`/`parseFloat`,
    exact `ToInt32`/`ToUint32` modulo semantics, and runtime StringRef conversion
    helpers.
  - Annex A.3 `numberToString(x,10)` shared with RT-3d: in-binary integer-only
    core flt2dec candidate digits + exact decimal midpoint tie correction via a
    small big integer; passes all 37 `vectors/float/*` expectations and 1008
    random/edge patterns byte-identical to `probes/f00-numeric/oracle_a3.py`.
    RT-4 JSON/default sort now use this exact printer as well.
- **RT-5b (`src/softfloat.rs`, `tests/rt5b.rs`, bridge runtime symbols)**:
  - Pinned in-runtime binary64 softfloat: integer-bit-only add/sub/mul/div/sqrt/
    rem, comparisons, unary/sign/min/max, floor/ceil/trunc/nearest/round, integer
    conversions; canonical NaN `0x7FF8000000000000`; ±0 preserved.
  - Soft `mul64`/`divrem64` shift/add-divide paths and ECALL-precompile contract
    wrappers tested byte-identical (including 200 deterministic patterns).
  - `zkvm-bridge/runtime/{softfloat.c,softint.S,softfloat_wrappers.c,softfloat_symbols.S}`
    provide the dotted `wasm_softfloat_f64.*` / `wasm_fcmp_f64.*` symbols; the
    `f64add` ELF differential leg in `zkvm-bridge/tests/differential.rs` is now
    enabled and runs through `om run` (no longer skipped).
  - Pinned library manifest: `tables/manifest.softfloat.json` records
    `softfloat.id = "zkvm-runtime/softfloat-v1"` and SHA-384
    `5d53f5c…d06a0e` over the canonical Rust softfloat + bridge runtime sources.
- **RT-5c (`src/faults.rs`, `tests/rt5c.rs`)**:
  - `Error` construction/throw, try/catch/finally helpers with catchable-fault
    restoration and finally ordering; terminal limits are never caught.
  - Annex C.2 messages byte-exact: R-01/R-02/R-03/R-08/R-09/R-17/R-21; outcome
    document and exit-code map 0..9 exact for all ten statuses.
  - Runtime manifest limits `max_output_bytes`/`max_call_depth` and call-frame
    depth tracking; reachable `limits/` vectors reproduced runtime-level
    (step, cycle budget, memory/allocation, call depth, output cap, catchable
    caught variants, uncaught throw, slot-arg shape).


## RT-6 additions

- **RT-6a:** `hello/build_hello.sh <N> <prefix>` builds a minimal hello-world
  AOT artifact (stage-3 lowering -> `zkvm-bridge` RV64I asm -> clang/lld ELF with
  `backend/guest/rt/start.S`, `runtime_shim.c`, and the pinned softfloat runtime).
  `hello/measure_cycles.py` bisects `om run --max-cycles` to obtain exact cycle
  thresholds. Reproducible measurements in `docs/runtime-costs.md`: startup
  (N=0) = 104 cycles, N=100 = 27663, N=1000 = 277008, steady-state ≈276.9
  cycles/iteration.
- **RT-6b:** `compiler/tools/vector-adapter.mjs` + `tests/rt6b.rs` provide the
  F-07 execution adapter: stage-3 lowers vector scripts to WASM, Node executes the
  compiled WASM, `output.write` bytes are captured from the reserved memory64
  output region (0x80000 len / +8 bytes), and `expected_status` +
  SHA-384 `zksandbox/output/v1\0` hash are asserted. Reject vectors delegate to
  `zksandbox check-vectors --class reject`. Current pass/gap snapshot:
  control 7/7, slot 3/3, reject 19/19, determinism 2/2, string 17/17,
  float-edge 37/37, limits 9/17 (total **94/102**). Remaining explicit gaps:
  cyclic/depth JSON lowering for array self-reference/nesting (4) and terminal
  self-limit emission for step/cycle/memory/call-depth scripts (4).
