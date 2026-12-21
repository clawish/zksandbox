# `zks` CLI — how to use it

> Current host CLI: `zks` (binary crate `backend/crates/zks`).  
> Normative contract: [`spec/zksandbox.md`](../spec/zksandbox.md) §4.3–§4.4.  
> The friendlier `zks compile` + full-flow `zks run` surface is specced in §4.4
> and pending F-31; this guide covers the commands available today (F-32,
> commit `6ce1d1c`).

## Build

```bash
cd backend
cargo build --release -p zks
./target/release/zks --help
```

The binary is `backend/target/release/zks`. It is a low-level host tool: it
works on guest ELF files, verifying keys, public instances and proofs. The
JavaScript script → guest ELF compilation step uses the image recipe below.

## Commands

```
zks keygen — generate a verifying key from a guest ELF
zks prove  — execute a guest ELF and prove the execution
zks verify — verify a proof
zks run    — execute a guest ELF without proving
```

### `zks keygen`

```bash
zks keygen --elf <path> --out <vk.bin> [options]
```

| option | meaning |
|---|---|
| `--elf <path>` | guest ELF64 image (required) |
| `--out <vk.bin>` | verifying-key output (required) |
| `--profile <name>` | PCS profile: `provable-120` (default) or `test` |
| `--pcs <name>` | PCS mode: `ligerito` (default) or `mock` |
| `--hash <name>` | hash profile: `sha256` (default), `sha3-256`, `sha384` |
| `--pcs-r <n>` | Ligerito log inverse rate (default 2) |
| `--pcs-t <n>` | queries per level, test profile (default 8) |
| `--ram-log-words <n>` | A — RAM has `2^A` words (default 20) |
| `--input-log-words <n>` | I — input region has `2^I` words (default 12) |
| `--output-log-words <n>` | O — output region has `2^O` words (default 8) |
| `--max-code-words <n>` | maximum instruction words (default 1048576) |

The output is a **`ZKSV` v1** verifying-key blob.

### `zks run`

```bash
zks run --elf <path> [--input <file.bin>] [options]
```

Executes the guest locally. **This does not prove anything and produces no
proof or receipt** — it is for development, debugging, and checking outputs.
It prints the exit code and the raw output hex.

| option | meaning |
|---|---|
| `--elf <path>` | guest ELF (required) |
| `--input <file.bin>` | public input bytes (default: empty) |
| `--hash <name>` | hash profile: `sha256` (default), `sha3-256`, `sha384` |
| `--ram-log-words <n>` | A (default 20) |
| `--input-log-words <n>` | I (default 12) |
| `--output-log-words <n>` | O (default 8) |
| `--max-code-words <n>` | maximum instruction words (default 1048576) |

The ABI options must match the layout the guest was built for (`images/js-v1`
is A=24, I=18, O=8; `images/js-v1-a20` is A=20, I=12, O=8).

### `zks prove`

```bash
zks prove --vk <vk> --elf <path> --out <proof.bin> [options]
```

| option | meaning |
|---|---|
| `--vk <vk.bin>` | verifying key from `zks keygen` (required) |
| `--elf <path>` | guest ELF the vk was made from (required) |
| `--out <proof.bin>` | proof output (required) |
| `--input <file.bin>` | public input bytes (default: empty) |
| `--instance <inst.bin>` | write the public instance file |
| `--max-memory-bytes <n>` | host prover memory budget (refuses pre-proof) |

The proof blob is a **`ZKSP` v1** encoding; the optional instance file is a
**`ZKSI` v1** encoding.

### `zks verify`

```bash
zks verify --vk <vk> --instance <inst.bin> --proof <proof.bin>
```

Prints `OK` and exits 0 on accept; exits nonzero on reject. It checks the
proof against the exact public instance `(T, input, output, exit_code)`.

## Compile a JavaScript script (today’s recipe)

There is no `zks compile` command yet. Compile with the production image
recipe:

```bash
printf '%s\n' '__call("output.write", ["hi " + readInput()]);' > /tmp/script.js
printf 'Allan' > /tmp/input.txt

ZKVM_SCRIPT=/tmp/script.js bash images/js-v1/build.sh /tmp/zksdemo/img
```

This produces in `/tmp/zksdemo/img/`:

