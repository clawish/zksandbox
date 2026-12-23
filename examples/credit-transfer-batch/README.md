# credit-transfer-batch

A larger ledger example modelled on [`../credit-transfer`](../credit-transfer):
one batch applies a list of transfers to a list of accounts.

## Script

`script.js` parses the input shape

```
{ accounts: array-of<record{ id: string, balance: number }>,
  transfers: array-of<record{ from: string, to: string, amount: number }> }
```

and checks every account balance and transfer (`amount` positive integer,
sender ≠ receiver, both accounts exist, sufficient balance). It applies every
transfer in order, emits one `outbound.request` summary for the batch, and writes
the final accounts as compact JSON with `output.write`.

The shipped input has **8 accounts** and **8 transfers**:

- `input.json`: 576 B
- `output.json` (expected `output.write` bytes): 225 B
- outbound summary: `{"kind":"credit-transfer-batch","count":8,"total":78}` on the
  existing `outbound.request` slot
- padded trace length: **`T = 1,048,576`** (`2^20`), fixed seed
  `000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f`

## Reproduce

```bash
./engine/target/release/zks compile examples/credit-transfer-batch/script.js \
  -o /tmp/credit-transfer-batch.zks
./engine/target/release/zks prerun /tmp/credit-transfer-batch.zks \
  --input-file examples/credit-transfer-batch/input.json \
  --seed-hex 000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f
```

`prerun` prints `T: 1048576`, `status: OK`, `exit_code: 0`, and output bytes
matching `output.json`.

Regenerate only the committed verifying key (no long proof) with:

```bash
EXAMPLES_VK_ONLY=1 ./examples/generate.sh credit-transfer-batch
```

The proof/instance are not committed because the in-memory and manager-backed
measurements are large; their hashes and reproduction commands are recorded in
[`../../spec/notes/f44-large-example.md`](../../spec/notes/f44-large-example.md).

## Host-build caveat

The committed `.vk` and the benchmark proof (569,142 B, sha256 `8cc3689c…`) come
from the benchmark host. Until F-05b (reproducible image build) lands, `zks compile`
on another host may emit a different image/vk and therefore different proof bytes;
verify with the vk from your own bundle.
