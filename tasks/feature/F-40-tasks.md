# F-40 — prover tenant housekeeping (0.2 candidate)

**Status:** open — 0.2.0 (after F-25). **Type:** optimization. Owner direction
2026-12-23: tenant-side GC/lifetime/internal allocation discipline.

## Job

Prover-side lifetime and allocation discipline under the host memory manager:
release step-scoped tables at step boundaries, reuse arenas, reduce realloc churn /
copies, and keep large-table access order friendly. Distinct from the host manager
(F-25) and from guest-runtime GC (F-16, 0.3.x).

## Evidence (P-03, credit-transfer A=24/T=262,144)

- 429 large allocations, 5.92 GiB cumulative, 2.17 GiB peak live; spill wall 1.56×
  the in-memory baseline at a 450 MiB cap (`spec/notes/p03-out-of-core.md`).

## Deliverables

- [ ] **F-40a — audit.** List prover large allocations, their lifetimes/phases and
      realloc sources (grown Vecs, temporary tables held across steps).
- [ ] **F-40b — lifetime discipline.** Step-scoped drop/arena reuse and fewer
      realloc copies; no proof/receipt/circuit change; proofs stay byte-identical.
- [ ] **F-40c — measure + evidence.** A=24 echo/credit-transfer in-memory and under
      the 450 MiB cap: cumulative spill bytes, wall, RSS, scratch; evidence note and
      TASKS/PLAN update.

## Constraints

- No wire/receipt/proof change; no circuit/layout change.
- Don't regress in-memory runs; A=28 not run on constrained hosts.

## Acceptance

Proofs byte-identical to baseline; spilled credit-transfer wall ≤ P-03's 1.56×
(target ~1.2×) at the same cap, with lower cumulative spill bytes; documented.
