# vectors-v2/ — Annex D extension vectors (2.0.0)

`vectors/` remains the byte-identical v1 corpus (strict runner 102/102).
`vectors-v2/` holds extension vectors activated by a 2.0.0 manifest:

- `map-set/` — Annex D.1 `map-set` conformance cases in the same `case.json`
  schema as v1; `oracle: true` cases are checked against the independent
  from-spec Python oracle `compiler/tools/f14-map-set-oracle.py`.
- `reject/` — activation/boundary cases: JS-B9 reduced scope (Map/Set accepted
  only with `map-set`; WeakMap/other bans retained) and static-literal
  non-primitive key compile rejects (R-04 message).

Run the strict gate:

```bash
node compiler/tools/f14-map-set-gate.mjs
# F14 MAP-SET PASS: conformance=8 oracle=4 reject=5 activation=ok v1_corpus=unchanged
```
