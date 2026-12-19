# F-14 — Map / Set language extension (0.2.x backlog)

**Status:** parked 0.2.x. **Type:** feature.

## Job

Add deterministic in-runtime `Map` and `Set` as a 0.2.x JavaScript language
extension, with pinned iteration order and SameValueZero semantics. This
requires a language-spec amendment (currently JS-B9), compiler/runtime work,
vectors, and updated reject coverage.

## Read first

- `spec/language/js.md` §2, §3 (JS-B9), §5, §6; `spec/zksandbox.md` §4, §6, §8
- Existing serializer/runtime/value-model code and canonical JSON rules

## Deliverables

- [ ] Language-spec amendment: `Map`/`Set` surface, constructors, methods,
      insertion-order iteration, key equality (SameValueZero), error/limit
      behavior, and updated JS-B rule/vectors.
- [ ] Compiler/lowering/runtime support; deterministic canonical behavior and
      no identity leaks.
- [ ] Reject/vector corpus additions plus oracle/differential coverage; all
      existing gates remain green.
- [ ] Evidence note + TASKS/PLAN updates.

## Do

- [ ] Write the spec amendment + reject-vector plan first; do not implement an
      unruled surface or silently relax JS-B9.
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
