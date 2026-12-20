# P-07 — c/W layout width probe (W=2,048 vs 4,096; proof cost + wide multiply)

**Status:** DONE 2026-12-20 — **`WIDTH_LOSES`**; no production layout change. Report: [`../../spec/notes/p07-width-layout-probe.md`](../../spec/notes/p07-width-layout-probe.md).
**Type:** probe (measurement/feasibility → report, not production feature work).
**Read first:** `spec/zksandbox.md` §3.6, §3.1, §4.3; `spec/notes/rv64im-c7.md`
("Terminology" and layout arithmetic); `tasks/feature/F-26-tasks.md` F-26.4;
`tasks/probe/P-06-tasks.md`; `spec/notes/p06-c6-mul-fit.md`; `tasks/README.md`.

## Job

Decide, with measurements, whether doubling committed per-cycle width from
**W=2,048 to W=4,096** pays off now that guest metering is removed and cost is
the proof-public padded `T` (F-27 / 2026-12-20(e)). Compare layouts across
`c` and `W` on real workloads, and test whether a self-contained wide multiply
gadget using the extra witness capacity lowers multiply trace cycles enough to
beat the 2× witness-per-cycle cost. This is a time-boxed probe/report; it does
not change the committed layout, F-26 target, or spec.

## Fixed terms

- A **cycle** (slot) is one VM execution step; its per-cycle record is a
  **trace row**, and macro cost is counted in trace cycles (one trace row per
  cycle).
- A **SIMD instance** is `2^c` consecutive cycles packed into one `NW`-bit
  witness vector (one row of `W`). It is not one cycle.
- `c = log2(cycles per SIMD instance)`: c5=32, c6=64, c7=128 cycles/instance.
- `W = NW / 2^c` = committed bits per cycle; `NW` = committed bits per
  instance; `T` = public padded total trace cycles for the run.
- Witness cost proxy is `T × W`; proof padding moves `T` in powers of two.

## Layout cases to compare

| case | c | cycles/instance | W | NW |
|---|---:|---:|---:|---:|
| A narrow c6 | 6 | 64 | 2,048 | 131,072 |
| B wide c6 | 6 | 64 | 4,096 | 262,144 |
| C current c7 | 7 | 128 | 2,048 | 262,144 |
| D wide c7 | 7 | 128 | 4,096 | 524,288 |
| E same-box wide c5 (control) | 5 | 32 | 4,096 | 131,072 |

For B/D/E, model `W=4,096` as committed width with the existing **1,920
ordinary bits/cycle** and 512-bit instance state; report the exact per-cycle
`pw` capacity that leaves (the arithmetic maximum is about 2,168 bits/cycle at
B and 2,172 at D before spare decisions), and the exact field split used for
the wide gadget. A/C keep the current 120-bit/cycle `pw` reserve. All arithmetic
must include state amortisation and spare columns; do not call the maximum
usable width a field definition without stating the split.

## Questions to answer

1. **Layout cost:** for A–E, at a matched tiny T and at a representative larger
   T, measure padded `T`, committed instance count, proof bytes, verifier time,
   prover wall and peak RSS. Separate the effects: A vs B isolates width at c6;
   C vs D isolates width at c7; B vs C holds `NW=262,144` fixed while changing
   `c`/`W`; E vs A holds `NW=131,072` fixed.
2. **Wide multiply:** with the extra B/D `pw` capacity, can a self-contained
   multiply macro/gadget reduce today's `mul` 93, `mulw` 29 and high ops
   `mulhu` 174 / `mulhsu` 177 / `mulh` 180? Find the lowest achievable trace
   cycles and exact pw/ordinary witness per cycle, including whether a fused
   accumulator/tile now fits. Explicitly test whether the high path can reach
   ≤2 cycles or, failing that, how many cycles it actually takes.
3. **Net cost:** for each workload case, compare `T × W` and measured proof
   bytes/RSS/wall at narrow vs wide with the best wide multiply. Width 4,096
   needs `T` to fall more than 2× on a workload to lower the `T × W` proxy
   (at minimum one power-of-two padding boundary). Report where it wins, loses,
   or is neutral.

## Workloads (at least these four; report exact program/vector/hash)

- tiny / hello or minimal fixture (padding/minimum-`T` dominated);
- text/JSON/string-heavy (minimal multiply);
- float-math (softfloat / Annex A.3 profile);
- multiply/divide-heavy or `numberToString`-like (M-op dominated).

Use comparable inputs across A–E and record padded `T` (not raw judge steps).
If a full proof is too large for this host, measure what is safe and report the
unmeasured cells as host-limited, with exact reason.

## Do (time-boxed; one focused probe)

- [ ] Parameterise/scratch the layouts **in probe-only code**; do not change
  committed `Params::default`/`LOG_CYCLES`, generated vectors, production
  images, or spec values as the final state. Probe-only field/gadget code may
  be committed under a probe path; production defaults must remain unchanged.
- [ ] Build/count a wide multiply prototype (including low+high and W forms);
  count every trace cycle and pw bit, keep KAT/all-13 edge checks and
  corrupted-witness rejection for any new constraint, and record the exact
  interface assumptions (reads/writes/fields).
- [ ] Run layout/proof smoke measurements with and without the wide multiply.
  Record commands, hashes, `T`, proof bytes, RSS, wall, instance count and host
  memory posture (`free -h` before heavy gates; stay under the local ~2.2 GiB
  exec budget and avoid OOM). Use the `test` profile where needed; label any
  numbers that are estimate-only as such.
- [ ] Write `spec/notes/p07-width-layout-probe.md`: layout arithmetic and
  fields, row/witness schedules for the wide multiply, workload results table,
  per-case `T × W` comparison, host-limited gaps, verdict
  (`WIDTH_WINS`, `WIDTH_LOSES`, `MIXED`, or `INCONCLUSIVE`) and a one-paragraph
  recommendation (keep c7@2,048, adopt wide at a named c, or needs another
  probe). Link the report from the final reply.

## Deliverables

- `spec/notes/p07-width-layout-probe.md` (report/gate), probe-only code/tests
  if needed, and a one-paragraph verdict + recommendation in the final reply.
- Commit only probe notes/code; do not land a width/layout/field/spec or image
  change.

## Constraints

- No production layout/field/precompile/image-pin change, no spec change, no
  c8, no per-cycle widening committed outside probe code, no reintroduction of
  guest metering, and no legacy `mul64`/`divrem64` compatibility path.
- Do not change F-26.4's ≤128 target or F-26.5–F-26.7 acceptance; P-07 is
  evidence for the owner's ruling.
- Time-boxed: prefer exact bounded counts/measurements and a clear verdict
  over exhaustive tuning; no A=26/A=28 proofs.
