# F-17 — correctly-rounded transcendental libm (0.2.x backlog)

**Status:** parked 0.2.x. **Type:** feature.

## Job

Replace the 0.1.x JS-B17 ban on transcendental `Math` functions with a pinned,
correctly-rounded (per the amended numeric contract) runtime libm, with
independent oracle coverage.

## Read first

- `spec/language/js.md` §11.0/§11.3 (annex D `libm`), §2.1, §2.4, §3 (JS-B17),
  §5.2, annex A; `spec/zksandbox.md` §9.2.1 (`libm` manifest field)
- `spec/zksandbox.md` §4.3; runtime softfloat/math implementation
- `spec/notes/spike-numeric.md` for oracle/measurement style

## Deliverables

- [ ] Implement the D.3 contract: correctly-rounded release of the listed Math
      functions + `**`, pinned `libm: {id, hash}` manifest field, worst-case-path
      metering, and the residual JS-B17 reject vectors.
- [ ] In-runtime deterministic implementation (no host libm/FPU dependency),
      with conservative cycle accounting.
- [ ] Independent oracle vectors for released functions, boundary/NaN cases,
      and differential checks; all strict gates green.
- [ ] Evidence note + TASKS/PLAN updates.

## Do

- [ ] Take annex D.3 as the spec: activate through the 2.0.0 manifest extension
      `libm`; every released function must round correctly — leave unreleased any
      function the chosen implementation cannot establish.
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
