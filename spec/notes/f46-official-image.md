# F-46 — official image release record + official-only toolchain check (0.2.0)

**Status:** DONE 2026-12-23. **Type:** release/docs/CI hardening; no wire,
receipt, circuit, layout, manifest-schema, proof-format, verifier or image-byte
change. F-05b remains gated.

## F-46a — official-only toolchain preflight

- Every `images/*/build.sh` now sources `images/check-toolchain.sh` only when
  `OFFICIAL_IMAGE_BUILD=1`. Plain local custom builds accept whatever
  `clang-20`/`clang` and linker are available (`ZKVM_CLANG` overrides the
  compiler), with no preflight error or warning. A different compiler/linker is
  simply another custom image with its own `image_id`, `vk` and proof bytes.
- The official path stays strict: `OFFICIAL_IMAGE_BUILD=1` checks the exact
  `rustc`/`cargo`/`clang`/`lld` pins in `compiler/toolchain-versions.json` via
  `images/check-toolchain.sh`. CI `v01`/`v05` jobs export
  `OFFICIAL_IMAGE_BUILD=1` and also run `bash images/check-toolchain.sh` directly;
  `images/check-build-repro.sh` exports `OFFICIAL_IMAGE_BUILD=1`; the official
  release job in `publish.yml` exports it too. `check-toolchain.sh` remains
  strict when invoked directly.
- Docs updated (`README.md`, `docs/cli.md`, `packages/cli/README.md`,
  `images/js-v1/README.md`, `images/js-v1-a20/README.md`,
  `images/js-v1-a28/README.md`): custom build = any toolchain, different
  identity; official reference = pinned toolchain + reproduce script.

## F-46b — official image version + GitHub release record

- `images/official-images.json` (schema 1) records the official `js-v1` entry:
  human version/tag `js-v1@0.1.0` / `image-js-v1-0.1.0`, intrinsic
  `image_id=4004b3f9…e28a`, `manifest_sha256=1550d898…06917`,
  `elf_sha256=f9d799a1…517cc`, `vk_sha256=088de8c4…8d79e`,
  `artifact_hash=dcd0d6c3…62fe`, `source_commit=d9e3b39c…34b3`, date
  `2026-12-23`. The manifest/image bytes are untouched; the human version lives
  only in the record.
- `images/OFFICIAL_IMAGES.md` is generated from the JSON by
  `images/official_images.py` and documents custom vs official images and
  comparison via `zks compile` / `receipt.image_id` vs the table. The script has
  `--write` (generate; requires a new `--version` if image hashes change and
  refuses to reuse a version for a changed image) and `--check` (verify every
  hash from `images/js-v1/manifest.json` + `images/js-v1/build/`, verify the
  manifest/vk/artifact consistency, generated Markdown exactness, version/tag
  shape and commit format). `images/check-build-repro.sh` runs `--check` against
  its clean pinned build, so the record cannot drift.
- `.github/workflows/publish.yml` gained `publish-official-image` on main pushes
  / manual dispatch: pinned official toolchain, build `js-v1`, run
  `official_images.py --check`, then create GitHub release/tag
  `image-js-v1-<version>` (targeting the recorded source commit) with
  `images/official-images.json`, `images/OFFICIAL_IMAGES.md`,
  `images/js-v1/manifest.json`, `build/vk.bin`, `build/runtime.elf`,
  `build/artifact.bin`. If the tag exists, assets are downloaded and `cmp`'d
  against the current record/build; drift fails rather than silently reusing a
  tag. Bump `--version` and regenerate the record when the image changes.

## F-46c — docs + verification

Docs: `README.md` now has an Official image reference section and explains
custom comparisons; `docs/cli.md` compile section points at the record and
`receipt.image_id`; `docs/overview.md` describes pinned official images and
custom builds; `spec/zksandbox.md` §8.1 has the official-record pointer;
`images/js-v1/README.md` lists the human version/tag; TASKS/PLAN updated.

Verification on this 12 GiB WSL2 VPS (same declared host/toolchain as F-45;
box-equivalent wrong clang supplied by the `/tmp/clang18wrap/clang-20` wrapper):

- **Plain local build with wrong/clang-18 alias succeeds silently:**
  `ZKVM_CLANG=/tmp/clang18wrap/clang-20 ./engine/target/release/zks compile
  examples/echo/script.js -o /tmp/f46-custom.zks` → exit 0, no preflight
  message; custom `image_id=33fc68af…8b75`, bundle `b411c4fe…` (138,661 B),
  custom `vk` sha256 `1dd6951f…dabe9`. `zks prove` on that bundle with the
  fixed seed produced `T=8192`, proof 247,118 B sha256 `7727ec98…3249`; `zks
  verify --vk /tmp/f46-custom.vk` → `OK`. (This is a different image from the
  official `4004b3f9…`, as expected.)
- **Official path rejects wrong clang:** `OFFICIAL_IMAGE_BUILD=1
  ZKVM_CLANG=/tmp/clang18wrap/clang-20 bash images/js-v1/build.sh /tmp/...`
  → exit 1 with `image build toolchain mismatch (F-45): clang required: Ubuntu
  clang version 20.1.2 ...; found ...: clang version 18.1.8`.
- **Official path passes with pinned clang/lld 20.1.2:** `OFFICIAL_IMAGE_BUILD=1
  bash images/js-v1/build.sh` reproduced tracked manifest `image_id=4004b3f9…`
  and `python3 images/official_images.py --check` →
  `official record check PASS: js-v1@0.1.0 image_id=4004b3f9… tag=image-js-v1-0.1.0`.
- **Record generator:** `--write` + `--check` passed; hashes match tracked
  `images/js-v1/manifest.json` and build outputs (ELF `f9d799a1…`, vk
  `088de8c4…`, artifact hash `dcd0d6c3…`). Tracked `images/js-v1/manifest.json`
  and `verifier/verifier.wasm` unchanged.
- **Gates:** `cargo test --release --offline -p zks --test cli` (5 passed),
  `node compiler/tools/vector-runner.mjs` PASS 102/102, `node
  compiler/tools/v05-release-gate.mjs` PASS mandatory 10/10 with pinned
  verifier wasm `3e1f19c3…` (F-05b/P-02 still explicitly gated/pending).
  `images/check-build-repro.sh echo` passes with the record check integrated.
- The 8 GB box was not directly reachable in this session; the local
  clang-18.1.8 wrapper reproduces the box's wrong-toolchain behavior, and the
  official gate is now explicit (`OFFICIAL_IMAGE_BUILD=1`) rather than silently
  blocking custom builds. F-05b remains gated; no CI-reproducibility claim
  beyond the recorded official path is made.

## 0.3.0 follow-up — `js-v1@0.1.1` (2026-12-30, F-54a PR #22 review)

The F-02 deterministic bundler ADR changed `compiler_image` from `573e6a9a…`
to `28230771…`, so rebuilding with `OFFICIAL_IMAGE_BUILD=1` reproduced the
same `image_id=4004b3f9…`, manifest `1550d898…`, ELF `f9d799a1…`, and vk
`088de8c4…`, but `artifact_hash` changed `dcd0d6c3…` → `06b6add0…`. Because
`artifact_hash` is part of the official record, the human release label was
bumped via `python3 images/official_images.py --write --version js-v1@0.1.1`
(tag `image-js-v1-0.1.1`, date 2026-12-30; `js-v1@0.1.0` / `image-js-v1-0.1.0`
remains the immutable 0.2.1 release label). `python3
images/official_images.py --check` PASS on the PR head. No manifest/image/ELF/vk/
proof/receipt/wire/verifier byte changed — only the record metadata and docs.
