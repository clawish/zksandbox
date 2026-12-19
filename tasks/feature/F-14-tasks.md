# F-14 — Map / Set language extension (0.2.x backlog)

**Status:** parked 0.2.x. **Type:** feature.

## Job

Add deterministic in-runtime `Map` and `Set` as a 0.2.x JavaScript language
extension, with pinned iteration order and SameValueZero semantics. The
amendment is pre-written in `spec/language/js.md` §11.1 and activates for a
2.0.0 manifest carrying the `map-set` extension; the work is compiler/runtime,
vectors and updated reject coverage.

## Read first

- `spec/language/js.md` §11.0–§11.1 (annex D `map-set`), §2, §3 (JS-B9), §5, §6;
  `spec/zksandbox.md` §4, §6, §8, §9.2.1
- Existing serializer/runtime/value-model code and canonical JSON rules

## Deliverables

- [ ] Implement the D.1 contract: `Map`/`Set` surface, constructors, methods,
      insertion-order iteration, primitive-only keys / SameValueZero, R-04,
      array-returning `keys/values/entries`, and the reduced JS-B9 reject vectors;
- [ ] Compiler/lowering/runtime support; deterministic canonical behavior and
      no identity leaks.
- [ ] Reject/vector corpus additions plus oracle/differential coverage; all
      existing gates remain green.
- [ ] Evidence note + TASKS/PLAN updates.

## Do

- [ ] Take annex D.1 as the spec: activate it through the 2.0.0 manifest
      extension `map-set`; report contradictions instead of inventing surface or
      silently relaxing JS-B9.
- [ ] Implement lowering/runtime and tests against the amended contract.
- [ ] Add vectors for insertion order, SameValueZero edge cases (`NaN`, `-0`),
      heavy/deep keys if in scope, limits, and cross-run determinism.
- [ ] Run strict runner/verifier gates and record evidence.

## Constraints

- No host-map/object identity or nondeterministic iteration; pinned ordering only.
- Do not change existing JS-B9 bans for other types without a separate ruling.
- Parser/compiler/runtime changes stay deterministic under the 0.1.x toolchain.

## Acceptance

The amended spec is authoritative, all new vectors and reject vectors pass,
and a clean deterministic build has no oracle/differential divergence.
