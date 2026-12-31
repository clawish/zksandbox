# F-56 — prover speed follow-ups (CPU parallelism, field math, phase targets)

**Status:** **NEXT — owner GO 2026-12-31** (0.3.x optimization series before
0.4.0/F-41; F-56 runs first as a measurement-first slice, followed by F-57 PCS
and P-13/F-58 Spartan). Originally queued 2026-12-26.
**Type:** feature/optimization; no proof, receipt, T, image, wire or verifier
change. Working note:
[`../../spec/notes/prover-speed-levers-2026-12-26.md`](../../spec/notes/prover-speed-levers-2026-12-26.md).

## Context

The ram-twist timing probe and P-12 sparse probe found the address-round
scan/eval dominated `ram twist` (round 0 ~5.2–5.4 s). **F-48e and F-55 are now
DONE/merged** (0.3.0 prep): the sparse Twist address-round evaluation is
production for `a >= 24`, with address rounds ~0.022 s CT / ~0.052 s batch on
the 8 GB box. The remaining `ram twist` is cycle rounds / WriteLog (~0.73 s CT
/ ~3.21 s batch). The remaining proof-speed discussion produced several
candidate levers that are not yet all captured in task instructions — this task
tracks them. F-56/F-57/F-58 stay OPEN; the owner prioritized F-56 after the
0.3.0 cut (2026-12-31) — do not start F-57/F-58 before the F-56 slice-1
measurement report.

## Slice 1 — handoff (owner GO 2026-12-31, measurement-first)

1. Baseline + thread-scaling harness on the 8 GB box: echo, CT T=262,144,
   batch T=2^20; wall p50/p95, peak RSS, proof hash; `RAYON_NUM_THREADS=1` vs
   default (byte-identical proofs across thread counts).
2. Attribute remaining non-address `ram twist` (WriteLog, cycle rounds,
   Val/fin/virt/onehot, sparse `m0` seeding) with timers; report top hotspots
   and expected headroom.
3. Land the first measured, byte-identical win (parallel paged/dense fallback
   scan and/or the cheapest non-address `ram twist` fix the profile reveals);
   feature-gate prototypes until measured.
4. Do not duplicate F-57 (PCS) or F-58/P-13 (Spartan); no memory-argument
   redesign (F-06b closed).

## Candidate work (slice/probe each before productionizing)

1. **Sparse fallback/paged scan parallelism** — chunk-load paged table ranges
   sequentially then evaluate pairs in parallel (rayon); verify proof hashes
   across `RAYON_NUM_THREADS=1` vs default. Dense path already parallel.
2. **128-bit field arithmetic** — benchmark Montgomery/Barrett `K(u128)`
   multiplication, `mulx`/ADX or portable limb path, AVX2/NEON lane evaluation,
   fused loads/eval; apply only after isolated + in-prover measurement.
   Keep field values/proof bytes unchanged.
3. **Phase targets after ram twist** — profile and optimize Shout `phi`
   streaming, Spartan sumcheck, witness/trace build, commit tree (PCS
   open/commit has its dedicated task **F-57**; do not duplicate PCS work
   here); reuse F-48e.4 paged/streaming tables where useful (do not duplicate
   caches). Spartan-specific profiling/implementation is split into probe
   **P-13** and feature **F-58**; F-56 keeps field math / thread-scaling /
   other phases and coordinates with F-58 (no duplicate work).
4. **Remaining `ram twist` after sparse** — attribute the non-address time
   (WriteLog, cycle rounds, Val/fin/virt/onehot) with the box timers; optimize
   cycle-round CSR merge/bind and any hot setup (`sparse m0` seeding) before
   assuming cycle rounds are the only remainder.
5. **Already done, do not re-task:** sparse `m0` fill in `make_m0_storage` /
   `build_sorted_m0` landed in 7295b30 (zero-init + sparse map entries).
6. **Thread-scaling benchmark harness** — reusable echo/CT/batch timing with
   wall p50/p95, peak RSS, proof hash across thread counts; hardware/host
   stated honestly. GPU (F-43) stays separate and optional.

## Out of scope

A larger memory-argument/table-layout redesign (different Twist/memory-checking
scheme or chunked/recursive proving like F-06b) is a research redesign, not
F-56; F-06b is closed and any revisit needs its own probe + owner GO.

## Acceptance

Each optimization/probe: measured before/after on the same box/host for echo,
CT T=262,144 and batch T=2^20 where feasible; p50/p95 wall + peak RSS;
byte-identical proofs (`0e70358d…fe9985` CT, `6dab3860…38ea` batch, echo
baseline) and `zks verify`/`run`; vector 102/102, GC gate, V-05 11/11,
verifier unchanged; no wire/image/receipt change. Feature-gate prototypes until
verified; keep fallbacks/density guards; no plain release env kill switch; no
speed claim without numbers. Update spec/changelog/docs/notes/TASKS/PLAN; sleep
box after runs; bound memory.
