# F-16 — deterministic GC (0.3.0)

**Status:** **OPEN 0.3.0 — PARTIAL** (F-16a/b/c landed 2026-12-24; **F-16d residual next**).
**Type:** feature.

## Job

Replace the no-GC 0.1.x memory model with a pinned deterministic collector for
`0.2.x`, preserving determinism, memory-ceiling behavior, and the rule that
allocator internals are not observable in receipts.

## Read first

- `spec/zksandbox.md` §9.2.1–§9.2.2 (pre-written GC requirements), §4.1, §4.2, §3.3
  (`memory_used` rule); `spec/language/js.md` §11.5 (annex D `gc`)
- `spec/language/js.md` §2.4/§4; `compiler/crates/zkvm-runtime` allocator code
- `spec/notes/runtime-costs.md`

## Activation note

A 2.0.0 manifest with `language.extensions` containing `gc` (§9.2.1), plus
`allocator.gc: "zkvm-runtime-ms-v1"` and `allocator.gc_threshold_bytes: n`
(`0 < n ≤ max_image_memory_bytes`); both absent when `gc` is not active. Requires
the generic 2.0.0 manifest plumbing from F-14a if not yet landed.

## Deliverables (three slices, one commit each, pushed to origin/develop)

- [x] **F-16a — manifest/allocator fields + roots contract** (`b060b09`). 2.0.0 manifest
      `allocator.gc`/`gc_threshold_bytes` validation; root set exactly as §9.2.2
      (frames/operand stack/globals/live temporaries/in-flight builtin args);
      no stale-slot roots.
- [x] **F-16b — pinned collector** (`87cfa24`; spec conflict on metering resolved in `spec/notes/f16-gc.md`: no guest `steps_used`). `zkvm-runtime-ms-v1` mark-sweep: allocation-only
      triggers at the threshold, second attempt before `MEMORY_LIMIT`, single
      collection site, fixed allocation-order traversal, cyclic collectability,
      metered worst-case cost in `steps_used`/cycles, no `memory_used` in receipt.
- [x] **F-16c — stress vectors + image + evidence** (`b5c0b91`; scope boundary recorded in `spec/notes/f16-gc.md`). Allocation pressure,
      reachable cycles, live-set-over-limit determinism (same allocation as no-GC
      reference), `output_hash`/`status` identity vs no-GC, byte-identical repeated
      runs, RSS/wall measurement; 2.0.0 `gc` image run via registry path; evidence
      note `spec/notes/f16-gc.md`; TASKS/PLAN updates.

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

## F-16d — AOT script-heap → collector integration (NEXT; closes F-16)

**Status:** OPEN. The collector exists only in `zkvm-runtime::gc` and is
exercised by Rust unit tests; the AOT-lowered script heap in
`compiler/tools/lower/lower.mjs` is still a linear-memory bump allocator and
never spills lowered roots into the collector. The `images/js-v1-gc` script
therefore does not trigger a collection. Close this gap.

- [ ] Route AOT script-heap allocations (arrays/strings/records/closure envs)
      through the pinned `zkvm-runtime-ms-v1` collector; preserve v1/no-gc
      behavior byte-identically.
- [ ] Spill roots at collection safepoints exactly per §9.2.2 roots contract
      (frame slots → operand stack → globals → live temporaries → in-flight
      builtin args); no stale/uninitialized roots; deterministic traversal.
- [ ] Add an acceptance vector where **cumulative allocation exceeds
      `run_memory_limit` while live set stays small** (genuine collection
      pressure): succeeds under `gc` with deterministic output, repeated runs
      byte-identical; the same script under no-GC hits `MEMORY_LIMIT`.
      No `memory_used` in receipt/outcome.
- [ ] Rebuild `images/js-v1-gc` (official recipe; reproducible image_id/vk/
      artifact hash across two output paths) and emit default-script
      output_hash evidence; add the vector to `f16-gc-gate.mjs`.
- [ ] Run the gc script through the real runtime (`om run` / proof+verify) when
      a matching backend binary is available; otherwise mark that evidence
      explicitly unclaimed. No receipt/claim/wire format change.
- [ ] Measure RSS/wall vs no-GC, update `spec/notes/f16-gc.md`, TASKS/PLAN,
      and close F-16 only when the above vector passes through the gc image.
