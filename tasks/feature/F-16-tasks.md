# F-16 — deterministic GC (0.2.x backlog)

**Status:** parked 0.2.x. **Type:** feature.

## Job

Replace the no-GC 0.1.x memory model with a pinned deterministic collector for
`0.2.x`, preserving determinism, memory-ceiling behavior, and the rule that
allocator internals are not observable in receipts.

## Read first

- `spec/zksandbox.md` §4.1 (memory model), §4.2 (state discipline), §3.3 (`memory_used` rule)
- `spec/language/js.md` §2.4/§4; `compiler/crates/zkvm-runtime` allocator code
- `spec/notes/runtime-costs.md`

## Deliverables

- [ ] Spec amendment defining the collector's observable semantics,
      collection triggers, `MEMORY_LIMIT` behavior, and determinism guarantees.
- [ ] Pinned deterministic GC implementation with bounded memory and predictable
      cost accounting; no timing/identity observability.
- [ ] Stress vectors for allocation pressure, reachability/cycles, limits, and
      cross-run byte identity; all existing gates green.
- [ ] Evidence/TASKS/PLAN updates.

## Do

- [ ] Write the spec amendment and decide collection policy/limit contract
      before implementation; report if it conflicts with waiver rules.
- [ ] Implement deterministic root discovery/collection and memory accounting.
- [ ] Add stress/edge vectors and verify no receipt/claim changes from collector
      internals.
- [ ] Measure RSS/wall and update runtime-cost evidence.

## Constraints

- Never re-add `memory_used` to the receipt; allocator strategy must stay
  unobservable.
- No nondeterministic finalizers, wall-clock triggers, or host GC dependency.
- Keep no-GC 0.1.x behavior untouched under 0.1.x profile.

## Acceptance

Spec amendment + deterministic collector pass stress/limit vectors and strict
existing gates byte-identically across repeated runs.
