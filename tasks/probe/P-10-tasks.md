# P-10 — W=4,096 direct 2–4-slot RV64IM M-multiply circuit probe

**Status:** DONE 2026-12-20 — actual direct probe circuit built/proven.
Report: [`../../spec/notes/p10-w4096-multislot-report.md`](../../spec/notes/p10-w4096-multislot-report.md).
**Verdicts:** `mul` 4 slots, `mulw` 1 slot -> **`TWO_TO_FOUR_SLOTS`**;
`mulhu` 14, `mulhsu` 17, `mulh` 20 slots -> **`MIN_ROWS_ONLY`** (>4;
fixed 1,855-bit gadget + two-read interface blocker; still ~4–7× fewer slots
than P-09 DIAG8 77/80/83). 2,510 s1 rows/cycle, rho 18; all 5 measured proof
cells (`om verify` OK) recorded. Production default c7 unchanged; probe code
feature-gated.
**Type:** probe (real constraint-circuit feasibility/measurement → report/gate;
probe-only code, no production layout/spec change).
**Read first:** `spec/notes/p10-w4096-multislot-design.md` (non-normative probe
design proposal — interface, capacity floor, register-relay vs cross-slot
options, fixed-cost warning); `spec/notes/p09-wide-row-m-circuit.md`;
`spec/notes/rv64im-c7.md`; `tasks/probe/P-09-tasks.md`; `tasks/feature/F-26-tasks.md`;
`backend/crates/om-circuit/src/circuit.rs` (P-09 `p09_kara`, `p09_diag`,
`p09_low`, fields/flags, witness); `backend/crates/om-isa/src/bytecode.rs`
(P-09 expansion/rows); `tasks/README.md`.

## Job

Build and actually validate a **direct multi-slot (target 2–4 slots) RV64IM
multiply circuit at c6@4,096** (64 slots/instance, NW=262,144, 2,168 pw
bits/slot). P-09 built W=4,096 **DIAG8** as a fallback at 31/16/77–83 slots;
this task asks whether a genuine direct multiply can use the W=4,096 row
capacity in 2–4 slots instead.

Use `spec/notes/p10-w4096-multislot-design.md` as the design starting point.
The primary effort is a **real probe-only `om-circuit` circuit** (constraints
+ witness + flags + proof), not another count-only model. Reuse P-09's
Karatsuba/byte networks if useful, but the final result must be an actually
built/proven W=4,096 direct multi-slot circuit.

## Capacity facts (starting point, not proof)

At c6@4,096 per slot: ordinary 1,920 + state 8 = 1,928; **pw capacity 2,168**;
probe fields add `pw_x2048` (plus existing pw120) → FIELDS=42, NW=262,144.
Raw witness-capacity lower bounds for the existing networks:

- low64 network **4,033 pw** → **2 slots** minimum (2×2,168 = 4,336)
- full Karatsuba **6,098 pw** → **3 slots** minimum (3×2,168 = 6,504)
- full schoolbook **8,128 pw** → **4 slots** minimum (4×2,168 = 8,672)

These ignore the read/write interface, cross-slot sharing and fixed constraint
cost. Measure the real minimum; do not turn these bounds into a claim.

## What to build and answer

1. **Direct 2–4-slot multiply circuit** at c6@4,096:
   - first try **register-relay multi-phase** decomposition (each slot reads
     ≤2 registers and writes 1; partials pass through virtual registers;
     boundary-safe). If that cannot fit in 2–4 slots, try **cross-slot pw
     sharing** and explicitly test SIMD-instance boundary behavior (c6=64 slots;
     no alignment rule).
   - implement the actual constraints/witness for all five multiply ops:
     `mul`, `mulw`, `mulhu`, `mulhsu`, `mulh`.
   - measure actual trace-slot count per op from VM/trace. Target:
     `mul`/`mulw` ≤2–4 slots; `mulhu`/`mulhsu`/`mulh` ≤4 slots if possible.
     If the minimum is >4, report exact minimum and exact blocker.
2. **Correctness evidence:** all P-09 edge values + random values, signed/W
   edges, `rd=0`, `rd==rs1`, `rd==rs2`, preservation of non-destination
   registers; corrupted-witness rejection for every partial/carry/result class
   and for each multi-phase intermediate; all 13 RV64M semantics preserved
   (divide/divide-word/remainder remain on existing macros unchanged).
3. **Actual proof measurements:** production `provable-120`/sha384 `om prove`
   + `om verify` OK; record padded T, proof bytes, wall, peak RSS, actual
   `s1` rows/cycle, padded rho and nnz. Compare same-profile/same-T against:
   - P-09 c6@4,096 DIAG8 (31/16/77–83 slots; 1,144 fixed rows/cycle),
   - c6@2,048 baseline and current c7@2,048 production,
   - c5@8,192 full (P-09 one-slot Karatsuba).
   Include the multiply-heavy `mul+mulhu` workload and an ALU/text workload.
4. **Verdicts:** per layout/op:
   - `TWO_TO_FOUR_SLOTS` (with measured slot counts),
   - `MIN_ROWS_ONLY` (+ exact measured minimum >4 and blocker),
   - `BLOCKED` (+ exact interface/capacity/constraint reason).
   Report whether the built W=4,096 direct circuit beats P-09 DIAG8 and what
   its global width cost is; do not mix model counts with proof data.

## Do (time-boxed; prioritize actual circuit)

- [x] Turn `spec/notes/p10-w4096-multislot-design.md` into the concrete probe
  circuit plan: phase/flags, row modes, field/witness mapping, register relay
  or cross-slot sharing, constraints and result gating. Note departures.
- [x] Add probe-only feature (`p10_w4096_direct`) gated off by
  default; do not alter production defaults or existing P-09 features/tests.
- [x] Implement real constraints + witness for the direct multi-slot multiply
  and expand the five multiply opcodes to it in the probe feature. Add KATs
  and corrupted-witness tests.
- [x] Build/run actual proof smoke for each built op/guest under
  `provable-120`, verify proof, measure row/rho/T/bytes/wall/RSS. Revert all
  temporary layout/production changes before commit.
- [x] Write `spec/notes/p10-w4096-multislot-report.md` with circuits, exact
  rows/witness, KAT/corruption/proof evidence, comparison tables, verdict and
  recommendation; update P-10 task status and `tasks/probe/P-10-tasks.md`
  checklist. Commit probe notes/code/results only.

## Deliverables

- `spec/notes/p10-w4096-multislot-report.md`, probe-only code/tests/results
  JSON, and a final one-paragraph verdict. No production layout/spec/image
  pin change.

## Constraints

- Probe-only; revert temporary production fields/constants. No `c8`, no legacy
  `mul64`/`divrem64` path, no metering change; preserve existing P-09
  features/tests and production default `c7@2,048`.
- Actual `om-circuit` constraints + `om prove`/`om verify` are required for a
  circuit claim; Python/model counts alone are not acceptance.
- Time-box: try register-relay direct circuit first; if a specific phase
  cannot be made sound within 2–4 slots, report the exact failure and built
  evidence rather than hiding it behind DIAG8 or a model.
