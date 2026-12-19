# language/js.md — The Provable JS Language

| | |
|---|---|
| **Status** | ✏️ Draft |
| **Created** | December 11, 2026 |
| **Updated** | December 19, 2026 |
| **Framework** | [`../zksandbox.md`](../zksandbox.md) §6 — this file is the first language to qualify · [`../TERMS.md`](../TERMS.md) — normative vocabulary |
| **Differential oracle** | an independent vector generator, not a JS runtime (§5.2) |
| **Annexes** | [A — numeric law](#7-annex-a--numeric-law) · [B — pinned algorithms](#8-annex-b--pinned-algorithms) · [C — pinned tables](#9-annex-c--pinned-tables) |

This file defines a **complete deterministic language** that descends from JavaScript:
its grammar, its numeric and string laws, its shapes, its status semantics, and the
constructs it rejects. It is defined by what it **guarantees**, not by what it omits.

**The whitelist in §2 is closed.** Anything not listed in §2 is a reject citing
**JS-B18**. There is no "unlisted but allowed" grey zone — a construct is either
enumerated here or it does not exist.

**Language identity.** *Provable JS does not emulate browser string semantics;
byte-based UTF-8 is a language-identity decision.* Rationale: no UTF-16 transcoding on
any path; the string representation maps 1:1 onto the bridge's memory model; and
`input_hash` / `output_hash` commitments become trivially well-defined. This is a
deliberate divergence from ECMAScript, not an oversight.

**Where this file is silent, ECMAScript semantics apply** as of the edition recorded in
the runtime image manifest field `language.ecma_edition` (framework §3.1). That field MUST be
recorded per image and MUST NOT change within an image; a different edition is a new
image.

---

## 1. Identity & Contract

- **Name:** provable JS, artifact language field value `js`
- **Contract:** for any program in this language, `output_bytes` is a pure function of
  `(artifact_hash, input_hash, step_limit, run_memory_limit, max_cycles)` — byte-identical on every node,
  every platform, every year (framework §4). Limits are *inputs* to the function, not
  environment.
- **Target:** RV64I strict (no M) via the AOT pipeline (framework §5), per the 2026-12-13
  backend ruling. The language is machine-independent: an RV64 successor inherits this
  definition unchanged. The numeric law (annex A) is written against IEEE-754 binary64,
  never against a host libm.
- **Profile switch:** whether f64 arithmetic and annex A number-to-string conversion are available is a
  per-image manifest field `language.floats` (framework §3.1). This spec does not fork
  on it; an image with `floats: false` simply rejects every float operation at compile
  time under JS-B18.

---

## 2. Grammar — What Exists

### 2.1 Values

| Type | Law |
|---|---|
| number | IEEE-754 binary64, one and only one numeric type. No BigInt (JS-B9). Every operation is correctly rounded (annex A.2). NaN is canonicalized to bit pattern `0x7FF8000000000000`; `±0` signs are preserved. Available only when the image profile has `floats: true`. |
| string | **A UTF-8 byte sequence.** `length` is the **byte length**. Indexing is by **byte offset**. Byte indexing is free — no per-access alignment check — but **codepoint alignment is enforced at `slice`/`substring` boundaries and at output commit**: a *constant* misaligned offset is a compile reject; a *dynamic* misaligned offset is the run-time trap `STRING_BOUNDARY` (§4). **Lone surrogates cannot be constructed**: source text is valid UTF-8, and a `\uXXXX` escape that yields an unpaired surrogate is a compile reject — a valid surrogate pair encodes as the full codepoint. `JSON.stringify` output is therefore well-formed **by construction**. |
| boolean, null, undefined | ECMAScript semantics |
| array | **Dynamically sized**, dense, integer-indexed from `0`. **No holes, ever** (JS-B16). Growth policy (e.g. amortized doubling) is an implementation freedom — it is not observable in output — and capacity is bounded by the memory ceiling. Non-index properties are forbidden (JS-B4). Assignment to `length` is a compile reject (JS-B4). |
| record (plain object) | Plain object with string keys only, **statically shaped** (§2.10): the key set is fixed at creation from a literal or a declared shape, and property reads of undeclared keys are compile errors. Values are mutable; the shape is not. Key order = ECMAScript `OwnPropertyKeys` (annex B.3). |
| function | Closures only. No `this`, no `arguments`, no `prototype`, no `new` (except `Error`), no subclassing. |
| Error | **One builtin `Error` only** — no subclasses. Own properties: `name` (always the string `"Error"`) and `message` (string). No `stack`, no `cause`. Engine-raised faults are `Error` values carrying pinned messages (annex C.2). Because there is one error type, catch-site discrimination is by `message` — deliberately, and it is deterministic. |

### 2.2 Syntax (closed)

| Category | Constructs |
|---|---|
| Declarations | `const`, `let`, function declarations, function expressions, arrow functions. **No `var`.** |
| Statements | block, `if/else`, `switch` (fallthrough permitted), `for(;;)`, `for..of` (**arrays only**), `while`, `do..while`, **unlabeled** `break`, **unlabeled** `continue`, `try/catch/finally` (catch param = bare identifier), `throw`, `return`, expression statement, empty statement |
| Literals | numeric (decimal, `0x`, `0o`, `0b`, exponent, `_` separators; **no legacy octal**, no `n` suffix), string (single/double), template literal (**untagged**), `true`/`false`, `null` |
| Composite | array literal, object literal (literal keys or **shorthand**; no computed keys, no accessors, no `__proto__`), member access (`.` and `[…]` with a literal string key on records; integer expression on arrays), call, `new Error(...)` |
| Binding forms | array destructuring, record destructuring (literal keys), default parameters, rest parameters, spread (**array literals and call arguments only; operand must be an array**; no object spread) |
| Operators | see §2.3 |
| Optional forms | `?.` (property access only — no optional call), `??` |

**`throw` operand.** Must be syntactically a `new Error(<string expression>)`
expression. Throwing a variable, a call result, or any other expression is a compile
reject (JS-B18) — this keeps the thrown value's `name`/`message` statically known.

**Not present** (reject via JS-B18 unless a more specific rule cites it): `class`, `var`,
`for..in` (JS-B12), labeled `break`/`continue` (JS-B11), `with`, `debugger`, tagged
templates, regex literals, `new.target`, `import`/`export`, `yield`, `await`, `async`,
`super`, `delete`, `instanceof` (JS-B14), `arguments`, the comma operator (JS-B13),
object spread, computed keys, iterators/generators, `String.raw`.

### 2.3 Operators (closed)

| Group | Operators | Law |
|---|---|---|
| Arithmetic | `+ - * / %`, unary `+ -`, `++ --` | IEEE-754 binary64 (annex A.2). `%` is **truncating**: the result takes the sign of the dividend (`-7 % 2 === -1`, `7 % -2 === 1`). `+` on strings is concatenation. `++`/`--` targets: identifier, array element, or record property with a literal key. |
| Comparison | `== != === !== < > <= >=` | ECMAScript abstract equality / abstract relational comparison (§2.6). `NaN` is unequal to everything; `+0 === -0`. |
| Bitwise | `& \| ^ ~ << >> >>>` | `ToInt32` / `ToUint32` (modulo 2³²); shift count taken modulo 32. Exact. |
| Logical | `! && \|\| ??` | Short-circuit, ECMAScript. |
| Conditional | `? :` | ECMAScript. |
| Assignment | `= += -= *= /= %= &= \|= ^= <<= >>= >>>= &&= \|\|= ??=` | Compound forms desugar per ECMAScript. |
| Type | `typeof`, `in`, `void` | `typeof` returns exactly one of the **six** pinned strings `"undefined"`, `"object"`, `"boolean"`, `"number"`, `"string"`, `"function"`. `in` reads a statically known shape. |

**Banned operators:** `**`, `**=` (JS-B17 — implementation-approximated), `delete`
(JS-B4), `instanceof` (JS-B14), `,` (JS-B13).

### 2.4 Built-ins (closed — anything not listed does not exist)

**Global bindings:** `undefined`, `NaN`, `Infinity`, `readInput`, `__seed`, `__call`,
`parseInt`, `parseFloat`, `String`, `Number`, `Boolean`, `Array`, `Object`, `JSON`,
`Math`, `Error`.

**`String` (static):** `fromCodePoint`.
**`String.prototype`:** `length` (read-only, byte length), `slice`, `substring`,
`indexOf`, `lastIndexOf`, `includes`, `startsWith`, `endsWith`, `split`
(**non-empty string separator only** — an empty separator would produce
non-codepoint-aligned fragments: constant → compile reject, dynamic → `STRING_BOUNDARY`),
`replace` (string pattern, string replacement — `$` patterns per ECMAScript),
`replaceAll` (string pattern), `toUpperCase`, `toLowerCase` (annex B.4 — pinned Unicode
tables), `trim`, `trimStart`, `trimEnd`, `repeat`, `padStart`, `padEnd`, `codePointAt`
(byte offset, must be codepoint-aligned), `at` (byte offset), `concat`, `toString`,
`valueOf`.
*Banned:* `charCodeAt` and `fromCharCode` (UTF-16 concepts that do not exist here),
`normalize`, `localeCompare`, `match`, `matchAll`, `search`, `raw`, `toLocaleUpperCase`,
`toLocaleLowerCase`.

**`Number` (static):** `isInteger`, `isFinite`, `isNaN`, `parseFloat`, `parseInt`,
`EPSILON`, `MAX_SAFE_INTEGER`, `MIN_SAFE_INTEGER`, `MAX_VALUE`, `MIN_VALUE`,
`POSITIVE_INFINITY`, `NEGATIVE_INFINITY`, `NaN`.
**`Number.prototype`:** `toString` (**radix 10 only** — any other radix argument is a
compile reject, JS-B17), `valueOf`.
*Banned:* `toFixed`, `toPrecision`, `toExponential`, `toLocaleString`. `toFixed` and
`toPrecision` are banned **on cost grounds, not correctness grounds** — both are exactly
specified by ECMAScript (`toFixed` is pinned in annex A.4 and retained there), but both
require arbitrary-precision decimal arithmetic in the runtime, which is not worth the
cycles in v1.

**`Boolean.prototype`:** `toString`, `valueOf`.

**`Array` (static):** `isArray`, `of`.
**`Array.prototype`:** `length` (read-only), `map`, `filter`, `forEach`, `reduce`,
`reduceRight`, `find`, `findIndex`, `findLast`, `findLastIndex`, `some`, `every`,
`includes`, `indexOf`, `lastIndexOf`, `slice`, `concat`, `join`, `push`, `pop`,
`shift`, `unshift`, `sort` (annex B.2 — pinned stable merge sort), `reverse`, `flat`,
`flatMap`, `at`, `fill`, `copyWithin`, `toString`, `valueOf`.
Callbacks receive `(element, index, array)`; **no `thisArg` argument** (JS-B10).
*Banned:* `splice` (creates holes), `entries`/`keys`/`values` (iterator protocol),
`new Array(n)`, `Array.from`.

**`Object` (static):** `keys`, `values`, `entries`, `is`, `hasOwn`, `assign`
(**restricted** — legal only between values of statically-known or declared shapes,
§2.10).
*Banned:* `fromEntries`, `defineProperty`, `create`, `freeze`, `getPrototypeOf`,
`setPrototypeOf`, `getOwnPropertyNames`.

**`Math`:** constants `E`, `PI`, `LN2`, `LN10`, `LOG2E`, `LOG10E`, `SQRT2`, `SQRT1_2`;
functions `abs`, `floor`, `ceil`, `round`, `trunc`, `sign`, `sqrt`, `min`, `max`,
`fround`, `imul`, `clz32`. All exactly specified (IEEE or ECMAScript).
*Everything else is banned* — `random` (JS-B1), all transcendental and
implementation-approximated functions (JS-B17).

**`JSON`:** `parse` (**requires a declared shape at the call site**, §2.10; no reviver;
duplicate keys → last wins; invalid input → run-time fault R-09; shape mismatch →
`SHAPE_MISMATCH`), `stringify` (one argument only — **no replacer, no space, no
pretty-printing**; canonical form per §2.8 and annex A.5).

**Error constructor:** `new Error(message)` — `message` must be a string expression.
No other constructor exists.

### 2.5 I/O surface — everything inside the runtime

**Ruling 2026-12-13: there is no host surface.** A program may not receive any value from
outside the proof. Every builtin below reads or writes **runtime memory only** —
the backend's guest ABI — upstream's term — is memory-mapped (input region, append-only output region, exit
code at halt), which covers the whole surface. `readInput` and `__seed` read the input
region; `output.write` and `outbound.request` append to the output region. No host
implementation can be substituted for any of them (framework §3.5).

**`readInput(): string`** — the run's `input_bytes` decoded as UTF-8 (§2.8), read from
the input region. Invalid UTF-8 is a **boundary reject** (framework §1, `IO-B1`), never
a run-time fault.

**`__seed(): string`** — the run's 32-byte seed as **64 lowercase hex characters**.
Raw and **idempotent: it returns the same value on every call, with no hidden state.**
Programs derive their own stream from it; there is no `rng.*` slot and no hidden DRBG in
v1. This is the language's **only** entropy source — anything not flowing through
`__seed()` is banned (JS-B1).

**`__call(name, args)`** — the only I/O seam. `name` MUST be a **string literal**
present in the slot table below; anything else is a compile reject (JS-B19). `args` MUST
be a JSON-shaped value, else run-time fault R-17.

| Slot | Class | Args | Returns |
|---|---|---|---|
| `output.write` | commit | `[string]` | `undefined` — appends the UTF-8 encoding of the string to `output_bytes`, in call order. **The string MUST be codepoint-aligned**, which it is by construction (§2.1); a misaligned boundary would raise `STRING_BOUNDARY`. |
| `crypto.sha256` | pure | `[string]` | 64-char lowercase hex of SHA-256 over the UTF-8 encoding of the argument |
| `outbound.request` | declaration | `[object]` | `undefined` — appended to `receipt.outbound_requests` in call order |

Slot classes are normative (framework §3.5):

- **pure** — the result MUST be a pure function of the arguments, computed inside the
  runtime (or by a backend precompile, which is in-circuit and therefore proven).
  There is no host-supplied variant: a value the proof does not cover cannot appear in a
  receipt.
- **commit / declaration** — the slot returns no value. `output.write` appends the string
  to the output region; `outbound.request` appends a *declaration* to the output region,
  from which the receipt's `outbound_requests` is read. **No response value ever
  re-enters the runtime in v1** — declarations are one-way. This is what keeps
  `outbound_requests` a pure function of the program.
- There is no "slot not admitted" fault: the slot table is a closed, statically known
  set implemented in the runtime itself.

### 2.6 Coercion, equality, ordering

`ToNumber`, `ToString`, `ToPrimitive`, `ToIntegerOrInfinity`, abstract equality and
abstract relational comparison follow ECMAScript exactly, with **no user-overridable
hooks**: `toString`, `valueOf`, `toJSON` and `Symbol.toPrimitive` are banned as record
keys (JS-B8). Coercion is therefore a pure function of a value's type and contents.

`ToNumber` on strings uses the ECMAScript `StringNumericLiteral` grammar over the
decoded codepoint sequence (leading and trailing ECMAScript whitespace trimmed; empty
string → `0`; `0x`/`0o`/`0b` prefixes honoured; `Infinity` accepted; **no locale**).
`parseInt` / `parseFloat` follow their ECMAScript algorithms, `parseInt` with radix
`2..36`.

### 2.7 Memory model

The module-level memory model is normative in framework §4.1 (allocation unobservable,
no GC in v1, deterministic `MEMORY_LIMIT` at the ceiling). Language-level consequences:

- Allocation order is program order, so addresses and consumption are deterministic
  **within a run**, but allocation *pattern* is not observable in `output_bytes` — array
  capacity growth, allocator strategy, and freeing are implementation freedoms.
- **No identity-derived observables:** no object hash codes, no address-derived values,
  no `WeakRef`/`WeakMap`/`FinalizationRegistry`, no `Symbol`. Reference equality (`===`
  on records, arrays, functions) *is* allowed and is deterministic, because allocation
  order is; it MUST NOT be used to derive addresses, counts, or ordering.
- Strings are contiguous UTF-8 byte sequences — the representation maps 1:1 onto the
  bridge's linear memory (framework §5, stage-4 invariants).
- Records have **statically known shapes**, so their layout is fixed at compile time;
  this is a deliberate trade for cheaper proving (§2.10).

### 2.8 Canonical encodings

- **UTF-8.** Strings are UTF-8 byte sequences by definition (§2.1). Lone surrogates
  cannot be constructed, so encoding is total and well-formed by construction. No BOM,
  **no Unicode normalization**.
- **Canonical JSON** (used for `JSON.stringify`, the outcome document and
  `receipt.outbound_requests`): UTF-8; **no whitespace**; key order = `OwnPropertyKeys`
  (annex B.3); string escaping exactly as ECMAScript `SerializeJSONProperty` — control
  characters `< 0x20`, `"` and `\` escaped, **all non-ASCII emitted as raw UTF-8, never
  `\u`-escaped** (there are no lone surrogates to escape); numbers per annex A.5;
  `undefined` and functions omitted in records and serialized as `null` in arrays; `NaN`
  and `±Infinity` serialized as `null`; `toJSON` is not honoured (banned key, JS-B8);
  cycles → R-08. Maximum nesting depth 64 → R-21.
- **Optional fields always serialize their key.** A shape-declared optional field
  (§2.10) that is unset serializes as `null` — the key is **always present** at the
  language level, so JSON round-trips. This is distinct from module-level canonical
  structures, where an absent field is **omitted, never `null`** (framework §3.4).
- **`output_bytes`** = concatenation of `output.write` payloads in call order. On a
  non-`OK` status, `output_bytes` is replaced by the canonical JSON outcome document
  (§4) and the partial writes are discarded.

### 2.9 Canonical number-to-string conversion (`numberToString`)

`Number` → `string` conversion (`String(x)`, `x.toString()`, template interpolation,
`JSON.stringify` of a number, string concatenation with a number) is the ECMAScript
`Number::toString(x, 10)` **shortest-roundtrip** form, pinned in **annex A.3**. This conversion
is the most common cross-platform determinism failure in JS porting — the `float-edge`
vectors (§5) exist precisely for this. Applies only to images with `floats: true`.

### 2.10 Shape annotations

Record shapes are **statically evident**. A property may be written or read only if its
key appears either (a) as a literal key in the object literal in the same scope, or (b)
in a declared shape annotation. **A property read of an undeclared key is a compile
error** (JS-B4).

**Annotation syntax** — a line comment at the top of the script (or at the top of a
function body for a local shape), one per line:

```
// shape: { id: number, name: string, tags: array-of<string>, meta?: record{ ok: boolean } }
```

**Type grammar** (closed):

```
type      := number | string | boolean | null
           | array-of<type>
           | record{ field, field, ... }
field     := key ":" type | key "?:" type        // "?:" = optional, may be absent
```

- An **optional** field (`key?: type`) may be absent. **Reading an absent optional field
  yields `null`, typed** — no fault, no `undefined`.
- `null` is a distinct type: an optional field that is absent and one explicitly set to
  `null` are indistinguishable on read, and both serialize the key as `null`.
- Shapes are checked at literal sites, at `Object.assign` boundaries, and at
  `JSON.parse`.

**`JSON.parse` ruling.** `JSON.parse` **requires a declared shape at the call site**:

```
// shape: { id: number, name: string }
const rec = JSON.parse(readInput());
```

The parsed value is a record of that shape. A value that does not conform — wrong type,
missing required field, unexpected key — raises the run-time trap **`SHAPE_MISMATCH`**
(§4): a defined outcome, never a silent reinterpretation. `JSON.parse` without a
declared shape is a compile reject (JS-B4).

**`Object.assign` ruling.** Legal **only** between values of statically-known or
declared shapes, and only with literal or known-shape sources. The target's resulting
shape must be statically evident; otherwise compile reject (JS-B4).

**Why static shapes.** Fixed record layout means no runtime shape transition, no hidden
class chain, and a statically known memory footprint — which is cheaper to prove. The
cost is a small static shape-checker in F-01, accepted deliberately (see tasks/PLAN.md F-01).

---

## 3. Rejected Constructs (rule-cited)

Every rejection is a **compile-time reject citing a rule ID**, except where the table
says "run-time". The `reject` vectors (§5) carry one case per rule proving the reject
fires; adding a rule here REQUIRES adding its vector in the same commit.

| Rule | Construct | Reason |
|---|---|---|
| JS-B1 | `Math.random`, all of `Date` (including `new Date(...)` with arguments), `performance.now`, `crypto.getRandomValues`, any wall-clock or entropy read | breaks the determinism law. `__seed()` is the only entropy source (§2.5); anything not flowing through it is banned |
| JS-B2 | `eval`, `new Function`, dynamic `import`, `Function.prototype.bind`/`call`/`apply` | dynamic codegen is uncompilable AOT; `bind`/`call`/`apply` exist only to supply `this` |
| JS-B3 | `async`/`await`, generators, `Promise`, timers (`setTimeout` and friends), microtasks, `queueMicrotask` | async reorders observable time; the I/O slot table is the single seam, and every slot runs inside the runtime |
| JS-B4 | **No dynamic shape.** Property reads or writes of keys not present in the same scope's object literal or in a declared shape annotation; computed keys; object spread; assignment to `length`; non-index property write on an array; `delete`; `Object.assign` outside statically-known/declared shapes; `Object.defineProperty`, `Object.create`, `Object.fromEntries`, `Object.setPrototypeOf`, `Object.freeze`; the `__proto__` key; `Proxy`; `Reflect`; `JSON.parse` without a declared shape | shapes must be statically evident (§2.10). Statically evident cases reject at compile time; the one dynamic case — a parsed value that does not conform — is the run-time trap `SHAPE_MISMATCH` |
| JS-B5 | `RegExp` — **total ban in v1** (literals and the `RegExp` constructor) | backtracking is nondeterministic in time; an RE2-safe class is a v2 item (§6.2) |
| JS-B6 | `globalThis`, `window`, `self`, `global`, `process`, `require`, `console`, `fetch`, `XMLHttpRequest`, `localStorage`, any ambient global or host binding | no ambient authority; the only outside surface is §2.5, and it is entirely in-runtime |
| JS-B7 | mutation of any built-in prototype (`String.prototype.x = …`, `Array.prototype`, …) | library drift is nondeterminism |
| JS-B8 | **No accessors.** `get`/`set` in object literals, at any position; `toJSON`, `valueOf`, `toString`, `Symbol.toPrimitive` as record keys; any user-defined method that would participate in coercion | the construct itself is rejected — no side-effect test is needed or attempted, because side-effect freedom is not statically decidable. Accessors and coercion hooks would make coercion impure |
| JS-B9 | `Symbol`, `BigInt`, `WeakMap`, `WeakSet`, `Map`, `Set`, `WeakRef`, `FinalizationRegistry`, typed arrays, `ArrayBuffer`, `DataView` | v1 scope cut — JSON-shaped data only (§6.3, §6.4) |
| JS-B10 | **`this` is banned.** The `this` keyword anywhere; `thisArg` arguments to array methods; `arguments`; `new.target`; `super` | closures capture variables; there is no method-call discipline to preserve. Decidable at compile time: any `ThisExpression` node rejects |
| JS-B11 | labeled `break` / labeled `continue` | **control-flow hygiene + compiler state-machine cost — not determinism.** Arbitrary jumps to outer loops require a state machine or block-result encoding in the compiler and buy nothing; unlabeled `break`/`continue` cover the cases that matter |
| JS-B12 | `for..in` | iteration order over own and inherited keys is implementation-defined |
| JS-B13 | the comma operator | readability, and no determinism value |
| JS-B14 | `instanceof` | there are no classes, so there are no prototype chains to test; use `typeof` (six pinned results) and `message` comparison |
| JS-B15 | property reads of `__proto__`, `constructor`, `prototype` — on any value | prototype-chain escapes via property names. These names are not record keys, so a static key whitelist cannot catch them |
| JS-B16 | **Sparse arrays.** A constant index write that the compiler can prove exceeds the statically-known length → compile reject; any other out-of-range or non-integer index write → the run-time trap `ARRAY_BOUNDS` | no holes, ever (§2.1). The constant/dynamic split mirrors the string-boundary rule — a fully dynamic index is not statically decidable |
| JS-B17 | **Implementation-approximated numerics.** `Math.sin/cos/tan/asin/acos/atan/atan2/sinh/cosh/tanh/asinh/acosh/atanh/exp/expm1/log/log1p/log2/log10/pow/cbrt/hypot`; the `**` and `**=` operators; `Number.prototype.toPrecision`, `toExponential`, `toFixed`; `Number.prototype.toString` with a radix other than `10` | the transcendental and approximated functions are not correctly rounded by any standard, so bit-exact results would depend on the libm. `toFixed` and `toPrecision` are banned **on cost grounds, not correctness grounds** — both are exactly specified (annex A.4) but need arbitrary-precision decimal arithmetic in the runtime. v2 path in §6.6 |
| JS-B18 | **Anything not in the §2 whitelist** — unlisted syntax, operators, built-ins, properties, a `throw` operand that is not `new Error(...)`, and the constructs named as absent in §2.2/§2.3/§2.4 | the whitelist is closed; this rule makes "not listed" citeable |
| JS-B19 | `__call` with a non-literal `name`, or a literal `name` absent from the §2.5 slot table | the I/O surface is a closed, statically known ABI implemented in the runtime (framework §3.5) |

---

## 4. Limits, Status & Defined Outcomes

### 4.1 Limits

| Limit | Enforced | v1 value | Status on trip |
|---|---|---|---|
| steps | run | `step_limit` from the I/O boundary; counted as **runtime steps** — the runtime counts its own steps, commits the count in the bound claim tuple, and halts cleanly at the limit (framework §3.3). A backend trap is outside the receipt model | `STEP_LIMIT` |
| cycles (prover capacity) | run | `max_cycles` from the I/O boundary, derived by the host from its prover memory budget; the runtime self-counts backend cycles and halts cleanly **before** exceeding it, emitting `STEP_LIMIT` with the `cycle budget exhausted` reason | `STEP_LIMIT` |
| memory | run | manifest `max_image_memory_bytes`, lowered by `run_memory_limit` | `MEMORY_LIMIT` |
| call depth | run | manifest `max_call_depth` = 1024 | `CALL_DEPTH_LIMIT` |
| output size | run | manifest `max_output_bytes` | `OUTPUT_LIMIT` |
| script size | publish | manifest `max_script_bytes` | publish reject |
| artifact size | publish | manifest `max_artifact_bytes` | publish reject |
| input size | run | manifest `max_input_bytes` | boundary reject (`IO-B6`, no receipt) |
| JSON nesting depth | run | 64 | R-21 (catchable) |

No static recursion check is claimed — bounding recursion statically is undecidable in
general; the frame cap is the contract.

### 4.2 Status enum (pinned)

```
OK | ARRAY_BOUNDS | SHAPE_MISMATCH | STRING_BOUNDARY | UNCAUGHT
   | STEP_LIMIT | MEMORY_LIMIT | CALL_DEPTH_LIMIT | OUTPUT_LIMIT | INTERNAL_FAULT
```

**Catchability split** — this is normative, because it changes the language:

- **Catchable by `try/catch`:** `ARRAY_BOUNDS`, `SHAPE_MISMATCH`, `STRING_BOUNDARY`.
  These are program-level faults. A caught fault never reaches `status`; it surfaces as
  an `Error` value with a pinned message (annex C.2).
- **Terminal:** `UNCAUGHT`, `STEP_LIMIT`, `MEMORY_LIMIT`, `CALL_DEPTH_LIMIT`, `OUTPUT_LIMIT`,
  `INTERNAL_FAULT`.
  Resource exhaustion MUST NOT be catchable — catching a step-limit trip would make
  the limit meaningless. `UNCAUGHT` covers any error value that escapes the program, whether the
  program threw it or the engine raised it.

`INTERNAL_FAULT` is the runtime's own-invariant status: set when the runtime
detects a violation of its own memory or execution rules (for example, an access to
reserved guest address 0) and halts cleanly. No program compiled under this spec is
supposed to reach it; it exists so that an runtime-internal fault is a defined halt
that still produces a receipt, never a backend trap. It is terminal and never catchable.

`status` appears in the receipt (framework §3.3) and is part of the seal claim; its
`exit_code` values are pinned in framework §3.3 (`OK = 0` … `INTERNAL_FAULT = 9`, in the
enum order above). A catchable fault reaches `status` **only when uncaught**.

### 4.3 Outcome document

A tripped limit or an uncaught fault is a **defined outcome, never a hang or a crash**.
On any non-`OK` status, `output_bytes` is replaced by this canonical JSON document and
the partial writes are discarded:

```json
{ "status": "STEP_LIMIT", "error": { "name": "Error", "message": "step limit exceeded" } }
{ "status": "STEP_LIMIT", "error": { "name": "Error", "message": "cycle budget exhausted" } }
{ "status": "ARRAY_BOUNDS", "error": { "name": "Error", "message": "<pinned, annex C.2>" } }
{ "status": "SHAPE_MISMATCH", "error": { "name": "Error", "message": "<pinned, annex C.2>" } }
{ "status": "STRING_BOUNDARY", "error": { "name": "Error", "message": "<pinned, annex C.2>" } }
{ "status": "UNCAUGHT", "error": { "name": "Error", "message": "<program's or pinned>" } }
{ "status": "MEMORY_LIMIT", "error": { "name": "Error", "message": "memory limit exceeded" } }
{ "status": "MEMORY_LIMIT", "error": { "name": "Error", "message": "allocation size overflow" } }
{ "status": "CALL_DEPTH_LIMIT", "error": { "name": "Error", "message": "call depth limit exceeded" } }
{ "status": "OUTPUT_LIMIT", "error": { "name": "Error", "message": "output limit exceeded" } }
{ "status": "INTERNAL_FAULT", "error": { "name": "Error", "message": "runtime internal fault" } }
```

**No silent failure.** Every non-`OK` outcome carries an `error` object with a pinned
`message`; limit trips are terminal (never catchable) and use the messages shown above.
The outcome document is committed in `output_hash`. Failures that occur **before** the
runtime can reach a defined outcome (boundary rejects, backend/prover refusal) produce
no receipt and MUST be reported by the host through an out-of-band failure log naming the
stage and reason.

`INTERNAL_FAULT` carries **no invariant sub-code in v1**: the document is exactly the one
key above. Diagnostics are out-of-band — the image build plus a reproducing case identifies
the invariant; a pinned sub-code (e.g. `RESERVED_ADDRESS`) may be added only if a second
invariant class makes it necessary. A sub-code MUST NOT carry addresses or allocator state.

Invariants:

- **The document's `status` MUST equal the receipt's `status`.** They are two views of
  one fact; divergence is a conformance bug.
- The document is **minimal**: it does not repeat `steps_used` or `memory_used`. The step
  count lives in the claim tuple (framework §3.3), which the runtime commits once;
  repeating it in this document would create two sources of truth that can diverge.
- Keys are emitted in the order shown (creation order).
- `output_hash` commits to this document exactly as it commits to `ok` output.

---

## 5. Vectors (owned by this language)

| Class | Path | Contents |
|---|---|---|
| float-edge | `float/` | shortest-roundtrip number-to-string: `0.1+0.2`, `-0`, denormals, `2⁵³±1` **as literals** (`**` is banned — use literals and `*`), numeric-literal rounding (`9007199254740993` → `9007199254740992`), `NaN`/`±Infinity` canonical forms, `%` on negative operands |
| string | `string/` | **byte** `length`, byte indexing, multibyte boundaries, byte length of 2/3/4-byte codepoints, `slice` alignment (constant misaligned → reject; dynamic misaligned → `STRING_BOUNDARY`), empty-separator `split`, `split`/`replace` `$` patterns, case mapping incl. `ß` → `SS` and the Final_Sigma condition (annex B.4), canonical JSON key order **with integer-like keys**, optional fields serializing as `null` |
| control | `control/` | closures over loop vars, `switch` fallthrough, `try`/`finally` ordering, rest/spread bounds, `sort` stability and pinned comparison order (annex B.2), unlabeled `break`/`continue` |
| slot | `slot/` | `crypto.sha256` known-answer, `__seed()` known-answer against a fixed seed (idempotence), `output.write` ordering, `outbound.request` ordering and its receipt field — all against the in-runtime implementations |
| reject | `reject/` | **one case per rule JS-B1…JS-B19** — proves the reject fires with the cited ID |
| determinism | `determinism/` | same input → same `output_hash` across: the independent vector generator, the compiled artifact, repeated runs; plus bundle-hash identity across the CI OS matrix (framework §7) |
| limits | `limits/` | step trip, cycle-budget trip (`max_cycles`), memory trip, frame trip, output cap, one case per catchable fault (`ARRAY_BOUNDS`, `SHAPE_MISMATCH`, `STRING_BOUNDARY`) caught **and** uncaught, `UNCAUGHT` for a program `throw`, and one case per remaining reachable runtime fault (R-08, R-09, R-17, R-21). `INTERNAL_FAULT` is not script-reachable: its check is a verifier-side synthetic receipt (framework §7) |

### 5.1 Case format

Defined once in [`../../vectors/README.md`](../../vectors/README.md) (harness contract
v0.3). `expected_output_hash` and `expected_status` are the fields CI asserts;
`oracle_output` is documentation.

### 5.2 Oracle scope

The differential oracle is an **independent vector generator**, not a JS runtime — a
throwaway reference implementation of the pinned laws that produces
`expected_output_hash` values. For annex A.3 it only needs a correctly-rounded
shortest-roundtrip `numberToString`; for canonical JSON it only needs the pinned key order and
escaping. No JS engine is adopted, and none may become the reference.

Oracle membership is decided **per vector** by the `oracle` flag in `case.json`
(`vectors/README.md` §3): `oracle: false` vectors are checked by
`expected_output_hash` alone. The oracle never applies to shape-freeze behaviour, byte
indexing, banned constructs, runtime fault messages, limits, status values, `__seed()`,
or `outbound.request`.

---

## 6. Open Questions

| # | Question | Status |
|---|---|---|
| 1 | f64 number-to-string conversion cost under RV64I soft-float | **CLOSED 2026-12-14 (ruling): v1 ships `floats: true`; outcome (a).** (b1) and (b2) **not adopted** — §2.1 keeps `number` as the one and only numeric type, no integer type is added. Cost measured, not gating. The anchored `numberToString` implementation is **done** (P-01 printer, 31/31 NAMED + 64/64 sweep + 95/95 round-trip; `spec/notes/spike-numeric.md` §7 cycle table). |
| 2 | RegExp: RE2-safe class vs total ban | **closed: total ban in v1** (JS-B5). Reopen trigger: app corpus demand + an RE2-class vector set |
| 3 | `Map`/`Set` in v1 | deferred to v2 (JS-B9) — JSON-shaped data covers the app corpus |
| 4 | BigInt in v1 | deferred to v2 (JS-B9) |
| 5 | Deterministic GC | v1 has none (framework §4.1); a pinned deterministic collector is a v2 item |
| 6 | Transcendental `Math` functions | v1 ban (JS-B17); v2 path is a **correctly-rounded** libm pinned by hash plus vectors |
| 7 | `toFixed` / `toPrecision` / `toExponential`, non-10 radix `toString` | deferred to v2 on **cost** grounds; the algorithms are pinned (annex A.4) and need no new law |
| 8 | Which Unicode version the chosen `ecma_edition` pins | **closed 2026-12-19:** both built images record `ecma_edition: "ECMA-262-2024"`, `unicode_version: "15.0.0"` in the manifest (`images/js-v1/`, `images/js-v1-a20/`); §1 already requires it to be recorded per image and immutable within one |
| 9 | Async / slot-call cancellation | **closed for v1**: no async (JS-B3), no responses (§2.5), no cancellation |
| 10 | Whether an error type vocabulary beyond one `Error` is needed | v1 has one builtin `Error`; catch-site discrimination is by `message`. Revisit if the app corpus needs typed catches |
| 11 | Whether `throw` should accept a variable rather than only `new Error(...)` | closed for v1 as the latter (statically decidable `name`/`message`); revisit if it proves too restrictive |

---

## 7. Annex A — Numeric Law

Annex A is **normative**. It is the law the `float-edge` vectors assert. It applies only
to images whose manifest has `language.floats: true`.

### A.1 Numeric literals → binary64

A numeric literal's mathematical value is rounded to the nearest IEEE-754 binary64
value, **ties to even**, regardless of how many significant digits the literal has.
`9007199254740993` is therefore exactly `9007199254740992`. The compiler MUST perform
this rounding exactly (arbitrary-precision arithmetic at compile time); it MUST NOT rely
on a host `strtod` unless that routine is proven correctly rounded and pinned.

### A.2 Floating-point operations

- Every `+ - * /` and `Math.sqrt` is a **correctly rounded** IEEE-754-2019 binary64
  operation in **round-to-nearest-ties-to-even**. No other rounding mode exists.
- **Prohibited:** fused multiply-add contraction, x87 or any extended-precision
  intermediate, `-ffast-math` or any value-changing optimization, reciprocal
  approximations, and any dependence on a host libm or host FPU behaviour.
- `±0` signs are preserved through arithmetic (`1 / -0 === -Infinity`).
- **NaN canonicalization:** whenever an operation produces a NaN, the result's bit
  pattern MUST be `0x7FF8000000000000`. NaN payloads never propagate.
- `Math.abs`, `floor`, `ceil`, `round`, `trunc`, `sign`, `min`, `max`, `fround`, `imul`,
  `clz32` are exact per ECMAScript. `Math.round` rounds ties toward `+∞`
  (`Math.round(-0.5)` is `-0`, `Math.round(2.5)` is `3`). `Math.min`/`Math.max`
  propagate NaN and order `-0` below `+0`. `Math.fround` is the exact binary64 →
  binary32 → binary64 round trip.
- `%` is truncating (sign of the dividend), never flooring.
- `Math.sqrt` of a negative operand is `NaN` (canonical).
- Integer-exact operations (`ToInt32`, `ToUint32`, shifts, `imul`, `clz32`) are exact
  and MUST NOT be implemented via floating point.

### A.3 `numberToString(x, 10)` — the number-to-string law

*(`Number::toString(x, 10)` in ECMAScript terms. Nothing is printed: no screen, no stream.
This is the pure function number → string, and the name used throughout this spec is
`numberToString`.)*

`String(x)`, `x.toString()`, template interpolation, string concatenation with a
number, and `JSON.stringify` of a number all use exactly this algorithm:

1. If `x` is NaN, return `"NaN"`.
2. If `x` is `+0` or `-0`, return `"0"`. *(The sign of zero is not part of the string.)*
3. If `x < 0`, return `"-"` concatenated with this algorithm applied to `-x`.
4. If `x` is `+∞`, return `"Infinity"`.
5. Otherwise, let `n`, `k`, `s` be integers such that `k ≥ 1`,
   `10^(k-1) ≤ s < 10^k`, `s × 10^(n-k) = x`, and **`k` is as small as possible**. If
   several `(n, k, s)` satisfy this, choose the `n` for which `s × 10^(n-k)` is closest
   in value to `x`; if two such `n` remain, choose the **larger** `n`.
6. If `k ≤ n ≤ 21`, return the `k` digits of `s` followed by `n - k` occurrences of `"0"`.
7. If `0 < n ≤ 21`, return the first `n` digits of `s`, then `"."`, then the remaining
   `k - n` digits of `s`.
8. If `-6 < n ≤ 0`, return `"0."`, then `-n` occurrences of `"0"`, then the `k` digits
   of `s`.
9. Otherwise, if `k = 1`, return the single digit of `s`, then `"e"`, then `"+"` if
   `n - 1 > 0` or `"-"` if `n - 1 < 0`, then the decimal representation of `|n - 1|`.
10. Otherwise, return the first digit of `s`, then `"."`, then the remaining `k - 1`
    digits of `s`, then `"e"`, then `"+"` or `"-"` as in step 9, then the decimal
    representation of `|n - 1|`.

All sign characters are **U+002D** (hyphen-minus). The exponent has no leading zeros.
The **result** is normative; the algorithm used to reach it is free, provided it is
exact (an arbitrary-precision integer implementation, or a proven shortest-digit
algorithm such as Ryu with an exact fallback, are both acceptable). An implementation
MUST NOT delegate to a host `dtoa`, `printf`, or `Number.prototype.toString`.

### A.4 `Number.prototype.toFixed(f)` — pinned, NOT exposed in v1

`toFixed` is banned in v1 **on cost grounds, not correctness grounds** (JS-B17). The
algorithm is pinned here so that a future version needs no new law:

1. Let `f` be `ToIntegerOrInfinity(fractionDigits)`; if `f < 0` or `f > 100`, raise a
   fault (reserved ID R-19).
2. If `x` is NaN, return `"NaN"`.
3. If `x < 0`, the result is `"-"` prefixed to this algorithm applied to `-x`.
4. If `x ≥ 10^21`, return the result of annex A.3.
5. Otherwise, let `n` be the integer for which `n / 10^f - x` is as close to zero as
   possible; **if two such `n` exist, choose the larger** (ties away from zero on the
   magnitude). Let `m` be the decimal digits of `n`, left-padded with zeros to at least
   `f + 1` digits, with a `"."` inserted `f` digits from the right (omitted when
   `f = 0`).

### A.5 JSON number encoding

`JSON.stringify` of a number emits the annex A.3 string verbatim, except that `NaN`,
`+Infinity` and `-Infinity` are serialized as `null`. No exponent is ever rewritten, and
no thousands separators or locale formatting exist.

### A.6 Conformance method

The `float-edge` vectors MUST cover, at minimum: `0.1 + 0.2`, `-0` and `-0` conversion,
`1 / -0`, the smallest and largest denormals, `Number.MAX_VALUE`, `Number.MIN_VALUE`,
`2^53` and `2^53 + 1` as literals, `2^53 + 2`, `9007199254740993` as a literal,
`(2^53).toString()`, `1e21`, `1e-7`, `123456789012345680000`, `0.000001`, `5e-324`,
`1.7976931348623157e308`, `NaN`, `-Infinity`, and `%` on negative operands (`-7 % 2`,
`7 % -2`, `-7 % -2`). The suite MUST additionally include a generated property test: for
a pinned pseudorandom sequence of binary64 bit patterns, the implementation's
`numberToString` output MUST equal a reference implementation that computes annex A.3
with exact integer arithmetic. Round-tripping (`Number(String(x)) === x` for all finite
`x`) MUST hold for every generated pattern. The reference is the independent vector
generator (§5.2), not a JS engine.

---

## 8. Annex B — Pinned Algorithms

### B.1 `__seed()`

`__seed()` returns the run's 32-byte seed, supplied at the I/O boundary (framework §1.1),
encoded as **64 lowercase hex characters**. It is **raw and idempotent**: the same value
on every call, no internal counter, no hidden state, no derived stream. Programs that
need a stream derive one themselves from the seed value; the derivation is the program's
business and is deterministic by construction. There is no `rng.*` slot in v1. If a
pinned DRBG slot is ever added, it is a separately-decided in-runtime builtin with its
derivation pinned in this annex — it is not implied by `__seed()`.

### B.2 `Array.prototype.sort`

`sort` is a **stable top-down merge sort** with a fully pinned comparison order, so the
result is deterministic even if the comparator is not pure:

1. Let `n` be the array's `length`. If `n ≤ 1`, return.
2. `sort(lo, hi)`: if `hi - lo ≤ 1`, return. Let `mid = lo + floor((hi - lo) / 2)`.
   Recurse `sort(lo, mid)`, then `sort(mid, hi)`, then `merge(lo, mid, hi)`.
3. `merge(lo, mid, hi)`: with `i = lo`, `j = mid`, repeatedly take the **left** element
   when `Compare(a[i], a[j]) ≤ 0`, otherwise the right element; append the remaining run
   when either side is exhausted.
4. `Compare(x, y)`: if either `x` or `y` is `undefined`, the `undefined` element sorts
   **last** and the comparator is **not** called. Otherwise, with a comparator, let
   `v = ToNumber(comparator(x, y))`; if `v` is NaN, treat `v` as `+0`. Without a
   comparator, `Compare` is the abstract relational comparison of `ToString(x)` and
   `ToString(y)`.
5. The comparator is called with exactly two arguments and no `this`.

`reverse`, `fill`, `copyWithin`, `push`, `pop`, `shift`, `unshift` operate in place with
ECMAScript semantics; `shift`/`unshift` are O(n) by contract, not an implementation
detail, because the cost is charged in steps.

### B.3 Key order (`OwnPropertyKeys`)

Record keys are enumerated in this order: first all **integer-like** keys (canonical
numeric strings in `[0, 2^32 - 2]`) in ascending numeric order, then all remaining string
keys in creation order. `Object.keys`, `Object.values`, `Object.entries` and
`JSON.stringify` all use this order. This is ECMAScript order — *not* plain insertion
order — and the `string` vectors cover it explicitly.

### B.4 Case mapping

`toUpperCase` and `toLowerCase` decode the UTF-8 byte sequence to codepoints, apply the
**locale-insensitive full case mappings** of the Unicode version recorded in the runtime
manifest (`language.unicode_version`), and re-encode as UTF-8. The mappings come from
`UnicodeData.txt` plus the **unconditional** entries of `SpecialCasing.txt`, including
the **Final_Sigma** condition for `toLowerCase`. No locale, no language tag, no
tailoring. The tables MUST be embedded in the runtime image and pinned by hash; the
implementation MUST NOT consult a host ICU or host locale. Known-answer vectors:
`"ß".toUpperCase() === "SS"`, `"İ".toLowerCase()` has byte length 4,
`"ΑΣ".toLowerCase() === "ας"` (Final_Sigma), `"ﬁ".toUpperCase() === "FI"`.

---

## 9. Annex C — Pinned Tables

### C.1 Unicode

`language.unicode_version` in the runtime image manifest names the exact Unicode version. The
case-mapping tables (annex B.4) and any code-point classification used by the
implementation are pinned by hash in the manifest. A different Unicode version is a new
image.

### C.2 Runtime fault table

Engine-raised faults are `Error` values with these **exact** `name` and `message`
strings. Host- or engine-worded messages are a determinism violation. Every fault here
is **catchable**; it reaches `status` only when uncaught (§4.2).

| ID | `name` | `message` | Raised when | Status if uncaught |
|---|---|---|---|---|
| R-01 | `Error` | `shape mismatch: value does not conform to declared shape` | `JSON.parse` or `Object.assign` produces a value outside the declared shape | `SHAPE_MISMATCH` |
| R-02 | `Error` | `array index out of bounds` | array write with index > `length` or a non-integer index | `ARRAY_BOUNDS` |
| R-03 | `Error` | `string offset is not on a codepoint boundary` | dynamic `slice`/`substring`/`split`/`codePointAt` offset is misaligned | `STRING_BOUNDARY` |
| R-08 | `Error` | `cyclic structure in JSON.stringify` | `JSON.stringify` encounters a cycle | `UNCAUGHT` |
| R-09 | `Error` | `invalid JSON at offset N` | `JSON.parse` fails; `N` is the byte offset in the UTF-8 input | `UNCAUGHT` |
| R-13 | — | *(retired 2026-12-13 — no host-supplied slots exist; the ID is not reused)* | — | — |
| R-17 | `Error` | `slot argument is not JSON-shaped` | `__call` argument is not JSON-shaped | `UNCAUGHT` |
| R-21 | `Error` | `JSON nesting depth exceeded` | canonical JSON nesting exceeds 64 | `UNCAUGHT` |

The four limit messages in §4.3 (`step limit exceeded`, `cycle budget exhausted`,
`memory limit exceeded`, `allocation size overflow`, plus frame/output limit reasons) are
**outcome reasons, not Error values**: they are terminal, never catchable, and are not in
this fault table.

`R-04`…`R-07`, `R-10`…`R-12`, `R-14`…`R-16`, `R-18`, `R-20` are **reserved**; `R-13` is
retired (2026-12-13 — there are no host-supplied slots) and is not reused; `R-19` is
reserved for the `toFixed` range fault in annex A.4, which is unreachable in v1 because
`toFixed` is banned. The next fault added to this table takes the next free ID and MUST
ship with a `limits` vector in the same commit.

---

## 11. Annex D — 0.2.x extensions (pre-written; normative only when activated)

**Status:** written 2026-12-19 for the `0.2.x` backlog (framework §9.2). **None of this is
in force for v1 images.** Activation is by the runtime image manifest, not by an edit to
this file: an image whose manifest declares `language.spec_version` `2.0.0` and the
matching `language.extensions` entries is governed by the annex sections named below; an
image at `1.0.0` keeps every v1 ban (JS-B9, JS-B17) and every v1 table verbatim.

**Activation rule (all extensions).**

- `language.extensions` is a manifest array of extension ids — `map-set`, `bigint`,
  `libm`, `number-formats`, `gc` — canonical JSON, sorted, no duplicates. The key is
  **legal only when `language.spec_version` is not `1.0.0`**; a 1.0.0 manifest carrying
  the key, an unknown id, a duplicate, or an unsorted list is the boundary reject `IO-B11`.
- Each extension is a **new image** (new `image_id`): an image with an extension is never
  byte-identical to a v1 image, and a script compiled against it is a different artifact.
- Each extension activates **only** the changes listed in its subsection; everything else
  in this spec, including all other bans, applies unchanged.
- Each extension MUST ship its own vectors and reject vectors (`vectors/README.md`) in the
  same commit that first builds an image with it; the v1 vector corpus stays byte-identical.

**Faults added by Annex D.** These use IDs already reserved in annex C.2 (no new R-number
reused from a live row). All are **catchable**; `name` is always `Error`; each message
string is byte-exact and carries no location.

| ID | Situation | Pinned message | Extension |
|---|---|---|---|
| R-04 | non-primitive key/value passed to `Map`/`Set` | `map key must be a primitive` | `map-set` |
| R-05 | arithmetic or bitwise operation mixing bigint and number | `cannot mix BigInt and other types` | `bigint` |
| R-06 | bigint division or remainder by `0n` | `division by zero` | `bigint` |
| R-07 | `BigInt(...)` conversion from an invalid string or non-integer number | `invalid BigInt string` | `bigint` |
| R-10 | radix argument not an integer in 2…36 | `radix out of range` | `bigint`, `number-formats` |
| R-11 | `toPrecision` p outside 1…100 or `toExponential` digits outside 0…100 | `precision out of range` | `number-formats` |
| R-12 | `JSON.stringify` of a bigint | `cannot serialize a BigInt` | `bigint` |
| R-14 | `**` with a negative bigint exponent (computed operand) | `exponent must be non-negative` | `bigint` |
| R-19 | `toFixed` digits outside 0…100 (reserved for this in annex C.2) | `toFixed digits out of range` | `number-formats` |

### D.1 `map-set` — `Map` and `Set`

**Surface.** `Map` and `Set` join the global bindings. Constructors: `new Map()`,
`new Map(entries)` where `entries` is an **array of `[key, value]` two-element arrays**
(iterators do not exist; arrays are the only iterable, §2.2), `new Set()`, `new Set(values)`
with `values` an array. No other constructor form.

**Key law.** Keys and Set values are **primitives only**: string, number, boolean, `null`,
`undefined` (and bigint when `bigint` is also active). A record, array, function or `Error`
used as a key is a compile reject when statically evident (a literal operand), otherwise
the run-time fault R-04. Key equality is **SameValueZero**: `NaN` equals `NaN`; `+0` and
`-0` are the same key; no coercion (`1` and `"1"` differ).

**Ordering.** Iteration, `keys`/`values`/`entries` and `forEach` order is **insertion
order**. Updating an existing key leaves its position; `delete` removes it; re-adding a
deleted key appends it at the end. `size` is the entry count; `clear()` empties the
structure.

**Methods.**

| Receiver | Method | Result |
|---|---|---|
| `Map` | `set(k, v)` | `this` (chainable); insert or update |
| `Map` | `get(k)` | value or `undefined` |
| `Map` | `has(k)` | boolean |
| `Map` | `delete(k)` | boolean (true iff the key was present) |
| `Map` | `clear()` | `undefined` |
| `Map` | `size` | number (read-only property) |
| `Map` | `forEach(cb)` | `undefined`; `cb(value, key, map)` in insertion order |
| `Map` | `keys()` / `values()` / `entries()` | **arrays** (not iterators): keys; values; `[key, value]` pairs — all in insertion order |
| `Set` | `add(v)` | `this` (chainable) |
| `Set` | `has(v)` | boolean |
| `Set` | `delete(v)` | boolean |
| `Set` | `clear()` | `undefined` |
| `Set` | `size` | number (read-only) |
| `Set` | `forEach(cb)` | `undefined`; `cb(value, value, set)` in insertion order |
| `Set` | `values()` | array in insertion order |

**Ban change.** JS-B9 loses `Map` and `Set` only; its remaining entries stay banned. The
`map-set` reject vector mirrors JS-B9's reduced scope.

**No JSON surface.** `JSON.parse` never produces them; a `Map`/`Set` in a position where
JSON is required (including `JSON.stringify` and a slot argument) is the existing
shape/JSON fault — it is not silently turned into `{}` or `[]`.

**Cost/model.** Entries live in runtime linear memory under the §4.1 model and count
against `run_memory_limit`. Hashing and growth strategy are implementation-defined and
unobservable; iteration order is insertion order, never bucket order, so the hash function
cannot leak. Adversarial keys may be slow but are metered and end at `STEP_LIMIT`.

### D.2 `bigint` — `BigInt`

**Values.** A new primitive type `bigint`: an arbitrary-precision signed integer, size
bounded only by the memory ceiling. `typeof` gains the string `"bigint"` (seven pinned
results). `BigInt` joins the globals as a conversion function (`BigInt(x)`); `new BigInt`
is a compile reject (no constructor and no prototype methods on it other than `toString`).

**Literals & syntax.** Decimal, `0x`, `0o`, `0b` integer literals with the `n` suffix;
fractional or exponent BigInt literals are a compile reject. `0n` is the only zero form.

**Operators.** `+ - * / % **`, unary `-`, `~`, bitwise `& | ^`, shifts `<< >>` (arithmetic
right shift; `>>>` on a bigint is a compile reject), `++`/`--`, and the compound
assignments of those. `/` truncates toward zero; `%` takes the dividend's sign. `**`
requires a non-negative bigint exponent: a literal negative exponent is a compile reject,
a computed negative exponent is the run-time fault R-14 (`exponent must be non-negative`).
- **No arithmetic mixing:** an arithmetic or bitwise operation with one bigint and one
  number operand is the run-time fault R-05. Comparisons (`== != === !== < > <= >=`) between
  bigint and number follow ECMAScript numeric comparison exactly (mathematical, no
  rounding); `===`/`!==` are false/true across types. Unary `+` on a bigint is a compile
  reject (ECMAScript).
- **Failures:** division/remainder by `0n` → R-06. `BigInt(x)` on a string not matching
  ECMAScript's `StringIntegerLiteral` (optional `+`/`-`, ASCII whitespace trimmed, decimal
  digits only, no `n`), or on a number that is not an integer or not finite → R-07.
- `Number(bigint)` is allowed and rounds to nearest-even binary64 (`±Infinity` when out
  of range).

**Conversions.** `BigInt.prototype.toString(radix)`: radix absent means 10; radix must be
an integer 2…36 else R-10; output is exact, lowercase digits, `-` prefix for negatives.
String concatenation with a string is allowed (`"x" + 1n` = `"x1"`, via the exact decimal
form); no other implicit coercion exists. `JSON.stringify` of a bigint → R-12;
`JSON.parse` never yields one.

**Cost/model.** Values live in runtime linear memory (limb arrays), count against
`run_memory_limit`, and every operation is charged in steps/cycles as a function of limb
counts (worst case, not the value's data pattern beyond its size). No host big-integer
library result may enter the proof: arithmetic is in-runtime and proven.

### D.3 `libm` — correctly-rounded `Math` transcendentals and `**`

**Released surface.** `Math.sin cos tan asin acos atan atan2 sinh cosh tanh asinh acosh
atanh exp expm1 log log1p log2 log10 pow cbrt hypot`, the `**` and `**=` operators
(`a ** b` is exactly `Math.pow(a, b)`), and the already-present constants. These are
released from JS-B17; everything else in JS-B17 stays banned unless another extension
releases it.

**The law.** Each released function returns the **correctly rounded** (ties to even)
binary64 value of the exact real mathematical function applied to its IEEE-754 inputs read
as exact values — not an approximation, not a host `libm` result, not a double-rounded
polynomial. Special values and signs follow ECMAScript exactly (`NaN` canonicalization;
`Math.pow(±1, ±Infinity)` = `NaN`; `Math.pow(NaN, 0)` = `1`; `Math.hypot` sums squares
without intermediate overflow/underflow and rounds once; `Math.log2`/`log10` are the exact
logarithms, not `log(x)/log(2)`).

**Pinned implementation.** The runtime carries one exact algorithm family (integer/table
argument reduction + high-precision fixed-point polynomial, at least 122 bits of working
precision, one final rounding), identified in the manifest as
`libm: {"id": "<id>", "hash": "<sha384 of the implementation source>"}` and listed in the
image manifest. A function whose correct rounding cannot be established stays banned.

**Oracle.** Activation requires an **independent** arbitrary-precision oracle (integer/
rational arithmetic, not the runtime implementation) generating vectors for hard-to-round
cases, special values, signed zeros and boundaries, plus reject vectors for the still-banned
functions. A released function without full vector coverage stays in JS-B17.

**Cost.** Calls are charged conservatively at the worst-case path (not data-dependent) so
step and cycle metering stay deterministic.

### D.4 `number-formats` — exact `Number` conversions

**Released surface.** `Number.prototype.toFixed(f)`, `toPrecision(p)`, `toExponential(f)`,
and `toString(radix)` for radix 2…36 (radix 10 is unchanged). Released from JS-B17; the
transcendental list and `**` remain banned unless `libm` is active.

**Law.** Exactly ECMAScript's algorithms on the exact binary64 value: `toFixed` per annex
A.4; `toPrecision` and `toExponential` as placed in ECMAScript by the manifest's
`ecma_edition`. Decimal rounding is on the exact rational value (never through a decimal
approximation), tie rule: choose the integer nearest `x·10^f`; on a tie choose the larger
integer. Radix `toString` is the exact shortest representation whose digits round-trip to
the same binary64 value (ECMAScript's radix step), generated by exact rational arithmetic,
lowercase digits. `-0` prints as `0` in decimal forms (`(-0).toFixed(2)` = `"0.00"`);
`NaN`/`±Infinity` print as `"NaN"`/`"Infinity"`/`"-Infinity"`. Arguments go through
`ToIntegerOrInfinity` first; an undefined digits argument means `0` for `toFixed`/
`toExponential`, and the shortest form for `toPrecision`.

**Faults.** `toFixed` digits outside 0…100 → R-19; `toExponential` digits outside 0…100 or
`toPrecision` p outside 1…100 → R-11; radix not an integer in 2…36 → R-10. All catchable.

**Cost.** Conversion work is charged in steps/cycles by digit/limb count (worst case).
No host formatting may enter the proof.

### D.5 `gc` — deterministic collection, language-visible consequences

The collector is a runtime property (framework §9.2.2); the language surfaces only these
consequences:

- No new observable: `memory_used` is still not a receipt field (§3.3); no finalizers, no
  weak references (`WeakRef`/`FinalizationRegistry` stay in JS-B9), no identity-derived or
  address-derived values.
- A run whose live data fits `run_memory_limit` completes regardless of total allocation;
  a run whose live data does not fit ends `MEMORY_LIMIT` at the pinned reason,
  deterministically at the **same allocation** for the same input (the collection schedule
  is a function of allocation history, never wall-clock or host memory pressure).
- `output_hash` and `status` are identical to a no-GC reference run given the same
  limits. `steps_used` and the cycle counter include the collector's metered work (the
  no-GC build and the GC build are different images and may report different `steps_used`,
  but each is deterministic for its own image).
- Cyclic structures (an array or record that contains itself) are collectable; the
  collector's handling of a cycle is not observable.

## 10. Revision Log

| Date | Change |
|---|---|
| 2026-12-11 | Initial draft: grammar, laws, JS-B1…B10, limits, vectors. |
| 2026-12-12 (a) | Closed the whitelist; made JS-B4/B8/B10 statically decidable; added the memory model, the seed channel, the closed slot table, annexes A/B/C, the `limits` vector class and the oracle scope statement. |
| 2026-12-12 (b) | Review directives 2–5, 9 and the follow-up rulings applied. **Strings are now UTF-8 byte sequences** with free byte indexing and alignment enforced at slice boundaries and output commit (constant → compile reject, dynamic → `STRING_BOUNDARY`), plus the verbatim language-identity clause. **Arrays are dynamic** with pinned growth semantics; the "fixed-shape" contradiction is gone and JS-B16 covers holes with the constant/dynamic split. **Records are statically shaped** with the `// shape:` annotation, the pinned type grammar (incl. `null` and optional fields reading as `null`), the `JSON.parse` declared-shape ruling and the `Object.assign` restriction. **JS-B4/B8/B10 rewritten** to "no dynamic shape" / "no accessors" / "`this` is banned". **Rules renumbered**: writer's JS-B11–B16 adopted verbatim (labeled break, `for..in`, comma, `instanceof`, `__proto__`/`constructor`/`prototype`, sparse arrays); the previous B11–B13 became **B17** (approximated numerics), **B18** (catch-all), **B19** (hostcall slot-literal). **One builtin `Error` only**, no subclasses; `throw` operand pinned to `new Error(...)`. `toFixed`/`toPrecision` banned on **cost** grounds with annex A.4 retained as the pinned algorithm. `charCodeAt`/`fromCharCode`/`String.raw` removed (UTF-16 concepts). **`__seed()`** replaces the DRBG: 64 lowercase hex, raw, idempotent; no `rng.*` in v1. **Status enum pinned** (9 values) with the catchability split and the minimal outcome document whose `status` must equal the receipt's. Optional fields always serialize their key, distinct from module-level absent-≠-null. Fault table rewritten with `name` always `Error`. Oracle re-scoped to an independent vector generator with a per-vector `oracle` flag. |
| 2026-12-13 | **No host surface** (framework §3.5). §2.5 rewritten as the in-interpreter I/O surface: `readInput`/`__seed` read the input region, `output.write`/`outbound.request` append to the output region; no host-supplied variant of any slot exists, so there is no admission step and no "slot not admitted" fault — **R-13 retired** (ID not reused) and R-17 reworded to `slot argument is not JSON-shaped`. Floats are always in-interpreter (P-01 outcome (b) retired). JS-B3/B6/B19 reworded around the in-interpreter seam. Vector class `hostcall` renamed `slot`. Target ISA set to RV64I strict (no M) per the backend ruling. Gas limit: interpreter-self-enforced, a backend trap is outside the receipt model (framework §3.3). |
| 2026-12-13 (b) | **Terminology: guest → interpreter** (framework §2 glossary). The module's program is one fixed thing, so the generic zkVM word is retired as a product term: `guest manifest` → `interpreter image manifest`, `in the guest` → `in the interpreter`, `retired guest instructions` → `retired machine instructions`, `guest image` → `interpreter image`. *Guest ABI* stays only where it describes the backend's own documentation. No wire change. |
| 2026-12-13 (c) | **Ruling ① (framework §3.3):** the gas limit counts **interpreter steps**, self-counted and committed by the interpreter in the bound claim tuple — not retired machine instructions. The outcome document still does not repeat the count. |
| 2026-12-15 | **Rename (framework §4.3, ruling 2026-12-15):** `gas_limit` → `step_limit`, `gas_used` → `steps_used`, `GAS_LIMIT` → `STEP_LIMIT`. §4.1 table row label `gas` → `steps`; §4.2 catchability sentence and §6 limits vector wording follow; annex B.2's "charged to gas" → "charged in steps". Historical rows keep the names in force at their dates. |
| 2026-12-16 | **Tenth status `INTERNAL_FAULT` added** (framework ruling, 2026-12-16). The interpreter's own-invariant status: set when the interpreter detects a violation of its own memory or execution rules (e.g. an access to reserved guest address 0) and halts cleanly. Terminal, never catchable; no program compiled under this spec is supposed to reach it. §4.2 enum + catchability split and §4.3 outcome document updated; the `limits` vector class notes the verifier-side synthetic receipt that covers it instead of a script vector. |
| 2026-12-16 (b) | **`exit_code` values pinned** (framework §3.3): `OK=0 … INTERNAL_FAULT=9`, in enum order; verifier `VR-B7` checks against this one map. `INTERNAL_FAULT` outcome document explicitly carries no sub-code in v1 — diagnostics out-of-band (the image build + a reproducing case identify the invariant). | 
| 2026-12-16 | **Input size limit:** `input_bytes` ≤ manifest `max_input_bytes`, enforced at the boundary (`IO-B6`); listed in the §4.1 limits table (framework §1.1, §1.2). |

| 2026-12-18 | **No silent limit failures; guest-checked cycle budget.** §4.1 adds the `cycles (prover capacity)` row (`max_cycles`, guest self-counted). §4.3 outcome documents now carry a pinned `error.message` for every non-OK status, including `cycle budget exhausted` under `STEP_LIMIT` and `allocation size overflow` under `MEMORY_LIMIT`; pre-receipt failures use a host failure log. `limits` vectors add the cycle-budget trip. |

| 2026-12-18 (b) | Terminology + memory64 review: `memory_limit` → `run_memory_limit`, references to interpreter → runtime per `spec/TERMS.md`; memory64 widths pinned (addresses i64; lengths/indices/branch conditions i32); explicit failure reasons and limit names unchanged. |

| 2026-12-18 (c) | Naming cleanup: `max_image_memory` → `max_image_memory_bytes`, `max_frames` → `max_call_depth`, status `FRAME_LIMIT` → `CALL_DEPTH_LIMIT` (exit code 7 unchanged). |

| 2026-12-19 | **Annex D added: 0.2.x deferred extensions pre-written, inactive for v1.** Activation via manifest `language.spec_version` 2.0.0 + sorted `language.extensions` (`map-set`, `bigint`, `libm`, `number-formats`, `gc`); D.1 `Map`/`Set` surface, primitive-key law, insertion order, array-returning iteration; D.2 `BigInt` literals/operators/`typeof "bigint"`/faults; D.3 correctly-rounded `Math` transcendentals + `**` with a pinned high-precision implementation and independent oracle; D.4 exact `toFixed`/`toPrecision`/`toExponential`/radix `toString`; D.5 GC language consequences. Fault rows R-04/05/06/07/10/11/12/14/19 declared for Annex D only. OQ 8 closed (manifest already records ECMA-262-2024 / 15.0.0). |
