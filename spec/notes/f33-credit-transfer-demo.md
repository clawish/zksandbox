# F-33 — full in-proof credit-transfer demo (array JSON shapes + large-script link range)

**Status:** DONE 2026-12-21 (slices F-33a/F-33b/F-33c). Implements the owner
request after the initial examples: array-of JSON shapes in the lowerer,
range-safe production `js-v1` trampolines/branches for large scripts, and a
full in-guest ledger transfer example. No receipt-v2 field, circuit/layout,
manifest-schema, wire-domain, or `backend.id` change.

## F-33a — lowerer `array-of` JSON shapes

- `compiler/tools/lower/lower.mjs` now implements `array-of<type>` /
  `array-of<record{...}>` / nested arrays in `compileJsonParse`,
  `compileJsonStringify`, record/array field access (`.length`, typed indexing),
  and record field serialization. Arrays use a dense dynamic
  `[i32 len][i32 cap][8-byte slots]` representation with growth during parse;
  element types number/string/boolean/null/record/array are materialized with
  the declared shape and wrong element/key/type conformance traps
  `SHAPE_MISMATCH` (R-01). Empty arrays/records and boolean parse branches were
  fixed while exercising this path.
- Tests/vectors: lowerer test `lowers_array_of_json_shapes_and_reports_shape_mismatch`
  (good parse+sum+indexing and wrong element type/key/field type), runtime
  `json_parse_array_of_record_shapes_and_mismatches`, conformance vectors
  `vectors/string/string-json-array-record` (parse/stringify 5-account array,
  exercising growth) and `vectors/limits/limits-array-shape-mismatch`
  (`SHAPE_MISMATCH` on wrong element field type). Vector corpus is now **102**
  (78 runtime, 24 explicit gaps); V-02 strict runner 102/102 and V-03 gate
  39/39 + 79/83 + 4 explicit skips; counts/tests/gate tokens updated.

## F-33b — range-safe large-script `js-v1` + runtime fault outcome bridge

- Large scripts overflowed RV64 `R_RISCV_JAL`/conditional ranges in two places:
  generated long control transfers in the bridge emitter and the production
  `images/js-v1/runtime-abi/softfloat_symbols.S` `j zkrt_*` trampolines.
- Fixes (opt-in to the production A=24 recipe, other image recipes byte-identical):
  - `images/js-v1/runtime-abi/softfloat_symbols.S` uses `tail zkrt_*`
    trampolines (same pattern as extension recipes).
  - `images/js-v1/build.sh` sets `ZKVM_BRIDGE_RANGE_SAFE=1` for the bridge
    assembly emitter; `generic.rs` then emits range-safe `tail` (and inverted
    short-branch + `tail`) transfers for named control-flow labels. This keeps
    the existing hello/other image codegen untouched.
  - `zkrt_fault` runtime-ABI bridge (`images/js-v1/runtime-abi/src/lib.rs` +
    `compiler/tools/lower/lower.mjs`) now routes uncaught script `throw` and
    fault outcomes (e.g. `SHAPE_MISMATCH`, `ARRAY_BOUNDS`, `STRING_BOUNDARY`,
    `UNCAUGHT`) to the real `zkvm-runtime` status/outcome document instead of
    the old adapter-only capture region; `--no-prove` and proof runs now report
    the pinned non-OK status/exit code and outcome document. `images/js-v1/test_runtime_integration.py`
    covers script `throw` -> `UNCAUGHT` and array shape mismatch -> `SHAPE_MISMATCH`.
- New production A=24 identity (manifest/ELF/vk changed by the extended runtime-ABI
  library; no layout/circuit change):
  - `image_id = 4004b3f91976d2473becfd12f524abe1610e878697751755c46af37572e0c361a5869491fe6693c90c6551a4d6b9e28a`
  - `artifact_hash = dcd0d6c322e3869be228214e6510ada0e0121964111e0ca252a8942bf81387166185ce1eb0ba9bf469e698850fe562fe`
  - `compiler_image = 573e6a9a455dd0d626fbf2be90e6a998e483d5b034a8611f46a71195aded92edf4893146c0faf647fd32113a023e40d1`
  - `payload_len = 13680`, `payload_sha384 = 522036cead5d84686b4ddad83544158473904835b69f11820070145c73bdc0b9cb9cc7402d3f28adcdedc0e832057317`,
    `vk.bin` sha384 `f524985bcd249ed5306b71b7924cbc91bcdbc2c1bade6b867ab5e890de2547756edacb76f7d0162d7131d686bcf66776`.
  - Pinned IDs updated in `images/js-v1/manifest.json`/README, registry and
    F-19 e2e tests, `docs/overview.md`, and V-01/V-05 evidence/fixtures.
