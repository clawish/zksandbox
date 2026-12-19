# F-18 — extended Number conversions (0.2.x backlog)

**Status:** parked 0.2.x. **Type:** feature.

## Job

Unban and implement `toFixed`, `toPrecision`, `toExponential`, and non-10 radix
`Number.prototype.toString` for 0.2.x, using exact decimal/integer algorithms
from annex A.4 and the pinned numeric contract (currently JS-B17).

## Read first

- `spec/language/js.md` §11.0/§11.4 (annex D `number-formats`), §2.1/§2.4,
  §3 (JS-B17), annex A.4, §5.2
- `spec/zksandbox.md` §4; runtime number-to-string implementation
- Existing oracle/vector conventions (`compiler/tools/vector-oracle.py`)

## Deliverables

- [ ] Implement the D.4 contract: `toFixed`/`toPrecision`/`toExponential`/radix
      `toString` exact decimal/rational algorithms, R-19/R-11/R-10 faults, and the
      remaining JS-B17 reject vectors.
- [ ] Exact deterministic in-runtime implementation + conservative cycle costs.
- [ ] Independent oracle vectors for all fixed/precision/exponential/radix
      edges, plus differential checks; strict gates green.
- [ ] Evidence note + TASKS/PLAN updates.

## Do

- [ ] Take annex D.4 as the spec: activate through the 2.0.0 manifest extension
      `number-formats`; report contradictions instead of approximating.
- [ ] Implement exact conversions; no host formatting/host float shortcuts.
- [ ] Add vectors for rounding ties, ±0/NaN/Infinity, large/small magnitudes,
      radix boundaries, faults, and determinism.
- [ ] Measure cycles/RSS and record evidence.

## Constraints

- No approximation and no host number formatting; deterministic output only.
- Keep 0.1.x bans unchanged until the 0.2.x spec/version change.
- No silent protocol version bump.

## Acceptance

Spec amendment + implementation agree byte-exactly with independent oracle on
all released conversion vectors and all existing strict gates remain green.
