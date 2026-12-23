# F-40 — prover tenant housekeeping (0.2 candidate)

**Status:** DONE 2026-12-23 — 0.2.0 (after F-25); evidence `spec/notes/f40-tenant-housekeeping.md`. **Type:** optimization. Owner direction
2026-12-23: tenant-side GC/lifetime/internal allocation discipline.

## Job

Prover-side lifetime and allocation discipline under the host memory manager:
release step-scoped tables at step boundaries, reuse arenas, reduce realloc churn /
copies, and keep large-table access order friendly. Distinct from the host manager
(F-25) and from guest-runtime GC (F-16, 0.3.x).

## Read first

- `spec/notes/f25-host-memory-manager.md` (production manager stats/env names)
- `spec/notes/p03-out-of-core.md` (phase profile, probe counters)
- `engine/crates/zks-prover/src/prove.rs` (phase order: witness → component
  witnesses → build G → commit → spartan → register twist → ram twist → routers →
  shout → mosaic batch → pcs open), `engine/crates/zks-prover/src/memtrace.rs`
  (phase marks / heap peak), `engine/crates/zks-hostmem` hooks in
  `engine/crates/zks-prover/src/hostmem.rs` (`ZKS_HOST_MEMORY_STATS=1` line),
  and the sub-crates used by those phases (`zks-spartan`, `zks-pcs`,
  `zks-mosaic`, `zks-sumcheck`, `zks-router`, `zks-circuit`, `zks-field`).

## Evidence (P-03 probe / F-25 production, credit-transfer A=24/T=262,144)

- Probe: 429 large allocations, 5.92 GiB cumulative, 2.17 GiB peak live; spill
  wall 1.56× the in-memory baseline at a 450 MiB cap (`spec/notes/p03-out-of-core.md`).
- F-25 production manager on the 8 GB box: `file_allocs=446`,
  `file_bytes=6,540,001,300`, `peak_live_bytes=2,331,450,104`; manager-on
  71.31 s vs single-thread off 41.17 s (1.73×) at a 450 MiB cap; echo
  81 allocs / 3.78 GB cumulative / 2.03 GB peak live, 30.41 s vs 14.53 s.

## Deliverables

- [x] **F-40a — audit.** Use `ZKS_HOST_MEMORY_STATS=1` + `ZKS_TRACE=1` and the
      phase marks to list the top large-allocation sites, their sizes, live span
      (step/phase), and realloc sources (grown `Vec`s, temporary tables held across
      steps). Record the list in the evidence note; propose which sites are safe to
      release/reuse without touching proof bytes or ordering. Stop and report if a
      site's lifetime depends on a circuit/prover interface change.
- [x] **F-40b — lifetime discipline.** Implement the safe wins from F-40a:
      drop step-scoped tables at the stage boundary, reuse buffers/arenas where the
      same size/type recurs, avoid needless Vec growth copies (e.g. reserve exact
      sizes; shrink/drop before later phases). No proof/receipt/circuit/layout
      change; proofs stay byte-identical for every touched workload.
- [x] **F-40c — measure + evidence.** On the 8 GB box with A=24 echo and
      credit-transfer, fixed seed, `RAYON_NUM_THREADS=1 MALLOC_ARENA_MAX=1`:
      baseline off vs manager on at the 475/450 MiB cgroup caps; record wall,
      `VmHWM`/cgroup peak, `file_allocs`, cumulative `file_bytes`, `peak_live_bytes`,
      scratch dir empty; show same proof sha256 as F-25 (`4fb1f9c9…`, `c5bcc3db…`).
      Write `spec/notes/f40-tenant-housekeeping.md`, update TASKS/PLAN/F-25 note.
      Target: same-or-better wall than F-25 (≤1.56× in-memory; aim ~1.2×) and lower
      cumulative spill bytes/alloc count. Report exact numbers even if missed.

## Constraints

- No wire/receipt/proof change; no circuit/layout change; no manifest/image change.
- Don't regress in-memory runs; A=28 not run on constrained hosts; box work only.
- Run tests after code changes: `cargo test --release --offline -p zks-prover`
  (hostmem + protocol), `-p zks-sdk --test sdk`, `-p zks --test cli`;
  `node compiler/tools/vector-runner.mjs` and the V-05 gate if any shared crate
  changed. Report commands/results.

## Acceptance

Proofs byte-identical to baseline for echo and credit-transfer; spilled
credit-transfer wall ≤ F-25's 1.73× (P-03 1.56×; target ~1.2×) at the 450 MiB cap
with lower cumulative spill bytes; note + TASKS/PLAN updated.
