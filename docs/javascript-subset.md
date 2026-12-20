# The provable JavaScript subset

> Plain-language guide. The complete normative rules are
> [`../spec/language/js.md`](../spec/language/js.md). Where this summary and the spec
> disagree, the spec wins.

Provable JS is a **closed subset of JavaScript** designed for deterministic zk
execution. It does not try to be a browser engine or a Node runtime; it keeps the parts
of JS that are useful for data/string/array/JSON programs and removes everything that
depends on the host, on time, on random, on locale, or on unproven numerics.

**The whitelist is closed.** Anything not listed in the language spec is rejected at
compile time with a rule ID (usually `JS-B18`). There is no grey zone.

## Quick example

```js
const name = readInput();
const seed = __seed();               // 64 lowercase hex chars, idempotent
const digest = __call("crypto.sha256", [name + seed]);
__call("output.write", ["hello " + name + " " + digest]);
```

A script runs top-level; there is no `main()` wrapper. `output.write` appends to the
output; the concatenation of its calls is `output_bytes`. On a failed run the partial
output is discarded and an outcome document is returned instead.

## Values

| type | behaviour |
|---|---|
| **number** | IEEE-754 binary64, the only numeric type. Every operation correctly rounded. NaN is canonicalised to `0x7FF8000000000000`; `+0` and `-0` are distinguished. |
| **string** | a **UTF-8 byte sequence**. `length` is the byte length and indexing is by byte offset. Boundaries are checked at `slice`/`substring` and at output commit; a bad dynamic boundary raises `STRING_BOUNDARY`. Lone surrogates cannot be constructed. |
| **boolean / null / undefined** | standard ECMAScript values. |
| **array** | dense, integer-indexed from 0. No holes ever. A constant out-of-range index write is a compile reject; a dynamic out-of-range write raises `ARRAY_BOUNDS`; `splice` and iterator-returning methods are banned in v1. |
| **record** (plain object) | string keys only, **statically shaped**. The key set is fixed at literal creation or by a `// shape:` annotation; unknown key reads are compile errors. Optional fields read as `null` when absent. |
| **function** | closures only. No `this`, `arguments`, `prototype`, `class`, `new` (except `new Error`). |
| **Error** | one built-in `Error` with `name` and `message`; no subclasses/`stack`/`cause`. |

## Shapes and records

Records must have a shape known at compile time. Use a shape annotation at the top of a
script (or a function body):

```js
// shape: { id: number, name: string, tags: array-of<string>, meta?: record{ ok: boolean } }
const user = JSON.parse(readInput());
__call("output.write", [user.name]);
```

`JSON.parse` **requires** a declared shape at the call site. A mismatch is the runtime
outcome `SHAPE_MISMATCH`, not a silent reinterpretation. `JSON.stringify` is canonical:
no whitespace, `OwnPropertyKeys` order, raw UTF-8 (not `\u` escapes), no `toJSON`.

## Syntax and operators

Supported: `const`, `let`, function declarations/expressions, arrow functions, blocks,
`if/else`, `switch`, `for(;;)`, `for..of` (arrays only), `while`, `do..while`, unlabeled
`break`/`continue`, `try/catch/finally`, `throw new Error(...)`, `return`; numeric
(decimal, `0x`, `0o`, `0b`, exponent, `_` separators), string, template literals
(untagged), arrays, objects (literal keys/shorthand), destructuring, default/rest
parameters, array/call-argument spread, `?.` property access, `??`.

Operators: `+ - * / %`, unary +/-, `++/--`, comparisons `== != === !== < > <= >=`, bitwise
`& | ^ ~ << >> >>>` (with ECMAScript ToInt32/ToUint32), logical `! && || ??`, `?:`,
compound assignments, `typeof`, `in`, `void`, string concatenation with `+`.

Notable semantics: `%` is **truncating** (the result takes the sign of the dividend);
`NaN` is unequal to everything; `+0 === -0`; shift counts are modulo 32.

## Built-ins (closed set)

- **Globals:** `undefined`, `NaN`, `Infinity`, `readInput`, `__seed`, `__call`,
  `parseInt`, `parseFloat`, `String`, `Number`, `Boolean`, `Array`, `Object`, `JSON`,
  `Math`, `Error`.
- **String:** `fromCodePoint`; `length`, `slice`, `substring`, `indexOf`, `lastIndexOf`,
  `includes`, `startsWith`, `endsWith`, `split` (non-empty separator), `replace`,
  `replaceAll`, `toUpperCase`, `toLowerCase` (pinned Unicode tables), `trim*`,
  `repeat`, `padStart`, `padEnd`, `codePointAt`, `at`, `concat`, `toString`, `valueOf`.
- **Number:** `isInteger`, `isFinite`, `isNaN`, `parseInt`, `parseFloat`, `EPSILON`,
  `MAX_SAFE_INTEGER`, `MIN_SAFE_INTEGER`, `MAX_VALUE`, `MIN_VALUE`, `POSITIVE_INFINITY`,
  `NEGATIVE_INFINITY`, `NaN`; `toString` (radix 10 only), `valueOf`.
