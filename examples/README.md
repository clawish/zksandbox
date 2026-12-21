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
| `credit-transfer.js` | full in-proof ledger transfer over `array-of<record{...}>` accounts: validates, applies balances, emits updated JSON + one-way `outbound.request` |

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

# compile and run the full credit-transfer demo bundle
./backend/target/release/zks compile examples/credit-transfer.js -o /tmp/credit-transfer.zks
./backend/target/release/zks run /tmp/credit-transfer.zks \
  --input-file examples/credit-transfer-input.json --no-prove
./backend/target/release/zks run /tmp/credit-transfer.zks \
  --input-file examples/credit-transfer-input.json --out /tmp/credit-transfer-receipt.json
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

For `credit-transfer.js`, `credit-transfer-input.json` carries the accounts and
transfer instruction:

```json
{"accounts":[{"id":"alice","balance":100},{"id":"bob","balance":40},{"id":"carol","balance":7}],"from":"alice","to":"bob","amount":25}
```

The script parses the `array-of<record{ id: string, balance: number }>` ledger
with `JSON.parse`, validates that the amount is a positive integer minor-unit
count, sender and receiver differ and both exist, every balance is an integer,
and the sender has sufficient balance; it then applies the transfer in-guest,
writes the updated accounts JSON
(`[{"id":"alice","balance":75},{"id":"bob","balance":65},{"id":"carol","balance":7}]`),
and emits one one-way `outbound.request` declaration (the canonical
`{"kind":"credit-transfer","from":...,"to":...,"amount":...}` JSON is committed
in the receipt's `outbound_requests` digest). Invalid transfers throw a script
error (`status: UNCAUGHT` with the canonical outcome document on non-OK runs).
