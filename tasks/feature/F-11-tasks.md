# F-11 — production A=24 runtime image (0.1.x default)

**Status:** DONE. **Type:** feature.

## Job

Materialize the owner-selected **A=24** production profile as the actual 0.1.x
reference runtime image. Today `images/js-v1/` is still the A=28 high-memory
recipe and the real low-A evidence lives in `images/js-v1-a20/`. Build the
A=24 recipe/manifest and produce a real, verified A=24 hello seal.

## Read first

- `spec/zksandbox.md` §3.1 (A=24 selected reference image), §3.2, §3.5, §8
- `spec/notes/p02-sweep.md` (A=24 measurements and selection basis)
- `images/js-v1/README.md`, `images/js-v1-a20/README.md`
- `spec/notes/v01-evidence.md`, `tasks/feature/F-05b-tasks.md`

## Deliverables

- [x] A=24 production build recipe and canonical manifest (`ram_log_words=24`,
      `max_image_memory_bytes=100663296`, default `run_memory_limit=67108864`,
      pinned `ligerito/provable-120/sha384`), producing ELF/vk/artifact/region.
- [x] A real A=24 proof + canonical receipt/verification (claim-emitting path per
      §3.3, verified by `om`/`zkvm-backend`/F-08 wasm like V-01); no A=28 proof.
- [x] High-memory A=28 recipe clearly separated/retained as a non-default
      profile, not silently deleted.
- [x] Evidence note (`spec/notes/f11-a24-image.md`) with commands, hashes,
      peak RSS/wall, `image_id`, artifact hash, seal/verify proof.
- [x] README/TASKS/PLAN updates; clean reproducible rebuild.

## Do

- [x] Update `images/js-v1/` (or add an explicitly named A=24 directory if that
      is the cleaner layout) for A=24: linker layout, runtime shim/claim
      emission, build script, manifest, package/region.
- [x] Run the A=24 build and a real seal under the pinned profile; record
      measured peak RSS/wall (P-02 predicts ~2.3 GiB at T=2^18) and verify the
      executable/receipt.
- [x] Keep A=28 recipe documented as high-memory-only (no local proof attempt);
      update stale A=28-as-default references.
- [x] Record evidence and tick `TASKS.md`/PLAN only after a clean rebuild and
      verification pass.

## Constraints

- Owner ruling: **A=24 is the 0.1.x production default**; do not change the
  profile back or silently alter wire formats.
- Do not claim a seal without real proving; no hand-built receipt fields.
- Do not attempt A=28 proving on a constrained host; keep its prior OOM posture
  documented.
- Preserve `images/js-v1-a20/` evidence and all existing strict gates.

## Acceptance

From a clean checkout, `images/js-v1/` (or the named A=24 production directory)
rebuilds deterministically, its manifest/`image_id`/ELF/vk match the tracked
files, and a real A=24 proof verifies with the shipping verifier paths.
