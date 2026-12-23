# F-46 — official image release record + official-only toolchain check (0.2.0)

**Status:** OPEN — 0.2.0, next (owner 2026-12-23 20:12: "write down tasks, i'll let
agent to do it"). **Type:** release/docs/CI hardening; no protocol/image-byte
change intended. Precedes cutting 0.2.0.

## Job

Two owner decisions from 2026-12-23:

1. **User builds must not be blocked or nagged.** A user may build any image with
   any toolchain — it is simply another image, verified with its own vk. Exact
   toolchain pinning is only for our official build/reproducibility path.
2. **Publish the official image identity and a human version on GitHub** so users
   can compare/verify against it; when the image changes, publish a new version.

## Read first

- `spec/notes/f45-build-determinism.md`, `spec/notes/f44-large-example.md`
- `images/check-toolchain.sh`, `images/check-build-repro.sh`, `images/*/build.sh`,
  `compiler/toolchain-versions.json`, `.github/workflows/ci.yml`, `publish.yml`
- `images/js-v1/README.md` (pinned image block), `spec/zksandbox.md` §8.1 image
  registry, `docs/cli.md`, `README.md`
- `tasks/feature/F-45-tasks.md`

## Deliverables (slices; one commit each, pushed to origin/develop)

- [ ] **F-46a — official-only toolchain preflight.** Remove the unconditional
      `source check-toolchain.sh` from every user-facing `images/*/build.sh`
      (or make it conditional on `ZKVM_OFFICIAL_BUILD=1`): plain local builds
      proceed with whatever compiler/linker is present, no error and no warning.
      Official builds enforce exact versions: CI `v01`/`v05` jobs, release/publish
      jobs, `images/check-build-repro.sh`, and any official image-build wrapper
      export `ZKVM_OFFICIAL_BUILD=1` (or call `check-toolchain.sh` directly before
      the build). `check-toolchain.sh` stays strict when invoked. Update docs
      (`images/*/README.md`, `docs/cli.md`, README) to say: custom build = any
      toolchain, different image_id/vk/proof; official reference requires the
      pinned toolchain (and reproduce script).
- [ ] **F-46b — official image version + GitHub release record.** Add a versioned
      official-image record (e.g. `images/official-images.json` plus generated
      `images/OFFICIAL_IMAGES.md`) with per entry: image **version** (human
      semver/tag, e.g. `js-v1@0.1.0`; bump on image change), `image_id`,
      manifest sha256, ELF sha256, vk sha256, artifact_hash, source commit, date.
      Keep `image_id` as the intrinsic content hash (do **not** add mutable
      version fields to the manifest / change image bytes). Add a script/test that
      generates/verifies the record from `images/js-v1/manifest.json` +
      `images/js-v1/build/` (or build outputs) so it cannot drift. Add a GitHub
      release workflow/job (or documented release step in `publish.yml`) that
      attaches the record + manifest/vk and tags e.g. `image-js-v1-0.1.0`; bump
      `publish.yml`/docs to publish a new image record/tag when the record
      changes.
- [ ] **F-46c — docs + verification.** Update README/docs (image reference + how
      a user compares their custom image: `zks compile`/`receipt.image_id` vs
      official record), `spec/zksandbox.md` §8.1 pointer if needed, `TASKS.md`/
      `tasks/PLAN.md`, and evidence note (`spec/notes/f46-official-image.md`).
      Verify on the 8 GB box:
      - a plain local `zks compile` with the box's clang-18 alias **succeeds**
        (no preflight error) and produces its own image/vk/proof;
      - the official path (CI job equivalent / check-build-repro or
        `ZKVM_OFFICIAL_BUILD=1` build) **fails** on the wrong clang and passes on
        clang/lld 20.1.2 (VPS or corrected box);
      - record generator matches the tracked manifest/image_id; CI config tests
        pass (`cargo test --release --offline -p zks --test cli`,
        `node compiler/tools/vector-runner.mjs`, V-05 gate) and no tracked image
        pin changes.

## Constraints

- No wire/receipt/circuit/layout/manifest-schema/image-byte/verifier change; no
  new `zks image ...` CLI verb (that is F-47, 0.3).
- Keep F-05b gated; don't claim CI reproducibility. Don't weaken official checks.
- Custom builds are legitimate: no warning/no refusal for them.
- Heavy builds/proofs only on the box (or VPS with clang-20.1.2); sleep box after.

## Acceptance

Local user build without pinned toolchain succeeds silently; official/CI path
enforces exact toolchain; `images/official-images.json` has a versioned entry
matching the tracked image (`js-v1`, image_id `4004b3f9…`, hashes matching),
record generator + test pass; a GitHub release record/tag recipe exists and is
documented; docs explain custom vs official; all gates green.
