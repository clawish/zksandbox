# P-03 — out-of-core proving feasibility (probe in progress)

Report-only probe (`tasks/probe/P-03-tasks.md`). Status: **in progress** — phase
profile captured; spilling experiments pending.

## Phase profile (OM_TRACE=1) — A=20 image, T=2^20

Command: `OM_TRACE=1 om prove --vk <v01 vk> --elf <v01 runtime.elf> --input <v01 region> --out /tmp/p.bin --max-cycles 1048576`
(V-01 fixture; host VPS, slow but usable). Verifier: `om verify` path unchanged.

| Phase | elapsed (s) | RSS peak (MiB) | heap peak (MiB) |
|---|---|---|---|
| execute | 1.2 | 444 | 407 |
| witness | 140.3 | 701 | 663 |
| component witnesses | 140.8 | 777 | 739 |
| build G | 141.0 | 777 | 619 |
| commit | 145.3 | 1,172 | 1,211 |
| spartan + register/ram twist + routers + shout + mosaic | 180–187 | 1,172 | (≤ 861 each) |
| **pcs open** | 191.9 | **1,818** | 1,610 |
| final process peak | 192 | **1,818** (~1.78 GiB) | |

So the resident-memory profile is dominated by three things:
1. **pcs open** — adds ~+646 MiB over the plateau (1818 vs 1172);
2. **commit** — takes 777 → 1,172 MiB (+395 MiB);
3. **witness** — builds ~660 MiB live heap early (140 s in this slow run).
`execute` is comparatively small (444 MiB).

For the production A=24 / T=2^22 image (F-12c), total peak is 6,954 MiB — the same
phase shape scaled by T (4×) and dense A (16× vs A=20), consistent with dense
witness dominating the fixed part.

## What this means for out-of-core (prover scratch)

The candidates for disk-backed storage are already phase-local:
- `commit` output/table materialisation (~+395 MiB) — written once, read later;
- `pcs open` tables (~+646 MiB) — the largest single transient, derived from the
  committed data;
- `witness` rows (~663 MiB) — needed again by later phases (FS openings).

A viable P-03 design must stream at least pcs-open and commit through an explicit
file-backed store (`prover scratch`, `spec/TERMS.md`), with bounded working set;
witness rows need either scratch read-back or deterministic re-execution.

## Open items

- Spilling experiment: replace the `commit`/`pcs open` tables with file-backed
  storage (mmap or explicit write/read) and measure peak RSS + wall.
- Measure the A-dependent dense term vs T-term inside `witness` at A=24 (P-05).
- Verdict against the 5× RSS / 2× wall rule; decide whether chunked proving
  (F-06b) is needed.

## Feasibility assessment (from phase profile + code reading)

- **The profile is phase-shaped, not uniform.** `execute` holds the trace vector
  (see P-05: ≈420 B/cycle). `witness` adds dense/component witness tables.
  `commit` adds its tables (+395 MiB at A=20/T=2^20); `pcs open` adds the largest
  transient (+646 MiB). The peaks stack because each phase's data stays live in
  the process while later phases run.
- **What can move to prover scratch with no circuit change:** anything the
  prover computes as a table and consumes later (commit table, PCS-opening
  tables, and — with a write/read pass — the witness rows). Because the trace/
  RAM data are indexed arrays (address for dense witness; row index for trace),
  an explicit write-then-read-back (or mmap) replacement of those `Vec`s is
  implementable in the prover alone. The FS challenges arrive only after the
  commitment, so opening values must be read back from scratch (or recomputed) —
  read-back is the cheaper option.
- **Expected shape of the win (A=20/T=2^20 baseline: 1,818 MiB peak):** keeping
  only one phase's working set resident would remove the *stacking* (commit and
  pcs-open contributions over witness) and could pull the peak toward the
  witness-phase level (~700 MiB) plus block working set. At A=24/T=2^22 the
  baseline is 6,954 MiB; the dense witness (≈1.7 GiB) and trace (≈1.7 GiB) are
  the two big items — both chunk/stream-able in principle.
- **Cost:** disk I/O is small relative to compute: the spilled tables are
  O(1–4 GiB) over a 290 s proof; sequential NVMe write+read at a few GB/s is
  seconds, while keeping the bookkeeping cache-friendly matters more.
- **Verdict:** out-of-core is **feasible in principle and worth a real
  implementation spike**, but it is a prover-level change (not a flag), and the
  probe cannot settle the exact peak/wall numbers without it. Recommend a
  follow-up feature (stream/spill commit + pcs-open first, witness second) with
  the 8 GB box for measurement. Chunked proving (F-06b) is not required for the
  short term if spilling works.

## Status

Probe report: phase profile + feasibility assessment done; the actual spill
experiment (file-backed commit/pcs-open) is **not implemented** in this report-only
probe and remains the open item / follow-up task.
