# vectors/extensions/ — Annex D extension vectors (2.0.0)

`vectors/` remains the byte-identical v1 corpus (strict runner 102/102).
`vectors/extensions/` holds extension vectors activated by a 2.0.0 manifest:

- `map-set/` — Annex D.1 `map-set` conformance cases in the same `case.json`
  schema as v1; `oracle: true` cases are checked against the independent
  from-spec Python oracle `compiler/tools/f14-map-set-oracle.py`.
- `reject/` — activation/boundary cases: JS-B9 reduced scope (Map/Set accepted
  only with `map-set`; WeakMap/other bans retained) and static-literal
  non-primitive key compile rejects (R-04 message).

- `number-formats/` — Annex D.4 exact `toFixed`, `toPrecision`,
  `toExponential`, and radix 2..36 `toString` conformance cases (independent
  from-spec oracle + Rust runtime differential calls).
- `number-formats-reject/` — v1 JS-B17 rejects, extension-only releases, and
  still-banned D.4-adjacent constructs.
- `libm/` — released Annex D.3 subset (`Math.cbrt`, `Math.hypot`) conformance
  cases with an independent exact-Fraction oracle and Rust differential calls.
- `libm-reject/` — v1 JS-B17 rejects and residual unreleased JS-B17 functions
  (`sin`/`cos`/`tan`/`exp`/`log`/`pow`/`**`) under the `libm` extension.
- `bigint/` — Annex D.2 `bigint` literals/type, arithmetic, exponent/bitwise,
  mixed comparisons, conversions, assignment/update, faults and determinism
  conformance cases with independent Python-integer oracle + Rust calls.
- `bigint-reject/` — v1 JS-B9 BigInt rejects and compile rejects (`new BigInt`,
  unary `+`, `>>>`, literal negative exponent, `>>>=`, `**=`).
- `f20-json-number/` — canonical JSON number fast-path vectors (integers, -0,
  large ints, fractions, exponent forms, specials, dynamic safe integers) with
  an independent exact-A.3 oracle gate (`compiler/tools/f20-json-number-gate.mjs`).

Run the strict gates:

```bash
node compiler/tools/f14-map-set-gate.mjs
# F14 MAP-SET PASS: conformance=8 oracle=4 reject=5 activation=ok v1_corpus=unchanged
node compiler/tools/f18-number-formats-gate.mjs
# F18 NUMBER-FORMATS PASS: conformance=18 oracle_calls=146 rust_diff=ok reject=9 activation=ok v1_corpus=unchanged
node compiler/tools/f17-libm-gate.mjs
# F17 LIBM PASS: conformance=7 oracle_calls=74 rust_diff=ok reject=11 activation=ok v1_corpus=unchanged
node compiler/tools/f15-bigint-gate.mjs
# F15 BIGINT PASS: conformance=8 oracle_calls=119 rust_diff=ok reject=9 activation=ok v1_corpus=unchanged
node compiler/tools/f20-json-number-gate.mjs
# F20 JSON-NUMBER PASS: vectors=5 oracle=5 fastpath=ok outbound_const=475B dynamic_helper=ok runtime_exact=ok v1_corpus=unchanged
```
