# F-18 — extended Number conversions (0.2.x backlog)

**Status:** DONE (F-18a `1330016`, F-18b `f7064ce`, F-18c commit adding `spec/notes/f18-number-formats.md`). **Type:** feature.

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

- [x] **F-18a — exact `toFixed`.** Annex A.4 algorithm on the exact binary64
      value with ECMAScript digit argument handling and rounding ties (larger
      integer), special values (`NaN`/`±Infinity`/`-0`), R-19 range fault.
- [x] **F-18b — `toPrecision`, `toExponential`, radix `toString`.** Exact decimal
      forms per annex D.4 + ECMAScript edition; radix 2..36 exact shortest
      round-trip; R-11/R-10 faults; conservative digit/limb metering.
- [x] **F-18c — oracle vectors + image + evidence.** Independent oracle vectors
      over ties, ±0/NaN/Infinity, large/small magnitudes, radix boundaries, fault
      boundaries; differential checks; 2.0.0 image end-to-end via registry path;
      v1 vectors unchanged; evidence note `spec/notes/f18-number-formats.md`;
      TASKS/PLAN updates.

## Do

- [x] Take annex D.4 as the spec: activate through the 2.0.0 manifest extension
      `number-formats`; report contradictions instead of approximating.
- [x] Implement exact conversions; no host formatting/host float shortcuts.
- [x] Add vectors for rounding ties, ±0/NaN/Infinity, large/small magnitudes,
      radix boundaries, faults, and determinism.
- [x] Measure cycles/RSS and record evidence.

## Constraints

- No approximation and no host number formatting; deterministic output only.
- Keep 0.1.x bans unchanged until the 0.2.x spec/version change.
- No silent protocol version bump.

## Acceptance

Spec amendment + implementation agree byte-exactly with independent oracle on
all released conversion vectors and all existing strict gates remain green.

## Completion summary

- **F-18a (`1330016`):** exact Big-integer Annex A.4 `toFixed` over binary64 bits in `zkvm-number-formats`, R-19 range fault, lowering/ABI plumbing under the `number-formats` 2.0 extension.
- **F-18b (`f7064ce`):** exact `toPrecision`, `toExponential`, and radix 2..36 shortest round-trip `toString`; catchable R-10/R-11/R-19; conservative 256-step / 400,000-cycle per-call charge; subset activation releases only D.4 methods and keeps `toLocaleString`/transcendentals/`**`/JS-B9 banned.
- **F-18c:** independent from-spec Fraction oracle, 18 conformance vectors + 9 rejects, Rust differential helper over 146 oracle calls (`F18 NUMBER-FORMATS PASS`), new 2.0.0 image `images/js-v1-number-formats/` (`image_id=991f931d…624c`, real-runtime `om run` exit 0, steps_used 5460), registry dispatch test, refreshed V-01/V-05b evidence, evidence note `spec/notes/f18-number-formats.md`; v1 corpus 102/102 unchanged; V-05 mandatory 10/10; no A=26/A=28 proofs.
