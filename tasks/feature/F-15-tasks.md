# F-15 — BigInt language extension (0.2.x backlog)

**Status:** parked 0.2.x. **Type:** feature.

## Job

Add deterministic `BigInt` as a 0.2.x JavaScript language extension with pinned
literal/operator/conversion/JSON semantics, replacing its current JS-B9 ban.
The amendment is pre-written in `spec/language/js.md` §11.2 and activates for
a 2.0.0 manifest carrying the `bigint` extension; the work is runtime/compiler
support and vectors.

## Read first

- `spec/language/js.md` §11.0–§11.2 (annex D `bigint`), §2.1 (numeric law),
  §3 (JS-B9/JS-B17), §5, annex A; `spec/zksandbox.md` §9.2.1
- `spec/zksandbox.md` §4 (determinism/memory), §8 (versioning)
- Existing number conversion/softfloat implementation and oracle tools

## Deliverables

- [ ] Implement the D.2 contract: literal grammar, operators/`**` exponent rule,
      `typeof "bigint"`, bigint/number comparison law, R-05/R-06/R-07/R-10/R-12/
      R-14 faults and conversions/JSON policy, with updated JS-B vectors;
- [ ] Lowering/runtime support with deterministic arithmetic bounds/costs and
      no host-only implementation behavior.
- [ ] New oracle/differential vectors plus reject updates; strict gates green.
- [ ] Evidence note + TASKS/PLAN updates.

## Do

- [ ] Take annex D.2 as the spec: activate it through the 2.0.0 manifest
      extension `bigint`; report contradictions instead of inventing semantics.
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
