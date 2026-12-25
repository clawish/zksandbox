# F-47 — `zks image` manager + official image index (0.3.0)

**Status:** **OPEN 0.3.0 — NEXT TASK for the agent** (owner 2026-12-23: image management delayed to 0.3; picked as next after F-49 verification, 2026-12-24).
**Type:** CLI feature; no protocol/circuit/proof change.

## Job

Give the CLI an npm/rustup-like image manager: list official available images
from an index, download/install one, select it for compiling/proving, inspect and
remove; keep the bundled `js` image as the offline default. Later languages
(F-41) become registry entries, not CLI bundles.

## Read first

- `tasks/feature/F-46-tasks.md` (official image version + release record/index
  shape; F-47 consumes it)
- `spec/zksandbox.md` §8.1 (image registry keyed by image_id), §4.4 CLI surface
- `packages/cli/` (`bin/zks.js`, `prepare-package`, `stage-assets.sh`),
  `engine/crates/zks/src/main.rs` (`--image`, compile/run/prove/verify)
- `docs/cli.md`, README quick start/roadmap

## Proposed command surface (refine in an ADR if needed)

- `zks image list` — official index entries (name, version, image_id, language,
  size, installed/default); works offline for bundled/default js, network optional.
- `zks image add <name[@version]>` — fetch image bundle from its release asset,
  verify manifest/vk/image_id hashes against the index entry, install under
  `~/.zksandbox/images/<name>/<version>/`; clear errors on hash mismatch/network.
- `zks image use <name[@version]>` (and/or `--image` per command) — select default
  non-bundled image; `list`/`info` show current; `zks compile/run/prove` print
  image_id as today.
- `zks image remove <name[@version]>`; `zks image info <name[@version]>`.
- Custom/local images remain allowed by path; no forced registry check for user
  builds.

## Deliverables (slices; one commit each, pushed to origin/develop)

- [x] **F-47a — index + local store.** Define/consume `official-images.json`
      (from F-46b), cache dir + layout, offline behavior, integrity verification,
      and tests with a local fake index (no network in CI).
- [x] **F-47b — CLI commands.** Implement the list/add/use/remove/info verbs and
      wire selected image into compile/run/prove/verify lookup; keep default js
      bundled and all existing verbs/behavior unchanged when unused.
- [x] **F-47c — docs + e2e.** Docs (`docs/cli.md`, README, packages/cli README),
      fake-index e2e (add → use → compile/prove → verify → remove), error cases
      (bad hash, unknown image/version, offline, corrupt cache); cargo CLI tests,
      vector runner, V-05 gate; no wire/proof/receipt change.

## Constraints

- No protocol/receipt/proof/image-byte change; default bundled js works with no
  network. Don't force index checks on custom builds. No compiler provisioning
  decision needed here (language compile toolchains remain separate; image
  download is for runtime image/vk/manifest assets). F-05b stayed gated at
  F-47 time; closed 2026-12-24 once F-49 met the gate condition.

## Acceptance

With a test index: `zks image list/add/use/info/remove` work; downloaded images
are hash-verified; `--image`/default selection proves + verifies offline after
install; default js still works without the feature; docs + tests green.
