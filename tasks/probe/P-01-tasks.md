# P-01 — numeric-law feasibility probe (formerly F-00)

**Status:** DONE. **Type:** probe.

## Job

Time-boxed feasibility probe of the 0.1.x numeric law: implement and measure
`numberToString(x, 10)` and correctly-rounded softfloat under RV64I (no M),
then report a go/no-go recommendation for `floats: true` versus a restricted
profile. Output is evidence/decision + promoted vectors, not a new product
feature.

## Read first

- `spec/language/js.md` §2.1, annex A.3 (numeric law), §5 (`float-edge` vectors)
- `spec/zksandbox.md` §3.6 (softfloat/in-runtime floats)
- `spec/notes/spike-numeric.md` (historical report), `probes/f00-numeric/README.md`

## Deliverables

- [x] Working `fmt_f64` / `numberToString` implementation and 20-case float-edge
      cycle-cost table.
- [x] Written go/no-go recommendation in `spec/notes/spike-numeric.md` (§7).
- [x] NAMED float-edge cases promoted to `vectors/float/` (37 vectors).
- [x] Softfloat arithmetic measurements and oracle checks recorded.
- [x] Implementation fixes recorded (√0 handling, trim/canonical cases, etc.).

## Do

- [x] Build/measure the anchored number-to-string and softfloat paths under
      RV64I soft-float.
- [x] Verify 31/31 NAMED + 64/64 sweep + round-trip cases against the
      independent oracle.
- [x] Record the multiply-cycle share and cost table; write the go/no-go note.
- [x] Promote accepted cases to vectors and update `TASKS.md`/PLAN.

## Constraints

- Probe only: no production feature commitments beyond the measured decision.
- Report limitations honestly (host memory, softfloat gaps, deferred edges).
- No A=28 proving; use the pinned low-A/tooling posture.

## Acceptance

Measurements are reproducible from the recorded commands, the report states a
clear recommended outcome, and promoted vectors match the recorded oracle.
