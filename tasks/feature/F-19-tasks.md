# F-19 — image registry + per-run hot switch

**Status:** DONE (F-19a `cfbcc7b`, F-19b `3ddc3c5`, F-19c commit adding `spec/notes/f19-image-registry.md`). **Type:** feature.

## Job

Make image and backend swap a working host capability per `spec/zksandbox.md` §8.1: an
in-memory/persistent **registry** of immutable images keyed by `image_id`, with
per-run dispatch for compile, prove and verify paths so several images (A profiles,
language profiles, backends) can be loaded and switched without restarting the
process. In-flight runs keep their snapshot; new runs see added/removed entries.

## Read first

- `spec/zksandbox.md` §8.1 (registry, dispatch, hot switch, caching), §8 (epochs),
  §1.2 (`IO-B4`/`IO-B5`/`IO-B7`/`IO-B8`), §3.4 (`VR-B3`), §3.1 (manifest)
- `images/js-v1/`, `images/js-v1-a20/` manifests; `compiler/crates/zkvm-receipt/`,
  `verifier/`, `compiler/tools/v05-verifier-matrix.mjs`

## Deliverables

- [x] **F-19a — registry store + validation.** Keyed by `image_id`; load checks
      manifest self-hash, pinned profile (`IO-B8`), language profile/spec version,
      limit coherence (`run_memory_limit ≤ max_image_memory_bytes ≤ 2^(A+3)`), artifact
      meta `image_id`; immutable entries; reject reasons are explicit boundary rules.
- [x] **F-19b — per-run dispatch + hot add/remove.** Compile, prove, verify paths
      resolve their image only from the registry (no global current image, no default
      fallback); in-flight snapshot held for the run; add/remove affects new runs only;
      concurrent runs across images with caches keyed by `image_id`/`backend.id`.
- [x] **F-19c — tests + evidence.** Two placeholder images (e.g. `js-v1` A=24 manifest
      and `js-v1-a20`) registered at once: dispatch each by `image_id`; wrong
      image/artifact pairing rejects (`IO-B7`), unknown verify image rejects `VR-B3`,
      removed image refuses new runs while an in-flight run completes; strict gates
      unchanged (V-02/V-03/V-04/V-05, 102/102) and no per-image state leaks. Evidence
      `spec/notes/f19-image-registry.md`; one commit per slice, pushed.

## Do

- [x] Implement the registry as a small host library (plus a CLI/adapter seam) without
      changing receipt, artifact or manifest wire formats.
- [x] Route existing prove/verify paths (`om`/`zkvm-backend`, F-08 wasm verifier,
      `zkvm-receipt`) through the registry lookup; keep current single-image behaviour
      as a one-entry registry.
- [x] Prove hot add/remove and concurrency with deterministic tests and record the
      commands/evidence; no network fetching; no A=28 proof on this host.

## Constraints

- No new receipt/manifest/artifact field; no format version bump.
- Never verify or prove with an image other than the one named by the input/receipt.
- No fallback to a default image; unknown image is an explicit reject.
- Old receipts stay verifiable after the image is removed from the registry's active
  set (verification must accept an explicitly supplied old image; retirement policy is
  host-level, not a format change).

## Acceptance

A single host process registers at least two images, dispatches compile/prove/verify by
`image_id`, supports add/remove without restart, keeps in-flight runs consistent and
produces the §8.1 rejects; evidence and tests are recorded in the repo.

## Completion summary

- **F-19a (`cfbcc7b`):** `compiler/crates/zkvm-registry/` immutable registry keyed by
  `image_id`, manifest/self-hash/profile/language/limits/artifact-template
  validation with explicit `IO-B4`/`IO-B5`/`IO-B7`/`IO-B8` rejects; no entry mutation.
- **F-19b (`3ddc3c5`):** per-run compile/prove/verify dispatch with no default
  fallback, in-flight `Arc<ImageEntry>` snapshots, hot add/remove semantics,
  `(image_id, backend_id, namespace)` caches, and `zkvm-backend` prove/verify +
  `zkvm-receipt` adapter seam; registry core independent of `om`.
- **F-19c:** two-image (A=24 + A=20) dispatch, wrong pairing `IO-B7`, unknown
  verify `VR-B3`, F-08 wasm registry-selected manifest verification, removed
  image refuses new runs while in-flight completes, old receipt verifies via
  pinned snapshot, concurrent cross-image runs/cache isolation; evidence in
  `spec/notes/f19-image-registry.md`.
