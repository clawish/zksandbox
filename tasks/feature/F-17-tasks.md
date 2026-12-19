# F-17 — correctly-rounded transcendental libm (0.2.x backlog)

**Status:** parked 0.2.x. **Type:** feature.

## Job

Replace the 0.1.x JS-B17 ban on transcendental `Math` functions with a pinned,
correctly-rounded (per the amended numeric contract) runtime libm, with
independent oracle coverage.

## Read first

- `spec/language/js.md` §2.1, §2.4 (Math whitelist), §3 (JS-B17), §5.2, annex A
- `spec/zksandbox.md` §4.3; runtime softfloat/math implementation
- `spec/notes/spike-numeric.md` for oracle/measurement style

## Deliverables

- [ ] Spec amendment naming the pinned libm algorithms/hash, exact rounding
      contract, and functions released from JS-B17; reject-vector updates.
- [ ] In-runtime deterministic implementation (no host libm/FPU dependency),
      with conservative cycle accounting.
- [ ] Independent oracle vectors for released functions, boundary/NaN cases,
      and differential checks; all strict gates green.
- [ ] Evidence note + TASKS/PLAN updates.

## Do

- [ ] Define exact rounding/edge semantics and pinned implementation before code;
      include `pow`, `**` and radix/conversion interactions only if ruled.
- [ ] Implement runtime libm + tests against the oracle; record max error bound
      if exact rounding is not achievable for any function.
- [ ] Add vectors and update oracle/differential/AC coverage; verify byte
      determinism across runs.
- [ ] Record cycle/RSS costs in evidence.

## Constraints

- No host libm or host FPU fallback; no undocumented approximation.
- Do not release JS-B17 functions without spec ruling + vectors.
- Maintain 0.1.x behavior unchanged unless the profile/spec version bumps.

## Acceptance

The spec, pinned implementation, and oracle vectors agree on all released
functions; no unresolved approximation gaps are counted as passing.
