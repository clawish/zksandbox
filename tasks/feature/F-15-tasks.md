# F-15 — BigInt language extension (0.2.x backlog)

**Status:** parked 0.2.x. **Type:** feature.

## Job

Add deterministic `BigInt` as a 0.2.x JavaScript language extension with pinned
literal/operator/conversion/JSON semantics, replacing its current JS-B9 ban.
Requires a language-spec amendment, runtime/compiler support, and vectors.

## Read first

- `spec/language/js.md` §2.1 (numeric law), §3 (JS-B9/JS-B17), §5, annex A
- `spec/zksandbox.md` §4 (determinism/memory), §8 (versioning)
- Existing number conversion/softfloat implementation and oracle tools

## Deliverables

- [ ] Language-spec amendment: BigInt literal grammar, operators, comparisons,
      mixing rules with `number`, conversions/JSON policy, limits/faults,
      updated JS-B rules/vectors.
- [ ] Lowering/runtime support with deterministic arithmetic bounds/costs and
      no host-only implementation behavior.
- [ ] New oracle/differential vectors plus reject updates; strict gates green.
- [ ] Evidence note + TASKS/PLAN updates.

## Do

- [ ] Draft and get the spec amendment first (no unruled BigInt surface).
- [ ] Implement exact integer semantics and deterministic size/limit handling.
- [ ] Add vectors for boundaries, conversions, mixing errors, JSON behavior and
      determinism; update oracle/differential coverage.
- [ ] Record proof/determinism evidence and update task docs.

## Constraints

- Exact deterministic semantics; no approximation or host bigint big-bang.
- Keep existing `number` law unchanged except explicitly ruled mixing rules.
- No silent wire/spec version bump; follow versioning rules.

## Acceptance

Amended spec + complete vectors/rejects + deterministic implementation pass all
strict gates with oracle coverage recorded.
