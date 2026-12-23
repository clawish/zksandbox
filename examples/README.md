# Examples

Runnable programs for the provable JavaScript subset, one folder per example.
Each folder holds the script, its input, the compiled verifying key, and the
generated proof / instance / receipt where the example is small enough to prove
on a 2 GiB host. All committed artifacts use the same fixed seed:

```
000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f
```

## Results (verified)

| example | input | result (output) | T | proof | files |
|---|---|---|---|---|---|
| [`echo`](./echo) | `hello world` | `hello world` | 8,192 | 246,686 B | `script.js`, `input.txt`, `.vk`, `.proof`, `.instance`, `.receipt.json` |
| [`sha256`](./sha256) | `hello world` | `b9cd27b9934d3e08a52e52d7da7dabfac484efe37a5380ee9088f7ace2efcde9  hello world` | 65,536 | 383,694 B | same |
| [`json-greeting`](./json-greeting) | `{"name":"John","visits":3}` | `hello John, visit #3` | 65,536 | 385,662 B | same |
| [`seed`](./seed) | — | `000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f` | 16,384 | 285,886 B | `script.js`, `.vk`, `.proof`, `.instance`, `.receipt.json` |
| [`credit-transfer`](./credit-transfer) | `alice=100, bob=40, carol=7`; transfer 25 alice→bob | `[{"id":"alice","balance":75},{"id":"bob","balance":65},{"id":"carol","balance":7}]` + one-way `outbound.request` | 262,144 | 470,422 B *(see note)* | `script.js`, `input.json`, `output.json`, `.vk` |
| [`credit-transfer-batch`](./credit-transfer-batch) | 8 accounts, 8 transfers (576 B input, total 78) | final accounts JSON + one batch `outbound.request` summary | 1,048,576 | 569,142 B *(see note)* | `script.js`, `input.json`, `output.json`, `.vk`, `README.md` |

All five small/reference examples **verify** with `zks verify` (status `OK`, exit
`0`, proof verified); the committed small receipts are canonical v2 receipts whose
`seal` equals the checked-in `.proof` file.

**credit-transfer note:** this script compiles and executes (`zks prerun`) with
the result above, but its padded trace is `T=262,144`; generating its proof on
this host exceeds the 2 GiB shared exec memory cap. Its recorded proof
(`470,422 B`, verify OK) is in `spec/notes/f33-credit-transfer-demo.md`; run
`examples/generate.sh credit-transfer` on a host with ≥4 GiB free memory to
write its `.proof` / `.instance` / `.receipt.json`.

**credit-transfer-batch note:** this is the F-44 large showcase (`T=2^20`). Its
committed folder carries the verifying key (`credit-transfer-batch.vk`), input,
expected output, script and README; the 569,142 B proof (sha256
`8cc3689cc1609f34dbbd47fa669a223be2473f1144dd624665f85c8e04ff64d9`) is
byte-identical with the manager off and on at a 512 MiB cgroup cap, verifies
`OK`, and is recorded with timing/RSS/spill evidence in
`spec/notes/f44-large-example.md`. Its proof/instance/receipt are not committed:
the canonical receipt JSON would be ~1,138.9 KB (2× proof seal bytes + metadata).
**Reproducible-build note (F-45):** all committed `.vk`, `image_id` and proof
hashes above are aligned on the declared host (12 GiB WSL2; pinned clang/lld
20.1.2 + rustc 1.100.1 in `compiler/toolchain-versions.json`). Image recipes
preflight the exact toolchain and pin canonical path/crate metadata, so two clean
checkout paths reproduce identical bundle/vk/proof bytes; F-05b CI remains gated
on backend hardening. The earlier 8 GB box clang-18-alias values are recorded in
`spec/notes/f45-build-determinism.md`.

## Contents per folder

| file | meaning |
|---|---|
| `script.js` | the example program |
| `input.txt` / `input.json` | input bytes for `readInput()` |
| `<name>.vk` | verifying key (`ZKSV` v1) matching the compiled image |
| `<name>.proof` | proof/seal (`ZKSP` v1) |
| `<name>.instance` | public instance (`ZKSI` v1): `(T, input, output, exit_code)` |
| `<name>.receipt.json` | canonical receipt v2 (seal + image/artifact/output/input commitments) |
| `output.json` (credit-transfer, credit-transfer-batch) | expected `output.write` bytes for comparison |

## Verify a committed example

```bash
# proof + public instance + verifying key (no re-execution)
./engine/target/release/zks verify \
  --vk examples/echo/echo.vk \
  --instance examples/echo/echo.instance \
  --proof examples/echo/echo.proof

# reproduce the exact receipt (same seed, same input)
./engine/target/release/zks run examples/echo/script.js \
  --input-file examples/echo/input.txt \
  --seed-hex 000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f \
  --out /tmp/echo-receipt.json
cmp /tmp/echo-receipt.json examples/echo/echo.receipt.json
```

The receipt `seal` is the hex encoding of the `.proof` file; `output_hash` is
SHA-384 over the output bytes shown above.

## Run without proving

```bash
./engine/target/release/zks prerun examples/echo/script.js \
  --input-file examples/echo/input.txt
```

If an example uses a runtime extension (`bigint`, `libm`, `map-set`,
`number-formats`), pass `--image js-v1-<extension>` when compiling.

## Regenerate all artifacts

`examples/generate.sh` rebuilds every folder's `.vk` / `.proof` / `.instance` /
`.receipt.json` with the pinned seed and image; run it with `RAYON_NUM_THREADS=1
MALLOC_ARENA_MAX=1` on a memory-constrained host. It prints each result summary.
For the large examples, `EXAMPLES_VK_ONLY=1 ./examples/generate.sh
credit-transfer-batch` regenerates only the committed verifying key without
running the long proof.
