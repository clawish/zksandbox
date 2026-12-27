# P-13 — Spartan prover timing / relation-profile probe

**Status:** DONE 2026-12-28 — report `spec/notes/p13-spartan-probe.md`
(measured on the 8 GB box at `b21b851`; box-local custom image). Originally
OPEN 2026-12-26 (owner: "update the spec and docs first, then create
probe and feature tasks"). **Type:** probe/benchmark (temporary instrumentation
+ report; no production behaviour, proof, receipt, T, image or wire change).
Report: `spec/notes/p13-spartan-probe.md`. Feature task after GO:
`tasks/feature/F-58-tasks.md`.

## Why

After sparse RAM Twist (P-12/F-55) and PCS commit/open (F-57), Spartan is the
remaining dominant CPU phase (~16 s of CT 44 s baseline, ~31–37%). F-48e.4's
paged witness `w` (9cb7621) cut batch peak RSS (1,171.8 → ~933 MiB at 512 MiB)
but raised wall ~1.5–1.7× (CT 35→53 s, batch 85→161 s) due to repeated paged
row reads. We do not yet have a per-relation/phase breakdown of Spartan on the
current tree, so optimization choices would be blind.

## Questions the probe must answer (same box, honest host)

1. Current Spartan wall/time share on echo, CT T=262,144, batch T=2^20 after
   9cb7621: per phase (outer/inner/cross-step/rounds vs setup), per relation
   (all relations in the list — identify each by index/kind), and total
   `packed_words()` / `PagedTable` load calls and bytes.
2. How much of wall is paged-`w` reads vs field/sumcheck arithmetic vs
   allocation/transcript? How much does a last-row cache / row-slab / fused
   scan recover (prototype measurement only)?
3. Which relations dominate (generic sparse matrix path vs existing GF2/byte-LUT
   compiled paths)? What fraction of rows/entries are zero/no-op per relation
   (sparsity/duplication profile)?
4. Thread scaling: default rayon vs `RAYON_NUM_THREADS=1`/2/4 and chunk-size
   effect on wall/RSS, proof hashes unchanged across counts.
5. Peak RSS attribution in Spartan (w-row buffers, relation tables, LUTs,
   accumulators) and whether any temporary is avoidable.

## Method

- Temporary `ZKS_TRACE` spans/feature-gated counters or a probe script under
  `probes/p13-spartan/`; do not add default-path env switches; keep timers out
  of release defaults / don't commit instrumentation that changes production.
- Use existing echo/CT/batch proof inputs and `--ram`/`--scratch` values from
  `compiler/tools/f48e3-paging-gate.mjs` for comparability; report p50/p95
  where feasible; byte-identical proof hashes must be checked for every run.
- Profile per relation (time, calls, rows, nonzero entries, rounded bit width)
  and per round; state whether 9cb7621 paged path is active (A>=24) and the
  dense baseline for the same run if useful.
- No protocol changes; do not change any verifier-shared crate source line
  numbers (verifier.wasm pinned `3e1f19c3…`).

## Deliverable / decision

- `spec/notes/p13-spartan-probe.md`: measured tables (echo/CT/batch; per phase +
  per relation; wall/RSS; `packed_words` counts; thread scaling), what dominates
  and why, candidate save estimates.
- Owner GO/NO_GO for F-58 slices, ranked by payoff/risk. Probe report only;
  no production code change by P-13 itself.
