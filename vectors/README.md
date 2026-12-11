# vectors/ — conformance vectors

The determinism gate. Every vector is a program + input + expected output
(byte-exact). CI runs them in **this repo** (compiler + backend) and in **every
embedding host's CI** against its verifier — one contract, shared truth
(zksandbox.md §7).

| Class | Path | Owned by |
|---|---|---|
| float-edge | `float/` | language/js.md §5 |
| string | `string/` | language/js.md §5 |
| control/closure | `control/` | language/js.md §5 |
| hostcall | `hostcall/` | language/js.md §5 + zksandbox.md §3.3 |
| reject-cases | `reject/` | language/js.md §3 — one case per rule JS-B1…B10 |
| determinism | `determinism/` | zksandbox.md §4 — cross-implementation byte-identity |

**Executable vectors land with P1 compiler code.** This folder ships first as
structure + the harness contract below.

## Harness contract (v0.1)

- Each vector: `case.json` { name, rule?, script, input, expected_output_hash, oracle_output } + `script.js`
- `expected_output_hash` = SHA-256 of canonical output — the only field CI asserts
- Oracle field (`oracle_output`) is documentation; the hash is the truth
- Reject vectors: { name, rule, script } → compile must fail citing that exact rule ID
- Adding a rule to a language spec REQUIRES adding its reject vector in the same commit
