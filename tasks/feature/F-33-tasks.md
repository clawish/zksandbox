# F-33 — full in-proof credit-transfer demo (array JSON shapes + large-script link range)

**Status:** DONE 2026-12-21 — evidence `spec/notes/f33-credit-transfer-demo.md`.
**Type:** compiler/example feature fixes; no receipt/circuit protocol change.
**Read first:** `spec/language/js.md` §2.4 shape grammar (lines ~275–310),
`spec/zksandbox.md` §4.4/§5; `compiler/tools/lower/lower.mjs`
(`compileJsonParse`), `images/js-v1/runtime-abi/softfloat_symbols.S`,
`images/js-v1/build.sh`, `examples/credit-transfer.js`, `examples/README.md`.

**Done summary:** F-33a implemented `array-of` JSON shapes in the lowerer (parse/stringify/field access, `SHAPE_MISMATCH` cases, vectors, tests; corpus 102/78 runtime); F-33b made production `js-v1` trampolines and generated branches range-safe (`tail`) plus `zkrt_fault` outcome bridge, rebuilt production A24 (`image_id=4004b3f9…`/artifact `dcd0d6c3…`/payload 13680) and refreshed A20 V-01/V-05 evidence/fixtures, README/registry pins and gate tokens; F-33c extended `examples/credit-transfer.js` to full ledger transfer (accounts array validation/update, updated JSON, outbound.request), input JSON and README/docs; demo `zks compile`, `--no-prove` and prove/verify smoke recorded in the note. No layout/circuit/wire/backend.id/receipt-v2 change.

## Context

The simple `credit-transfer.js` works (transfer instruction validation + one-way
`outbound.request`). A full in-proof ledger transfer demo (accounts array with
balances, check + apply transfer, emit updated balances) is blocked by two
concrete gaps found while trying it:

1. **`JSON.parse` does not accept array shapes in the lowerer.** The spec shape
   grammar allows `array-of<type>` / `array-of<record{...}>`, but
   `compileJsonParse` currently fails with `unsupported JSON shape kind array`
   (only record/string/number/boolean/null are handled).
2. **Larger scripts overflow the `js-v1` JAL trampoline range.** Growing the
   credit-transfer script pushed the ELF over the ±1 MiB `R_RISCV_JAL` range
   from `images/js-v1/runtime-abi/softfloat_symbols.S` (`j zkrt_*`) to the linked
   runtime-ABI staticlib; e.g. `R_RISCV_JAL out of range: 1381860 ...`. The
   extension recipes already use `tail` trampolines (`images/js-v1-*/softfloat_symbols.S`).

## Slices

- **F-33a — lowerer array shape support.** Implement `array-of<...>` (incl.
  `array-of<record{...}>`) in `JSON.parse` / shape validation / field access and
  `JSON.stringify` as needed by the spec, with compile/runtime tests (good parse,
  SHAPE_MISMATCH on wrong element/key/type). Add a conformance vector or compiler
  test; keep the closed-subset rules and error IDs.
- **F-33b — large-script link range for `js-v1`.** Make the production A=24
  image's softfloat/conversion trampolines range-safe (e.g. `tail`-style
  trampolines like the extension images) so moderately large real scripts link.
  Any change to the image ELF bytes is a new image identity: rebuild `images/js-v1`,
  refresh pinned ids/manifests/README/V-01/V-05 evidence and release gate, and
  record the new production pin + changelog. Do not silently change layout/circuit.
- **F-33c — full ledger `credit-transfer` example.** Extend
  `examples/credit-transfer.js` to parse the accounts array (with shape), validate
  positive integer minor-unit amount, distinct accounts, sufficient balance, apply
  the transfer, emit updated accounts + one-way `outbound.request` declaration;
  add the input JSON; update `examples/README.md` and docs. Verify via
  `zks compile` + `zks run --no-prove` (and prove/verify smoke).

## Constraints

- No change to receipt v2 fields, circuit/layout, `backend.id`, or wire domains.
- Keep `examples/echo.js` etc. working; update their README/demo commands as needed.
- New image pin must be reflected consistently in tests, docs, fixtures, and the
  V-05 release gate.