- **Array:** `isArray`, `of`; `length`, `map`, `filter`, `forEach`, `reduce`,
  `reduceRight`, `find`, `findIndex`, `findLast`, `findLastIndex`, `some`, `every`,
  `includes`, `indexOf`, `lastIndexOf`, `slice`, `concat`, `join`, `push`, `pop`,
  `shift`, `unshift`, `sort` (pinned stable merge sort), `reverse`, `flat`, `flatMap`,
  `at`, `fill`, `copyWithin`, `toString`, `valueOf`.
- **Object:** `keys`, `values`, `entries`, `is`, `hasOwn`, `assign` (statically shaped
  values only).
- **Math:** constants `E`, `PI`, `LN2`, `LN10`, `LOG2E`, `LOG10E`, `SQRT2`, `SQRT1_2`;
  `abs`, `floor`, `ceil`, `round`, `trunc`, `sign`, `sqrt`, `min`, `max`, `fround`,
  `imul`, `clz32`.
- **JSON:** `parse` (with declared shape), `stringify` (one argument, canonical output).
- **Error:** `new Error(message)` only.

## I/O and entropy

There is no host surface. Every effect reads or writes runtime memory only.

| call | effect |
|---|---|
| `readInput(): string` | the run's `input_bytes` decoded as UTF-8; invalid UTF-8 is a boundary reject before the run |
| `__seed(): string` | the run's 32-byte seed as 64 lowercase hex characters; idempotent; the only entropy source |
| `__call("output.write", [string])` | append UTF-8 output bytes in call order |
| `__call("crypto.sha256", [string])` | 64-char lowercase hex SHA-256 of the UTF-8 argument (in-runtime / precompile, proven) |
| `__call("outbound.request", [object])` | append an outbound declaration; contributes to `receipt.outbound_requests` |

Call names must be **string literals** from the table above (`JS-B19`).

## Limits and outcomes

There is **no guest step/cycle meter**. The limits that remain are semantic:

| limit | set by | status on trip |
|---|---|---|
| memory | image `max_image_memory_bytes`, lowered by run `run_memory_limit` | `MEMORY_LIMIT` |
| call depth | image `max_call_depth` (1024) | `CALL_DEPTH_LIMIT` |
| output size | image `max_output_bytes` | `OUTPUT_LIMIT` |
| input/artifact/script size | image ceilings | boundary/publish rejects (no receipt) |

The nine status values are `OK`, `ARRAY_BOUNDS`, `SHAPE_MISMATCH`, `STRING_BOUNDARY`,
`UNCAUGHT`, `MEMORY_LIMIT`, `CALL_DEPTH_LIMIT`, `OUTPUT_LIMIT`, `INTERNAL_FAULT`.
On a non-`OK` status the output bytes are a canonical JSON outcome document with a
pinned message.

## What is rejected

Highlights of the closed rules (full list with rule IDs in `spec/language/js.md` §3):

- `Math.random`, `Date`, wall-clock/entropy reads — no nondeterminism (`JS-B1`).
- `eval`, `new Function`, dynamic `import`, `bind/call/apply` (`JS-B2`).
- `async`/`await`, generators, `Promise`, timers (`JS-B3`).
- Dynamic shapes, computed keys, object spread, `delete`, `__proto__`, `Proxy`,
  `Reflect` (`JS-B4`).
- `RegExp` in v1 (`JS-B5`); ambient globals (`JS-B6`); built-in prototype mutation
  (`JS-B7`); accessors/coercion hooks (`JS-B8`); `Symbol`/`BigInt`/Map/Set/typed arrays in
  v1 (`JS-B9`).
- `this`, `arguments`, `new.target`, `super` (`JS-B10`); labeled loops (`JS-B11`);
  `for..in` (`JS-B12`); comma operator (`JS-B13`); `instanceof` (`JS-B14`); prototype-chain
  property reads (`JS-B15`); sparse arrays (`JS-B16`).
- `**`, `**=`, transcendental `Math` functions, `toFixed`/`toPrecision`/`toExponential`,
  radix `toString` — banned in v1 because they are approximated or costly (`JS-B17`);
  some return as explicit 2.0 extensions.
- Anything else unlisted (`JS-B18`); non-literal `__call` names (`JS-B19`).

**v1 has no `class`, `var`, `for..in`, regex, `Date`/random, `async`, `BigInt`, `Map`/
`Set`, typed arrays, `this`.** Those are deliberate, not bugs.

## 0.2 extensions (activated per image manifest)

Extension gates allow opt-in language growth while 1.x stays fixed:

| extension | adds |
|---|---|
| `map-set` | `Map` and `Set` with primitive keys and deterministic insertion order |
| `bigint` | `BigInt` values, arithmetic, radix/string conversions |
| `libm` | correctly-rounded `Math.cbrt`, `Math.hypot` only (others stay banned) |
| `number-formats` | exact `toFixed`, `toPrecision`, `toExponential`, radix-2..36 `toString` |
| `gc` | deterministic garbage collection (pre-written) |

Activation is part of the image manifest; it never changes the output function of an
existing image.
