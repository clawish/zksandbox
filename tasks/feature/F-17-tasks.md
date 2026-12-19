# F-17 — correctly-rounded transcendental libm (0.2.x backlog)

**Status:** DONE (established subset `Math.cbrt`/`Math.hypot`; F-17a `613ceac`, F-17b `42ccb4a`, F-17c commit adding `spec/notes/f17-libm.md`; all other D.3 functions and `**` remain JS-B17). **Type:** feature.

## Job

Replace the 0.1.x JS-B17 ban on transcendental `Math` functions with a pinned,
correctly-rounded (per the amended numeric contract) runtime libm, with
independent oracle coverage.

## Read first

- `spec/language/js.md` §11.0/§11.3 (annex D `libm`), §2.1, §2.4, §3 (JS-B17),
  §5.2, annex A; `spec/zksandbox.md` §9.2.1 (`libm` manifest field)
- `spec/zksandbox.md` §4.3; runtime softfloat/math implementation
- `spec/notes/spike-numeric.md` for oracle/measurement style

## Activation note

A 2.0.0 manifest with sorted `language.extensions: ["libm"]` plus
`libm: {"id": "<id>", "hash": "<sha384 of implementation source>"}` (§9.2.1);
the field is forbidden when `libm` is absent. Requires the generic 2.0.0 manifest
plumbing (F-14a). Release only functions whose correct rounding the pinned
implementation establishes; others stay in JS-B17.

## Deliverables (three slices, one commit each, pushed to origin/develop)

- [x] **F-17a — pinned implementation.** In-runtime exact algorithm family
      (integer/table reduction + ≥122-bit fixed-point polynomial, one rounding)
      for the listed `Math` functions and `**`; no host libm/FPU; manifest
      `{id, hash}` wiring; worst-case-path cycle accounting.
- [x] **F-17b — independent oracle + vectors.** Arbitrary-precision oracle
      (integer/rational, not the runtime implementation) generating hard-to-round,
      special-value, signed-zero and boundary vectors; released-function vectors +
      residual JS-B17 reject vectors; differential checks.
- [x] **F-17c — image + gates + evidence.** 2.0.0 `libm` image runs end-to-end
      via the registry path; byte determinism across repeated runs; cycles/RSS
      recorded; evidence note `spec/notes/f17-libm.md`; TASKS/PLAN updates.
      Report any function left unreleased and why.

## Do

- [x] Take annex D.3 as the spec: activate through the 2.0.0 manifest extension
      `libm`; every released function must round correctly — leave unreleased any
      function the chosen implementation cannot establish.
- [x] Implement runtime libm (released subset) + tests against the oracle; record max error bound
      if exact rounding is not achievable for any function.
- [x] Add vectors and update oracle/differential/AC coverage; verify byte
      determinism across runs.
- [x] Record cycle/RSS costs in evidence.

## Constraints

- No host libm or host FPU fallback; no undocumented approximation.
- Do not release JS-B17 functions without spec ruling + vectors.
- Maintain 0.1.x behavior unchanged unless the profile/spec version bumps.

## Acceptance

The spec, pinned implementation, and oracle vectors agree on all released
functions; no unresolved approximation gaps are counted as passing.

## Completion summary

- **F-17a (`613ceac`):** new `no_std` `zkvm-libm` crate with exact Big-integer correctly-rounded `Math.cbrt` and single-rounded `Math.hypot`; runtime ABI helpers with fixed 256-step/400,000-cycle metering; lowering/validator activation of only these two; `libm` `{id, hash}` manifest wiring.
- **F-17b (`42ccb4a`):** independent exact-Fraction oracle, 7 conformance vectors (74 oracle calls) + 11 reject cases, Rust differential helper/gate (`F17 LIBM PASS`).
- **F-17c:** 2.0.0 `images/js-v1-libm/` image (`image_id=4d033f16…13b4`, `libm` pin), real-runtime `om run` twice identical (`steps_used=1422`, output `true`), registry dispatch test, refreshed V-01/V-05b evidence, evidence note `spec/notes/f17-libm.md`; v1 corpus 102/102; V-05 mandatory 10/10. **Unreleased:** all other D.3 functions (`sin/cos/tan/asin/acos/atan/atan2/sinh/cosh/tanh/asinh/acosh/atanh/exp/expm1/log/log1p/log2/log10/pow`) and `**`/`**=` stay JS-B17 because correct rounding for the fixed-point polynomial/argument-reduction family was not established; no approximations are counted as passing.
