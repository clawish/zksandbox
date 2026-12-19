# F-25 — prover scratch: out-of-core commit / PCS-open / witness storage

**Status:** parked (system-level optimization; depends on P-03 findings). **Type:** feature.

## Job

Implement the out-of-core direction from P-03: move the prover's large
intermediate tables (commit, PCS opening, then witness) into an explicit
disk-backed **prover scratch** store (`spec/TERMS.md`), so peak host memory is
a bounded working set rather than trace+dense+commit+opening all stacked
(measured A=20/T=2^20: execute 444 → witness 701 → commit 1,172 → pcs open
1,818 MiB; production A=24 proves at 3.6–7 GiB). Do not change proof bytes or
the verifier.

## Read first

- `spec/notes/p03-out-of-core.md` (phase profile + feasibility assessment)
- `spec/notes/p05-dense-vs-trace.md` (what is in trace vs witness)
- `backend/crates/om-prover/src/prove.rs` (phases, witness/commit/PCS-open code),
  `spec/TERMS.md` (**prover scratch**; not OS swap)
- `spec/notes/f12-runtime-integration.md` (proof RSS baselines)

## Deliverables (slices F-25a/b/c, one commit each)

- [ ] **F-25a — prover scratch store.** File-backed store with deterministic
      layout/naming, explicit write/read (or mmap), bounded working set, peak
      scratch size reported; no OS swap dependence.
- [ ] **F-25b — spill commit + PCS-open tables.** Make the two largest
      transients read/write through scratch; re-run A=20/T=2^20 and A=24
      proofs: record peak RSS vs baseline and wall-clock delta. If proof bytes
      differ, stop and report (must be identical).
- [ ] **F-25c — witness spill + verdict.** Optionally spill witness rows too
      (FS opening read-back or recompute); final peak RSS/wall table, scratch
      size, and verdict against the 5× RSS / 2× wall rule; evidence
      `spec/notes/f25-prover-scratch.md`; TASKS/PLAN updates.

## Constraints

- Proof bytes/verification unchanged; no spec/wire changes; prover scratch is
  explicit storage, never relied-on OS paging.
- No A=26/A=28 proofs on the constrained host; use the 8 GB box for A=24.
- Report before/after numbers per phase (OM_TRACE).

## Acceptance

A=20 and A=24 proofs produce identical proofs with materially lower peak RSS
(target ≥3× on the prove path) and documented wall/scratch cost; all strict
gates green.
