# P-08 — W=8,192 two-row multiply probe (c5 vs c6) — report/gate

**Status:** DONE 2026-12-20 — **`TWO_ROW_BLOCKED`/`CURRENT_BETTER`**; no production change. Report: [`../../spec/notes/p08-w8192-two-row-probe.md`](../../spec/notes/p08-w8192-two-row-probe.md).
**Type:** probe (feasibility/measurement → report/gate; no production layout or
gadget change).
**Read first:** `spec/zksandbox.md` §3.6, §3.1, §4.3; `spec/notes/rv64im-c7.md`;
`spec/notes/p07-width-layout-probe.md` (including the c5 W=8192 addendum);
`tasks/probe/P-07-tasks.md`; `tasks/feature/F-26-tasks.md` F-26.4; `tasks/README.md`.

## Job

Decide, with a probe-level circuit/schedule prototype and measured layout
costs, whether a genuine **2-trace-row 64×64→128 multiply** is buildable at
W=8,192 and whether either **c5@8,192** (32 cycles/instance, NW=262,144,
pw≈6,256 bits/cycle) or **c6@8,192** (64 cycles/instance, NW=524,288,
pw≈6,264 bits/cycle) is worth adopting. Compare against the current
c7@2,048 baseline and P-07's c6@4,096 measurements. Report/gate only; do not
change production layout, fields, image pins, F-26 targets, or spec.

Known from P-07: W=4,096 has only ~4,336 pw bits over two rows and cannot hold
the ~8,128-bit byte-schoolbook network; W=8,192 has ~12,512–12,528 pw over two
rows, so raw pw capacity is sufficient. P-07's 31–83-row numbers belong to its
W=4,096 8-lane diagonal gadget, not to a W=8,192 redesigned gadget.

## Questions to answer

1. **Two-row construction:** design the strongest 2-trace-row multiply model
   at W=8,192. Resolve explicitly:
   - result write timing for low+high (one 64-bit rdv write per row);
   - the 2-register-read limit (A, B, and any cross-row carry/intermediate);
   - whether consecutive rows can share constraints/witness (cross-slot pw) or
     must carry state in a register; what happens when the pair crosses a
     SIMD-instance boundary (c5 has 32 slots; c6 has 64);
   - exact partial-product/carry/result constraint row count per cycle, with
     KAT and bit-corruption rejection evidence for any new probe constraint.
   If true 2 rows is not constructible under the actual interface, report the
   minimal row count and exact blocker (do not silently call 2 impossible from
   a capacity bound alone).
2. **Layout cost:** measure c6@8,192 (c5@8,192 already measured in P-07
   addendum) on the same production `provable-120` cases: T=256 ok fixture,
   T=65,536 text m1big, T=32,768 ALU m2big; record proof bytes, wall, RSS.
   Include c7@2,048 and c6@4,096 comparison numbers from P-07.
3. **Net effect:** if 2-row multiply is real, compute/measure the new T for
   multiply-heavy probes (`m3`, `m4`) and compare production proof bytes, wall,
   RSS, and host memory against narrow baselines. W=8,192 costs more than the
   measured W=4,096 (+17–24% bytes / +17–31% RSS at fixed T); a multiply-heavy
   win must clear roughly a 4× T drop to pay for 4× W, and text/ALU/softfloat
   workloads get no T gain.
4. **Verdict:** `TWO_ROW_FEASIBLE` vs `TWO_ROW_BLOCKED` (or
   `INCONCLUSIVE`), plus `c5_W8192_WINS`, `c6_W8192_WINS`, `CURRENT_BETTER`, or
   `MIXED`; recommendation for F-26.4 and F-26.5.

## Do (time-boxed probe)

- [ ] Build a probe-only model/schedule for the 2-row all-pair multiply at
  W=8,192; count every partial bit, carry witness, constraint row, register
  read/write and boundary handling. Verify KATs over edge/random values and
  corrupt-witness rejection for any new constraint. If feasible, integrate a
  probe-only gadget/test (not production defaults) and run proof smoke at a
  small T; otherwise record exact obstruction and lowest-row fallback.
- [ ] Measure c6@8,192 layout (one probe-only 4,096-bit `pw_wide` field is
  enough to hit NW=524,288; exact pw fill needs split power-of-two fields;
  report that approximation) on the three production cases above; include
  c5@8,192 from P-07 addendum and current/c6@4,096 baselines. Revert all
  production source/field changes before final commit.
- [ ] Write `spec/notes/p08-w8192-two-row-probe.md` with exact counts,
  interface findings, layout/workload results, net cost comparison, verdict
  and recommendation. Commit probe notes/code/JSON only.

## Deliverables

- `spec/notes/p08-w8192-two-row-probe.md`, probe code/tests/JSON if useful,
  and a final one-paragraph verdict. Update P-08 task/checklist status only.

## Constraints

- No production layout/field/precompile/image-pin/spec change; no c8; no
  metering changes; no legacy `mul64` path. F-26.4 remains stopped until its
  own owner ruling; this probe only supplies evidence.
- Time-boxed; prefer exact feasibility/counts and measured small proofs over
  exhausting every Karatsuba variant. Stay under the host memory budget and
  report any host-limited cells.
