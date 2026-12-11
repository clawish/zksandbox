# language/js.md — The Provable JS Language

<!-- zksandbox spec/language/js.md — decisions stay challengeable; rulings cite the conversation that settled them. -->

| | |
|---|---|
| **Status** | ✏️ Draft (Allan review pending) |
| **Created** | December 11, 2026 |
| **Updated** | December 11, 2026 |
| **Framework** | [`../zksandbox.md`](../zksandbox.md) §6 — this file is the first language to qualify |
| **Reference oracle** | quickjs (differential testing; test fixture, not a maintained runtime) |

This file defines a **complete deterministic language** that descends from JavaScript:
its grammar, its numeric and string laws, and the constructs it rejects. It is
defined by what it **guarantees**, not by what it omits.

---

## 1. Identity & Contract

- **Name:** provable JS, `engine` language field value `js`
- **Contract:** for any program in this language, output is a pure function of `(artifact_hash, input_hash)` — byte-identical on every node, every year (framework §4)
- **Target:** RV32IM guest via the AOT pipeline (framework §5); RV64 successors inherit this definition unchanged — the language is machine-independent

---

## 2. Grammar — What Exists

### 2.1 Values
| Type | Law |
|---|---|
| number | IEEE-754 f64, one and only one numeric type (BigInt does not exist — see §6 open items) |
| string | UTF-8, byte-lengthed; indexing is by code unit, `length` is code units (JS law, pinned) |
| boolean, null, undefined | standard JS semantics |
| array | fixed-shape after first write; no sparse arrays |
| record (plain object) | shape-frozen at definition site; no property addition after freeze (JS-R4) |

### 2.2 Declarations & control flow
`const`, `let`, functions, arrow functions, closures, `if/else`, `switch`,
`for`, `for..of` (arrays), `while`, `do..while`, `break`, `continue`,
`try/catch/finally`, `throw` (Error values), template literals, destructuring,
spread (bounded), default parameters, rest parameters.

### 2.3 Built-ins (complete whitelist — anything not listed does not exist)
- **Number/String/Boolean/Array/Object:** the deterministic core —
  `String.prototype` (slice, indexOf, includes, split, replace with string
  args, toUpperCase/LowerCase, trim, repeat, padStart/End, codePointAt,
  concat, startsWith/endsWith), `Number` (isInteger, isFinite, isNaN,
  parseFloat, parseInt with radix), `Array.prototype` (map, filter, reduce,
  find, findIndex, some, every, includes, indexOf, slice, concat, join,
  push, pop, shift, unshift, sort with pinned comparator semantics, reverse,
  flat), `Object` (keys, values, entries, assign, freeze), `JSON` (parse,
  stringify with pinned canonical form — key order = insertion order, no
  pretty-printing)
- **Math:** all of `Math` except `random` (JS-B1)
- **Host surface:** `__call(name, args)` — the only I/O; `crypto.sha256` family
  and outbound-request dispatch ride the hostcall ABI (framework §3.3)

### 2.4 Canonical printing (the portability trap, pinned once)
Number→string conversion is **ECMAScript `Number::toString` shortest-roundtrip
form** (the `V8`/`quickjs` algorithm), specified in annex A of this file at
final review. `JSON.stringify` output is byte-exact per the pinned form above.
Printing is the most common cross-platform determinism failure in JS porting —
the vectors (§5) carry float-edge cases precisely for this.

---

## 3. Rejected Constructs (rule-cited)

Every rejection is a compile-time reject citing a rule ID — vectors (framework
§7) carry one case per rule proving the reject fires.

| Rule | Construct | Reason |
|---|---|---|
| JS-B1 | `Math.random`, `Date.now`, `new Date()` (arg-less), any wall-clock/entropy read | breaks the determinism law; randomness only via RunSeed |
| JS-B2 | `eval`, `new Function`, dynamic `import` | dynamic codegen is uncompilable AOT |
| JS-B3 | `async`/`await`, generators, timers (`setTimeout` etc.) | async reorders observable time; hostcalls are the single I/O seam |
| JS-B4 | property addition/deletion after shape freeze; `Proxy`, `defineProperty` | shape-frozen records only (R4) |
| JS-B5 | `RegExp` with backtracking (lookahead/lookbehind/backreferences) | nondeterministic time; RE2-safe class only — **open: total ban vs RE2-class (§6)** |
| JS-B6 | `globalThis`, `window`, any ambient global access | no ambient authority |
| JS-B7 | `prototype` mutation on built-ins | library drift = nondeterminism |
| JS-B8 | getters/setters with side effects | hidden state transition |
| JS-B9 | `Symbol`, `WeakMap`, `WeakSet`, `Map`/`Set` (v1) | v1 scope cut — JSON-shaped data only (§6) |
| JS-B10 | `this` outside class-free functions | `this` is a determinism sink; closure capture instead |

---

## 4. Limits (part of the contract, not diagnostics)

| Limit | Enforced | Value (v1) |
|---|---|---|
| loop gas | run-time (guest) | guest budget — zkDTVM cycle ceiling |
| memory | run-time (guest) | guest memory ceiling |
| output size | run-time | output_hash input bound (mirrors current VM result cap) |
| call depth | compile-time (static recursion check) + run-time | 1024 frames |
| script size | publish-time | artifact budget — rides manifest `maxBytes` discipline |

A tripped limit is a **defined outcome** (structured error, hash-committed), never a hang or a crash.

---

## 5. Vectors (owned by this language)

| Class | Contents |
|---|---|
| float-edge | shortest-roundtrip printing: `0.1+0.2`, `-0`, denormals, 2⁵³±1, NaN/Infinity canonical forms |
| string | UTF-8 boundaries, surrogate pairs, byte-length law, canonical JSON key order |
| control/closure | closures over loop vars, switch fallthrough, try/finally ordering, rest/spread bounds |
| hostcall | `crypto.sha256` passthrough, outbound request emission order |
| reject | **one case per rule JS-B1…B10** — proves the reject fires with the cited ID |
| determinism | same input → same output hash across: quickjs oracle, compiled artifact, repeated runs |

## 6. Open Questions

| # | Question | Leaning |
|---|---|---|
| 1 | RegExp: RE2-safe class (JS-B5 as written) vs total ban in v1 | total ban — revisit if app corpus demands |
| 2 | `Map`/`Set` in v1 | defer (JSON-shaped data covers app corpus) |
| 3 | f64 printing on RV32 soft-float: annex A exactness cost | measured in P1 spike (framework §9.1) |
| 4 | integer division/`%` semantics notes for negative operands | pin ECMAScript law; add vectors |
