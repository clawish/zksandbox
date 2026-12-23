# P-03 — Q10 out-of-core proving feasibility (report only)

**Status:** DONE 2026-12-23 (Arche) — **GO**: host memory manager meets the >=5× / <2× rule at A=24. Report-only. **Type:** probe.

## Job

Measure whether the prover's witness → build-G → commit → PCS-open phases can
run out-of-core on the current fork — the **prover scratch** (`spec/TERMS.md`)
being an explicit disk-backed store (mmap or explicit spill), not OS swap — and
report the tradeoff. This is a measurement/feasibility report, not a production
implementation.

## Read first

- `spec/zksandbox.md` §9 Q12 (Q10 out-of-core proving), §3.3, §4.3
- `spec/notes/runtime-costs.md` (in-memory baselines)
- `backend/crates/om-prover/src/prove.rs` and related PCS/commit code
- `TASKS.md` P-03, `tasks/PLAN.md` Later / parked

## Deliverables

- [x] Report in `spec/notes/p03-out-of-core.md` (formerly f10 name): which phase blocks disk-backed
      operation (if any); peak RSS vs T with spilling; wall clock vs in-memory
      baseline; peak prover-scratch size and ordinary-machine feasibility.
- [x] Verdict against the spec rule: ≥5× RAM reduction for <2× wall clock ⇒
      out-of-core beats F-06b for 0.1.x, with raw commands/measurements.
- [x] Update `TASKS.md`/PLAN only with the report and verdict; no feature code
      or production manifest changes unless separately requested.

## Constraints

- Report-only; throwaway experiment code is allowed but must not become the
  production path without a follow-up task.
- Bound memory/disk usage; if the host cannot run a point, record the exact
  limitation rather than faking numbers.
- No A=28 proving on a constrained host.

## Acceptance

Report answers all four Q10 measurements, states a clear verdict, and is
reproducible from the documented commands/environment.