- Refreshed A=20 V-01 evidence/fixtures due to `compiler_image` change (ELF/vk/
  image_id unchanged): manifest/image_id `54594194…`, artifact
  `7a63632289b6de7231c49bd3e6952911316fe42c74df679944cbbd5187323f88adc38d7df75cbc3681fd4a5af89b03ac`,
  receipt sha384 `caa211df33ac7117d062e168e63f06c789ea160733e6b46e70b32e50b72e381c0d9545c43f0ba175a52885fb65d8bdd5`,
  proof 192,902 B, T=2048; V-05b clean rebuild PASS line recorded in
  `spec/notes/v05-evidence.md`.

## F-33c — full ledger `credit-transfer` example

- `examples/credit-transfer.js` input shape:
  `{ accounts: array-of<record{ id: string, balance: number }>, from: string, to: string, amount: number }`.
  It validates positive-integer minor-unit amount, sender != receiver, integer
  balances, both accounts exist, and sufficient sender balance; applies the
  transfer in-guest; outputs updated accounts JSON; emits one-way
  `outbound.request` `{ kind: "credit-transfer", from, to, amount }`.
- `examples/credit-transfer-input.json`: alice=100, bob=40, carol=7, transfer
  25 alice→bob. Updated `examples/README.md` and `docs/cli.md`.
- Demo with final build:
  - `zks compile examples/credit-transfer.js -o /tmp/f33-credit-transfer.zks`:
    `image_id=b80a86d719d913899891819977d481f7e809ab6bc1d7b81c152755a63562bab74165aed5f6917728f749f0d0cbb723f5`,
    `artifact_hash=f6a61dea0d1ba1e94a3cd7cba962741a9cd0e83c0995899576500d85f5acb13ddeab8cd65fae49781a06d5a35fd83543`,
    bundle 16,096,507 B, sha256
    `28257980fe1f24aa9ca0eca26f0a100a5595460ddff7d9e4428e6d66f3c99f01`,
    sha384 `4ab6f5646f641dc91ba725c14b14b9a52af8aca98decd5ee6901e7f3130a86c050dc3b64a5ffdfa08bdc7020d394a26c`.
  - `zks run /tmp/f33-credit-transfer.zks --no-prove --input-file examples/credit-transfer-input.json`:
    `status OK`, `exit_code 0`, output_len 82, output hex
    `5b7b226964223a22616c696365222c2262616c616e6365223a37357d2c7b226964223a22626f62222c2262616c616e6365223a36357d2c7b226964223a226361726f6c222c2262616c616e6365223a377d5d`
    = `[{"id":"alice","balance":75},{"id":"bob","balance":65},{"id":"carol","balance":7}]`.
  - prove smoke `zks run ... --out /tmp/f33-credit-transfer-receipt.json`:
    `status OK`, `exit_code 0`, **T 262144**, **proof_bytes 470422**,
    `verify: OK`, output_hash
    `a8f79546f66fef076b6790b70da172e861a232301519cd59fa436329072f42205ab631c0866ae9e8be914f385e1f640a`;
    receipt 941,472 B sha256
    `f85a409ddb3f2911ba98838c7a616b3d9af5c2ed960d6a0857da98caf61f1a55`,
    sha384 `54d0b09220ddada9da691ae668425edc421f07e23646984cb4d5d320e372f5819ac74133475920c7d70aa97ef577cb58`;
    receipt `outbound_requests` digest `8f70922b3dbb758c0bf8468fa332e0dd71f7c3981f8455a87c373cc36a717429d31b528097b494f9c9a650f5c29f3ed2`
    equals SHA-384 of canonical
    `[{"kind":"credit-transfer","from":"alice","to":"bob","amount":25}]`.
  - Invalid inputs under `--no-prove`: same sender -> `UNCAUGHT` (exit 4),
    insufficient balance -> `UNCAUGHT` (exit 4), extra account key ->
    `SHAPE_MISMATCH` (exit 2), each with the canonical outcome document.

## Verification

- Backend `cargo test --workspace --release`: PASS (68 test groups, 0 failures;
  includes pinned A24/A20 registry/F-19 tests with new IDs).
- Compiler `cargo test --workspace`: PASS (all groups incl. new lowerer/runtime
  array-shape tests and zkvm-bridge tests).
- `node compiler/tools/vector-runner.mjs`: PASS **102/102** (78 runtime,
  24 explicit gaps).
- `python3 images/js-v1/test_runtime_integration.py` and
  `python3 images/js-v1-a20/test_claim_runtime.py`: PASS (includes new
  script throw/shape-mismatch outcome checks).
- V-05 release gate on committed tree: see final report / `spec/notes/v05-evidence.md`
  (V-01 live==evidence A=20 artifact `7a636322…`/receipt `caa211df…`, V-02
  102/102, V-03 39/39 + 79/83 + 4 skips, V-04a 2,416 / V-04b 14,968, V-05a PASS,
  V-05b clean rebuild PASS `image_id=54594194…`/artifact `7a636322…`, F-08
  Node/browser 20/20 and deterministic verifier wasm PASS).
- No receipt v2 fields, circuit/layout, wire domains or `backend.id` changed;
  no npm publish or release tag; F-29 not started.