- `runtime.elf` — guest ELF (compiled script + JS runtime + softfloat/shim)
- `manifest.json` — canonical image manifest (use its `verifying_key` / `image_id`)
- `vk.bin`, `vk.hex` — verifying key (the same key is in the manifest)
- `hello.wasm`, `hello.s` — intermediate lowering artifacts

For the low-A integration image, use `images/js-v1-a20/build.sh` instead (its
ABI is A=20, I=12, O=8).

### Package the bound input region

The guest expects a bound input region, not raw text:

```bash
python3 images/js-v1/package.py \
  /tmp/zksdemo/img/runtime.elf \
  /tmp/zksdemo/img/manifest.json \
  /tmp/zksdemo/pkg /tmp/input.txt \
  0000000000000000000000000000000000000000000000000000000000000000
```

This writes `artifact.bin`, `region.bin`, `hashes.json`, and `meta.json`.
`region.bin` = `u64be(len(artifact)) || artifact || u64be(len(input)) || input
|| seed32 || u64be(run_memory_limit)`. The seed is 32 bytes; use 64 hex chars.

## End-to-end example

```bash
# 1. run locally (unproven)
./backend/target/release/zks run \
  --elf /tmp/zksdemo/img/runtime.elf \
  --input /tmp/zksdemo/pkg/region.bin \
  --hash sha384 --ram-log-words 24 --input-log-words 18 --output-log-words 8

# 2. prove
./backend/target/release/zks prove \
  --vk /tmp/zksdemo/img/vk.bin \
  --elf /tmp/zksdemo/img/runtime.elf \
  --input /tmp/zksdemo/pkg/region.bin \
  --out /tmp/zksdemo/proof.bin \
  --instance /tmp/zksdemo/instance.bin

# 3. verify
./backend/target/release/zks verify \
  --vk /tmp/zksdemo/img/vk.bin \
  --instance /tmp/zksdemo/instance.bin \
  --proof /tmp/zksdemo/proof.bin
```

For the demo script/input above, `zks run` prints:

```
exit_code: 0
output_len: 18
output: 00000000000000025b5d686920416c6c616e
```

The output is the §3.3.1 minimal attested envelope:
`u64be(outbound_len) || outbound_bytes || result_bytes` — here
`outbound_len = 2`, outbound `[]`, result `hi Allan`.

## Files and magic tags

File suffixes are for humans; the contents are identified by magic and
rejected on mismatch.

| file | suffix | magic / format |
|---|---|---|
| guest executable | `.elf` | ELF64 RISC-V |
| verifying key | `.vk` | `ZKSV` + v1 |
| public instance | `.instance` | `ZKSI` + v1 |
| proof / seal | `.proof` | `ZKSP` + v1 |
| packaged artifact | `.artifact` | `ZKSBART` |
| bound input region | `.region` | length-prefixed region (no magic) |
| manifest | `.json` | canonical JSON |
| receipt | `.json` | canonical JSON (`v=2`) |
| raw user input | any | raw bytes (UTF-8 for `readInput()`) |

## What `run` vs `prove` gives you

- **`zks run`** — fast local execution only. Nothing cryptographic. Anyone
  asking “can I trust this result?” must not accept it on its own.
- **`zks prove` + `zks verify`** — a proof and public instance. The verifier
  accepts or rejects against the trusted verifying key/image.
- **Receipt** — the portable document described in
  [`receipts-and-verification.md`](./receipts-and-verification.md). It carries
  `image_id`, `input_hash`, `output_hash`, `status`, `outbound_requests`, and
  the hex-encoded seal; it does not carry the raw instance.

## Status codes

`exit_code` is `0` for `OK`, `1`–`4` and `6`–`9` map to the semantic failure
statuses (`ARRAY_BOUNDS`, `SHAPE_MISMATCH`, `STRING_BOUNDARY`, `UNCAUGHT`,
`MEMORY_LIMIT`, `CALL_DEPTH_LIMIT`, `OUTPUT_LIMIT`, `INTERNAL_FAULT`). There is
no cycle/step limit code; proof cost is the public padded `T`.

## Coming next (F-31)

Spec §4.4 (ruling 2026-12-21(j)) defines the next surface, not implemented yet:

```text
zks compile <script.js> -o <bundle.zks>
zks run <bundle.zks|script.js> --input "text"         # execute + prove + verify + receipt
zks run <bundle.zks|script.js> --no-prove             # local-only, marked unproven
```

Until F-31 lands, use the image recipe + the four low-level verbs above.
