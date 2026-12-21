# F-20 — canonical JSON number fast path / outbound argument serialization

**Status:** DONE (F-20a `0981864`, F-20b `27b0b4b`, F-20c commit adding `spec/notes/f20-json-number-fastpath.md`). **Type:** feature.

## Job

The P-04 probe found the outbound-script cost driver: for an `outbound.request`
argument the lowering inlines `compileJsonStringify`, which calls the full exact
`compileNumberToString` (annex A.3 shortest-roundtrip) for **every numeric field**
— two small integers push a two-call script from hello's ~4.2M cycles to >10.5M
cycles and 6.49 GiB RSS. Add a fast path for JSON number serialization without
weakening the exact law, and avoid needless re-serialization in the outbound
lowering. Goal: outbound script cost ~ hello cost (~4.2M cycles, ~1.7 GiB).

## Read first

- `spec/notes/p04-hello-memory.md` (measurements), `spec/notes/f12-runtime-integration.md`
- `spec/language/js.md` annex A.3 (number-to-string law), §2.5 (`outbound.request`),
  `spec/zksandbox.md` §3.5, §4.3
- `compiler/tools/lower/lower.mjs` (`compileJsonStringify`, `emitNumberLike`),
  `compiler/crates/zkvm-runtime/src/lib.rs` (`json_write`, `number_to_string`),
  `images/js-v1/runtime-abi/src/lib.rs` (`parse_outbound_json`)

## Deliverables (slices F-20a/b/c, one commit each, pushed)

- [x] **F-20a — exact JSON number fast path.** In lowering and/or runtime JSON
      serialization: exact fast formatting for integer-valued binary64 in the
      safe range (e.g. `2` → `"2"`, no full shortest-roundtrip search), with the
      exact annex A.3 law for everything else. No approximation; byte-identical
      outputs. Vectors for integers, -0, large ints, fractions, exponent forms.
- [x] **F-20b — outbound lowering.** Avoid re-stringifying an argument the
      lowering already knows statically (emit the canonical JSON string directly
      for a constant record literal), or share one serialization pass; keep the
      runtime `parse_outbound_json` + canonical check and R-17 behavior.
- [x] **F-20c — measurement + evidence.** Re-run the two-call outbound script and
      the F-12b suite: record cycles (`max_cycles` threshold) and peak RSS before/
      after; expect ~4.2M / 1.67 GiB. Keep all strict gates (102/102, V-02..V-05,
      feature gates) green; evidence `spec/notes/f20-json-number-fastpath.md`.

## Constraints

- Exact annex A.3 output byte-for-byte; no float shortcuts that change a byte.
- No receipt/artifact/manifest wire changes; no A=26/28 proofs.
- A=24 production image measurements on the 8 GB box if local cap applies.

## Acceptance

Outbound script cycles/RSS drop to the hello baseline, all number/JSON vectors
pass byte-exact, and the F-12b suite passes within far less memory.

## Completion summary

- **F-20a (`0981864`):** exact safe-integer JSON number fast path, exact runtime A.3 fallback + conditional helper, JSON.stringify const-fold, runtime `json_number` exactness with `rt2` test, independent Python exact oracle + `vectors/extensions/f20-json-number`.
- **F-20b (`27b0b4b`):** constant record literal outbound lowering emits direct canonical JSON (475 B WASM); runtime `outbound_request_canonical` stores lowering canonical bytes after parse/shape/R-17 validation; lightweight checked output/sha helpers; gate `F20 JSON-NUMBER PASS`.
- **F-20c:** measurements — outbound `max_cycles` threshold 4,000,340 (vs >10.5M), passes 4,194,304; RSS ~1.59 GiB (vs 6.49 GiB); F-12b steps 104 (vs 535); suite peak ~3.12 GiB. Refreshed production image (`image_id=38b817de…ade`, ELF 28,640 B) manifest/README, V-01/V-05b evidence; v1 runner 102/102; V-05 10/10; no A=26/A=28 proofs.
