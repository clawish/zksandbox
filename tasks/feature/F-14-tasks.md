# F-14 — Map / Set language extension (0.2.x backlog)

**Status:** DONE (F-14a `cfaf3db`, F-14b `26c7940`, F-14c commit adding `spec/notes/f14-map-set.md`). **Type:** feature.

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

## Activation prerequisite (2.0.0 manifest)

An image with the extension is a `language.spec_version` `2.0.0` manifest carrying
`sorted language.extensions: ["map-set"]` (framework §9.2.1). Implement that
plumbing first (F-14a): accept 2.0.0 manifests, and reject `IO-B11` for the
`extensions` key on a 1.0.0 manifest, an unknown id, a duplicate, or an unsorted
list. v1 (`1.0.0`) manifests, images and the existing vector corpus stay
byte-identical.

## Deliverables (three slices, one commit each, pushed to origin/develop)

- [x] **F-14a — 2.0.0 manifest support + activation plumbing.** Manifest parser,
      registry validation and boundary rejects per §9.2.1 (`IO-B11`); 1.0.0 stays
      fully supported.
- [x] **F-14b — language implementation per annex D.1.** `Map`/`Set` globals and
      constructors (array of `[k,v]` pairs / array of values; no iterators);
      method table exactly as D.1 (`set/get/has/delete/clear/size/forEach/keys/
      values/entries` returning **arrays**; Set `add/has/delete/clear/size/
      forEach/values`); primitive-only keys + SameValueZero (compile reject for
      static literals, R-04 otherwise with pinned message); insertion-order
      iteration (update keeps position, delete+re-add appends); no JSON surface;
      JS-B9 loses **only** `Map`/`Set`. Add conformance + reject + oracle vectors;
      v1 corpus unchanged.
- [x] **F-14c — runtime/compiler integration, 2.0.0 image, evidence.** Build a
      2.0.0 image with `map-set` enabled (new `image_id`), execute Map/Set scripts
      end-to-end through the real runtime, verify via the registry-selected path
      (F-19); confirm v1 images and all existing gates unchanged. Evidence note
      `spec/notes/f14-map-set.md`; update `TASKS.md`, `tasks/PLAN.md`, this brief.

## Do

- [x] Take annex D.1 as the spec: activate it through the 2.0.0 manifest
      extension `map-set`; report contradictions instead of inventing surface or
      silently relaxing JS-B9.
- [x] Implement lowering/runtime and tests against the amended contract.
- [x] Add vectors for insertion order, SameValueZero edge cases (`NaN`, `-0`),
      heavy/deep keys if in scope, limits, and cross-run determinism.
- [x] Run strict runner/verifier gates and record evidence.

## Constraints

- No host-map/object identity or nondeterministic iteration; pinned ordering only.
- Do not change existing JS-B9 bans for other types without a separate ruling.
- Parser/compiler/runtime changes stay deterministic under the 0.1.x toolchain.
- No receipt/artifact wire changes beyond the §9.2.1 manifest fields; no A=26/A=28
  proofs; keep the registry/dispatch independent of `om`.
- Existing V-02/V-03/V-04/V-05 gates and the strict vector runner stay green.

## Acceptance

The amended spec is authoritative, all new vectors and reject vectors pass,
and a clean deterministic build has no oracle/differential divergence.

## Completion summary

- **F-14a (`cfaf3db`):** 2.0.0 manifest support in `zkvm-registry` with sorted
  `language.extensions`, §9.2.1 libm/gc coherence, and `IO-B11` rejects; 1.0.0
  manifests supported unchanged.
- **F-14b (`26c7940`):** Annex D.1 Map/Set lowering (primitive SameValueZero keys,
  insertion order, array-returning iteration, forEach, R-04, no JSON/slot
  surface), subset activation (`--extensions map-set`, only Map/Set leave
  JS-B9), `vectors/extensions` (8 conformance, 4 independent Python-oracle, 5
  reject/activation) and `f14-map-set-gate.mjs`; v1 runner 102/102.
- **F-14c:** new 2.0.0 `images/js-v1-map-set/` image (`image_id=828af588…d0db`),
  real-runtime Map/Set execution (`om run` exit 0, steps_used=1382, output_hash
  matches `1|1`), F-19 registry dispatch verify test alongside v1 A=20 fixture,
  evidence in `spec/notes/f14-map-set.md`; gates green, no A=26/A=28 proofs.
