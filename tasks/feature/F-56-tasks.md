# F-56 — prover speed follow-ups (CPU parallelism, field math, phase targets)

**Status:** OPEN backlog (owner 2026-12-26; next speed backlog after the 0.3.0
cut, followed by F-57 PCS and P-13/F-58 Spartan, unless owner reprioritizes).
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
tracks them. Keep F-56/F-57/F-58 OPEN; do not start before the 0.3.0 cut unless
the owner prioritizes it.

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
