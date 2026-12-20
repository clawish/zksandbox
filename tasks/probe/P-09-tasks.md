# P-09 — direct wide-row RV64IM M-instruction circuit probe (W=4096 / 8,192)

**Status:** OPEN 2026-12-20 — owner-requested actual-circuit validation follow-up to P-07/P-08.
**Type:** probe (actual constraint-circuit feasibility/measurement → report/gate;
probe-only code, no production layout/spec change).

**Read first:** `spec/zksandbox.md` §3.6, §3.1, §4.3;
`spec/notes/rv64im-c7.md`; `spec/notes/p07-width-layout-probe.md`;
`spec/notes/p08-w8192-two-row-probe.md`; `tasks/feature/F-26-tasks.md`
(F-26.3 baseline and F-26.4); `backend/crates/om-isa/src/bytecode.rs`
(`expand_muldiv_m`); `backend/crates/om-circuit/src/circuit.rs` (`pmul8`,
`FIELDS`); `tasks/README.md`.

## Job

Build and actually validate, in the circuit, whether a wider per-cycle witness
can hold an **RV64IM M instruction directly** (one row, or the actual minimal
row count) instead of the current 93–180-row / ~772-row macro expansion.

P-07/P-08 tested only layout-width proof costs using the existing F-26.3
macro expansion, plus Python capacity models. They did **not** add a new
`om-circuit` constraint gadget or prove any new wide-row M instruction. This
task is the missing actual-circuit test.

Terminology for this task: the F-26.3 implementation is an instruction
**macro expansion** (many trace rows from `expand_muldiv_m`), with per-row
constraints such as the existing 120-bit `pmul8` tile. A **direct wide-row
M instruction** means real per-row circuit constraints and witness that
compute the architectural result from the two source registers in one row (or
the measured minimum), not a count-only model.

## Questions to answer

1. **Direct single-row multiply at W=8,192** (c5/c6): can real circuit
   constraints compute `mul`, `mulw`, `mulhu`, `mulhsu`, `mulh` directly in
   one trace row?
   - `mul`/`mulw`: low-product network (~4,033 pw bits in the probe model)
     fits 6,256/6,264 pw; build it and validate.
   - High ops: test whether a direct single-row high (or full 128) network
     fits; try a reduced network/Karatsuba if byte-schoolbook (8,128 pw) does
     not. If only multi-row works, build the real minimal-row circuit and
     report the exact interface/read/write blocker — do not substitute a
     model count for a circuit test.
2. **Direct W=4,096** (c6/c7): build the real 8-lane diagonal or other
   minimal-row circuit in `om-circuit` (P-07 only modeled it), with actual
   constraints/witness, KATs and corrupted-witness rejection; measure its
   actual `s1` rows/rho/proof cost and actual trace rows. Report whether
   W=4,096 can hold any M multiply instruction in one row, or the exact
   minimum (P-07's model said `mul`31 / high77–83 with its gadget).
3. **All 13 RV64M ops:** at least validate `mul/mulw` and the three high
   multiplies with all edge semantics (`div/rem` family too if the direct
   wide-row design covers them; otherwise report the divider capacity/size
   blocker and leave the existing macro measured as baseline).
4. **Actual measured comparison:** with the new probe circuits, run
   production-profile (`provable-120`) proofs on the custom RV64IM probes and
   relevant actual workloads; record padded T, proof bytes, wall, RSS,
   verifier OK, and compare:
   - current c7@2,048 baseline (actual existing macro),
   - c6@2,048 (120 pw; cannot fit the wide gadget),
   - c6@4,096 actual circuit (if built),
   - c5@8,192 / c6@8,192 actual circuit.
   Do not compare model-only T estimates as if they were measured proofs.

## Do (time-boxed, prioritize actual multiply circuit)

- [ ] Add probe-only layout/field-capacity support (or revertible build
  variant) for W=8,192 and W=4,096; do not land production layout defaults.
- [ ] Implement actual probe-only `om-circuit` constraints + witness for the
  direct M multiply row(s), with a new probe flag/row type; keep KAT cases for
  all M edge values, rd=0/alias/preserve, and corrupted-witness rejection.
- [ ] Run actual `om prove`/`om verify` smoke and measure T/bytes/wall/RSS;
  record exact `s1` row counts/rho and the per-op trace rows for every M op
  tested. Report failures/unsupported ops precisely.
- [ ] Write `spec/notes/p09-wide-row-m-circuit.md`: implemented circuits,
  exact counts/rows, KAT/corruption/proof evidence, comparison against
  current macros, verdict (`DIRECT_ROW_FITS`, `MIN_ROWS_ONLY`, `BLOCKED` per
  op/layout) and recommendation. Keep model-only estimates clearly labelled.

## Deliverables

- `spec/notes/p09-wide-row-m-circuit.md`, probe-only circuit/test code (or a
  clearly revertible patch path), results JSON if useful, and a final
  one-paragraph verdict. No production layout/spec/image change.

## Constraints

- Probe-only: do not change production `Params::default`/`LOG_CYCLES`/fields/
  F-26 targets/spec or image pins as the final state; revert any temporary
  layout probes.
- No `c8`, no legacy `mul64`/`divrem64` compatibility path, no metering change.
- Time-boxed: actual multiply circuit first; divide only if it fits the same
  wide-row approach, otherwise report capacity/constraint blocker.
- Host memory budget applies; report host-limited proof campaigns explicitly.
