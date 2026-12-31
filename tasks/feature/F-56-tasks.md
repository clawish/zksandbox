# F-56 — prover speed follow-ups (CPU parallelism, field math, phase targets)

**Status:** IN PROGRESS — **slice 1 DONE 2026-12-31** (branch
`work/f56-speed-slice1` off `origin/develop b880606`, 0.3.0 release):
thread-scaling harness `compiler/tools/f56-thread-scale.mjs`, ram-twist
attribution timers (`ZKS_TWIST_PROFILE=1` `[f56-m0]`/`[f56-twist]`), and the
first measured byte-identical win (CSR-order bulk `PagedWriteLog` fill,
hoisted cycle0/bind buffers+constants, sequential paged `eval_round` removing
BlockStore lock contention). Remaining candidate slices (parallel paged/dense
fallback scan with dense-forced measurement, 128-bit field math, phase targets
after ram twist, further virt/onehot/cycle work) stay OPEN.
**Type:** feature/optimization; no proof, receipt, T, image, wire or verifier
change. Working notes:
[`../../spec/notes/prover-speed-levers-2026-12-26.md`](../../spec/notes/prover-speed-levers-2026-12-26.md),
[`../../spec/notes/f56-speed-slice1-2026-12-31.md`](../../spec/notes/f56-speed-slice1-2026-12-31.md).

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

## Slice 1 — DONE 2026-12-31

Branch `work/f56-speed-slice1` off `origin/develop b880606` (0.3.0 release).
Detailed note: [`../../spec/notes/f56-speed-slice1-2026-12-31.md`](../../spec/notes/f56-speed-slice1-2026-12-31.md).

- **Harness:** `compiler/tools/f56-thread-scale.mjs` runs echo/CT/batch with
  `--threads 1,default` (extensible), records host facts, p50/p95 wall + peak
  RSS + proof hash/image id, verifies every proof, enforces pinned hashes and
  `ram + 32 MiB`, and confirms proofs byte-identical across thread counts.
- **Attribution timers:** `ZKS_TWIST_PROFILE=1` now also prints `[f56-m0]`
  (sparse `m0` map + storage) and `[f56-twist]` (WriteLog, cycle0,
  cycle0_bind, eval, pbind, logbind, finalize, rw total, Val, fin, virt,
  onehot, sparse setup breakdown). Informational only; no behavior switch.
- **Measured win (byte-identical):** CSR-order bulk `PagedWriteLog` fill
  (no per-write locked `set`/binary search); reused cycle0/bind buffers and
  hoisted constants (`c0+c1=1` identity); sequential paged
  `PagedCsrView::eval_round` (removed rayon chunks that contended on the
  shared `BlockStore` lock; default-thread batch eval 5.41→1.97 s `a=6`,
  2.77→1.13 s `a=24`). CT paged cycle rounds median: single 0.947→0.794 s
  (`a=6`) / 0.760→0.551 s (`a=24`); default 1.328→0.862 s / 1.042→0.594 s.
  Batch paged cycle rounds: single 3.806→3.163 / 3.076→2.473 s; default
  6.153→3.752 / 3.926→2.400 s. Whole-wall p50/p95: CT single
  60.38/61.60→58.76/59.38 s, default 41.07/41.75→37.52/38.44 s; batch single
  223.10/242.17→214.38/221.79 s, default 151.24/151.86 vs 154.17/157.63 s
  (after repeats 146.36/157.63/154.17; host variance, twist phase -3.9 s).
  Clean interleaved batch-default A/B (base→after→after→base)
  151.88/151.66→149.07/145.26 s, paged cycle rounds 6.41/3.98→3.22/2.51 s;
  CT trace pair 40.53/41.77→41.08/37.64 s (whole-wall CT/batch default is
  host-noise dominated; twist is ~10% of wall).
  Echo unchanged (~0.1 s twist; wall noise).
- **Top remaining ram-twist hotspots (single-thread):** CT virt 0.83 s +
  onehot 0.92 s (64% of 2.75 s ram twist), cycle rounds 0.67 s, Val/fin
  0.11 s, sparse setup/address 0.04 s; batch virt 3.52 s + onehot 3.76 s
  (70% of 10.4 s), cycle rounds 2.66 s, sparse setup/address 0.09 s.
  Register twist repeats the same tail and cycle work. Headroom is a few
  percent of total wall because Spartan/PCS/witness dominate.
- **Gates:** pinned echo/CT/batch proofs byte-identical at 1/default threads
  (`zks verify` OK, harness PASS), `zks run --ram 1g` OK with pinned receipt
  seals, vector 102/102, GC gate PASS, V-05 11/11 (P-02 pending not counted),
  `verifier.wasm` `3e1f19c3…` unchanged, image ids unchanged, cargo tests
  green, scratch clean, RSS ≤ `ram + 32 MiB`. 8 GB box harness run with the
  same bundles still pending (box not reachable from this session).
- **Still open (next slices):** parallel paged/dense fallback scan (needs
  dense-forced measurement), 128-bit field arithmetic/SIMD, further
  virt/onehot/cycle-round optimization, phase targets coordinated with
  F-57/F-58.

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
