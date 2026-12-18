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
