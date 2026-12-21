# Examples

Small runnable programs for the provable JavaScript subset. Each is a single
`.js` script using only the closed built-in surface
([`docs/javascript-subset.md`](../docs/javascript-subset.md)).

| script | shows |
|---|---|
| `echo.js` | `readInput()` round-trip |
| `sha256.js` | in-runtime `crypto.sha256` |
| `json-greeting.js` | `JSON.parse` with a `// shape:` record |
| `seed.js` | `__seed()` (64 hex chars, idempotent) |
| `credit-transfer.js` | validates a transfer instruction and emits a one-way `outbound.request` + output |

Use `echo.js` as the smallest starting point: run it with no input for an empty
output, or with `--input "hello zksandbox"`.

## Run an example

```bash
# compile a script to a reusable bundle
./backend/target/release/zks compile examples/echo.js -o /tmp/echo.zks

# quick local check (unproven, no receipt)
./backend/target/release/zks run /tmp/echo.zks --input "hello world" --no-prove

# full path: execute + prove + verify + receipt (script compiles on demand)
./backend/target/release/zks run examples/echo.js --input "hello world"
./backend/target/release/zks run examples/echo.js --input "hello world" --out /tmp/echo-receipt.json

# full path from a compiled bundle, with raw-byte input
./backend/target/release/zks run /tmp/echo.zks --input-file examples/credit-transfer-input.json
```

`zks compile` writes a deterministic `.zks` bundle containing `runtime.elf`,
`manifest.json`, `vk.bin`, and `artifact.bin`; default profile is `js-v1`
(A=24, RV64IM/c6). `zks run --no-prove` executes only and clearly marks the
result as local-only. Without `--no-prove`, `run` executes → proves → verifies
and prints/derives the receipt.

For `json-greeting.js`, feed input such as:

```json
{"name":"Allan","visits":3}
```

For `credit-transfer.js` (`credit-transfer-input.json`):

```json
{"from":"alice","to":"bob","amount":25}
```

It validates amount/from-to and appends a one-way `outbound.request` a host or
chain can apply; actual custody/balance state lives outside the guest (the
script could also recompute balances if the input carries them).

Once F-31 lands, the same flow will be:

```bash
zks run examples/echo.js --input "hello world"            # compile + prove + verify + receipt
zks run examples/echo.js --input "hello world" --no-prove # quick local check
```
