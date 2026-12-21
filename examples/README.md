# Examples

Small runnable programs for the provable JavaScript subset. Each is a single
`.js` script using only the closed built-in surface
([`docs/javascript-subset.md`](../docs/javascript-subset.md)).

| script | shows |
|---|---|
| `hello.js` | fixed `output.write` |
| `echo.js` | `readInput()` round-trip |
| `sha256.js` | in-runtime `crypto.sha256` |
| `json-greeting.js` | `JSON.parse` with a `// shape:` record |
| `seed.js` | `__seed()` (64 hex chars, idempotent) |
| `credit-transfer.js` | validates a transfer instruction and emits a one-way `outbound.request` + output |

## Compile and run today

There is no `zks compile` yet; use the production image recipe and the low-level
`zks` commands (see [`docs/cli.md`](../docs/cli.md)):

```bash
# compile a script to a guest ELF + manifest (A=24 production image)
ZKVM_SCRIPT=$PWD/examples/echo.js bash images/js-v1/build.sh /tmp/ex-echo

# package input ("hello world") as the bound region
printf 'hello world' > /tmp/ex-echo/input.txt
python3 images/js-v1/package.py \
  /tmp/ex-echo/runtime.elf /tmp/ex-echo/manifest.json /tmp/ex-echo/pkg \
  /tmp/ex-echo/input.txt 0000000000000000000000000000000000000000000000000000000000000000

# local execution only (no proof, no receipt)
./backend/target/release/zks run \
  --elf /tmp/ex-echo/runtime.elf --input /tmp/ex-echo/pkg/region.bin \
  --hash sha384 --ram-log-words 24 --input-log-words 18 --output-log-words 8

# prove + verify
./backend/target/release/zks prove \
  --vk /tmp/ex-echo/vk.bin --elf /tmp/ex-echo/runtime.elf \
  --input /tmp/ex-echo/pkg/region.bin \
  --out /tmp/ex-echo/proof.bin --instance /tmp/ex-echo/instance.bin
./backend/target/release/zks verify \
  --vk /tmp/ex-echo/vk.bin --instance /tmp/ex-echo/instance.bin --proof /tmp/ex-echo/proof.bin
```

Use the matching ABI flags for other images: `images/js-v1` is A=24/I=18/O=8;
`images/js-v1-a20` is A=20/I=12/O=8.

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
