# F-18 — extended Number conversions (0.2.x backlog)

**Status:** open — next task (0.2.x). **Type:** feature.

## Job

Unban and implement `toFixed`, `toPrecision`, `toExponential`, and non-10 radix
`Number.prototype.toString` for 0.2.x, using exact decimal/integer algorithms
from annex A.4 and the pinned numeric contract (currently JS-B17).

## Read first

- `spec/language/js.md` §11.0/§11.4 (annex D `number-formats`), §2.1/§2.4,
  §3 (JS-B17), annex A.4, §5.2
- `spec/zksandbox.md` §4; runtime number-to-string implementation
- Existing oracle/vector conventions (`compiler/tools/vector-oracle.py`)

## Activation note

A 2.0.0 manifest with sorted `language.extensions: ["number-formats"]` (§9.2.1);
v1 (`1.0.0`) manifests/vectors stay byte-identical. Requires the generic 2.0.0
manifest plumbing (F-14a). The transcendental list and `**` stay banned unless
`libm` is also active.

## Deliverables (three slices, one commit each, pushed to origin/develop)

- [ ] **F-18a — exact `toFixed`.** Annex A.4 algorithm on the exact binary64
      value with ECMAScript digit argument handling and rounding ties (larger
      integer), special values (`NaN`/`±Infinity`/`-0`), R-19 range fault.
- [ ] **F-18b — `toPrecision`, `toExponential`, radix `toString`.** Exact decimal
      forms per annex D.4 + ECMAScript edition; radix 2..36 exact shortest
      round-trip; R-11/R-10 faults; conservative digit/limb metering.
- [ ] **F-18c — oracle vectors + image + evidence.** Independent oracle vectors
      over ties, ±0/NaN/Infinity, large/small magnitudes, radix boundaries, fault
      boundaries; differential checks; 2.0.0 image end-to-end via registry path;
      v1 vectors unchanged; evidence note `spec/notes/f18-number-formats.md`;
      TASKS/PLAN updates.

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
