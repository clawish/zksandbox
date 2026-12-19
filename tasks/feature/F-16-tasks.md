# F-16 — deterministic GC (0.2.x backlog)

**Status:** parked 0.2.x. **Type:** feature.

## Job

Replace the no-GC 0.1.x memory model with a pinned deterministic collector for
`0.2.x`, preserving determinism, memory-ceiling behavior, and the rule that
allocator internals are not observable in receipts.

## Read first

- `spec/zksandbox.md` §9.2.1–§9.2.2 (pre-written GC requirements), §4.1, §4.2, §3.3
  (`memory_used` rule); `spec/language/js.md` §11.5 (annex D `gc`)
- `spec/language/js.md` §2.4/§4; `compiler/crates/zkvm-runtime` allocator code
- `spec/notes/runtime-costs.md`

## Deliverables

- [ ] Implement the §9.2.2 contract: pinned `zkvm-runtime-ms-v1` mark-sweep,
      allocation-only triggers at `gc_threshold_bytes`, single collection site,
      fixed roots/traversal order, cyclic collectability, `MEMORY_LIMIT` behavior
      and metered collector work.
- [ ] Pinned deterministic GC implementation with bounded memory and predictable
      cost accounting; no timing/identity observability.
- [ ] Stress vectors for allocation pressure, reachability/cycles, limits, and
      cross-run byte identity; all existing gates green.
- [ ] Evidence/TASKS/PLAN updates.

## Do

- [ ] Take §9.2.2 / annex D.5 as the spec: activate through the 2.0.0 manifest
      `allocator.gc` + `gc_threshold_bytes` fields; report conflicts.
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
