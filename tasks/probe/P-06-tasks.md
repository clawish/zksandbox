# P-06 — c=6 64-cycle multiply-fit probe (feasibility report only)

**Status:** DONE 2026-12-20 — verdict `INCONCLUSIVE`; **owner ruling: c7 required, legacy c6 precompiles retired** (no ≤64 construction found; c6 not proven impossible). Report: [`../../spec/notes/p06-c6-mul-fit.md`](../../spec/notes/p06-c6-mul-fit.md).
**Type:** probe (feasibility/measurement → report/gate, no production feature).
**Read first:** `spec/zksandbox.md` §3.6, §3.1, §4.3 and 2026-12-20(c);
`spec/notes/mul64-design.md`; `tasks/feature/F-26-tasks.md`;
`tasks/feature/F-04p-tasks.md`; `tasks/README.md` (probe rules);
`spec/task.naming.md`.

## Job

Decide, with evidence, whether a conforming 64×64→128-bit integer multiply
macro can run in **one c=6 SIMD row's capacity: 64 trace cycles** under the
existing c=6 layout (64 cycles/instance, `NW=131,072`, 2,048 committed
bits/cycle, 120-bit/cycle `pw` reserve, no per-cycle widening), or whether
64 cycles is impossible and c=7 is required. This is a time-boxed
feasibility report, not production code. The current 230-row macro and the
80-row design estimate are not proofs either way: "c6 cannot hold it" is
**not established** until this probe reports.

## Questions to answer

1. Can a complete multiply (decode/dispatch, operand preparation, all partial
   products, accumulation, final 128-bit combine/write, including any rows
   needed for two-result lo/hi) fit in **≤64 consecutive trace rows** on c6,
   using only the existing 120-bit/cycle `pw` reserve (no added columns/no
   width expansion)? If yes, give the schedule and exact row count.
2. If no, establish the blocker as tightly as possible: a rigorous lower
   bound (tile/witness/row count, single-write-port constraints, carry/
   combine requirements) or a clearly labelled bounded search + measured best
   candidate. Distinguish "proved impossible" from "not found within the
   time-box".
3. Record the minimum candidate found and its assumptions (schoolbook fused
   MAC, Karatsuba, other decompositions, reuse/gating of existing ordinary
   fields, dispatch-row accounting). c=7's 128-cycle row capacity is the
   fallback, not assumed in advance.

## Do (time-boxed: one focused session)

- [ ] Define the accounting unit: count every row from the M instruction's
  macro entry through its final result writeback(s); state whether ECALL/M-op
  dispatch rows and any alignment/crossing effects are included. For c6 one
  row = 64 consecutive cycles; a ≤64-row macro would fit one instance if
  aligned (note alignment caveat; no padding permitted to hide rows).
- [ ] Enumerate candidate algorithms: schoolbook 8×8 tiles (64 partials),
  Karatsuba (27 8×8 tiles at 8-byte limbs), fused product+accumulate rows,
  packed-limb accumulation, and any alternative that respects c6's 120
  bits/cycle. Account for every tile product witness/carry bit, every
  accumulator add/update, extraction, and final combine. Remember each
  ordinary row writes one 64-bit `rd`, and the current `pmul8` tile alone
  consumes all 120 reserve bits.
- [ ] For the strongest candidate, implement only probe-level reference
  scheduling/row counting (a small example/test or Python/Rust check is
  enough; do not alter production ISA/circuit semantics). Measure the row
  count by VM/trace execution. If a new row constraint is proposed,
  witness-check it with `om-circuit::check` (KAT values + corrupted witness
  rejection); no full PCS proof is required to count cycles.
- [ ] If claiming impossibility, write the lower-bound derivation with exact
  quantities and assumptions; if only a bounded search, say so explicitly.
  Do not turn "schoolbook needs 64 tiles + adds" into a proof that Karatsuba
  or a fused design cannot fit.
- [ ] Write `spec/notes/p06-c6-mul-fit.md` with: c6 envelope, candidates and
  row/witness tables, best candidate/verdict (`C6_FITS`, `C6_DOES_NOT_FIT`, or
  `INCONCLUSIVE`), KAT/check evidence or mathematical bound, and a
  recommendation to keep c7 or revisit c6. Do not change `spec/zksandbox.md`
  or F-26 acceptance in this probe; report to the owner for the ruling call.

## Deliverables

- `spec/notes/p06-c6-mul-fit.md` (report/gate), probe code/tests if any, and
  a one-paragraph verdict + recommendation in the final reply. Commit only
  probe notes/code; no production image, key, or wire change.

## Constraints

- Time-boxed feasibility; no c7 implementation, no M opcode production work,
  no `mul64` retirement, no width expansion. Existing c6/c7 behavior untouched.
- No proving run is needed for cycle counting; use VM rows + constraint check.
  If any proof smoke is attempted, use tiny test profile and stay under the
  local ~2.2 GiB exec cap.
- If a candidate needs >120 bits/cycle of new witness, it fails the c6
  envelope; say so rather than assuming new columns.
