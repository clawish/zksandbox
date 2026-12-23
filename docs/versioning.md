# Versioning policy

> User/contributor guide. Normative rule: [`../spec/zksandbox.md`](../spec/zksandbox.md) §8.
> zksandbox uses **Semantic Versioning 2.0.0** for release and package versions.

## What SemVer is

**Semantic Versioning 2.0.0** is the convention `MAJOR.MINOR.PATCH` for the
public contract:

- **MAJOR** — an incompatible contract/API change.
- **MINOR** — backwards-compatible new functionality.
- **PATCH** — a backwards-compatible fix.
- Optional suffixes: `1.2.0-rc.1` (pre-release), `1.2.0+build` (build metadata).
- `0.y.z` means initial development: the public contract is not stable yet, so
  breaking changes normally bump the **minor**.

Versions are **chosen labels on released snapshots**, not commit counters. A
package can jump a number (for example `0.1.2 → 0.3.0`) because new scope landed
or because intermediate versions were never released. npm uses these numbers for
dependency ranges (`^0.1.0` and similar), and dist-tags (`latest`, `next`) point
at chosen releases.

## Release line and tagging

- **`develop`** is the integration/work branch. It may carry the next intended
  version in package metadata (e.g. `0.1.0-dev`), but it is not a release.
- **`main`** is the released line. Every released state is an annotated tag
  `vX.Y.Z` on a `main` commit.
- **One release cut = one version/tag:**
  1. finish and verify on `develop`;
  2. merge `develop` → `main` (fast-forward or merge commit);
  3. put one annotated tag `vX.Y.Z` on the resulting `main` commit;
  4. push `main` and the tag;
  5. create the release notes (and publish packages when applicable).
  Individual commits or merges inside the release do not each get a version.
- **Never move/reuse a published tag or version** for different content. To fix
  a release, publish a new patch version.
- Release notes list the changes and any explicit scope/breaking notes.

## Choosing the number (pre-1.0: `0.MINOR.PATCH`)

| change | bump | example |
|---|---|---|
| backwards-compatible fix, docs, tests, internal implementation; same wire/image/CLI contract | **PATCH** | `0.1.0 → 0.1.1` |
| backwards-compatible new feature | **MINOR** | `0.1.0 → 0.2.0` |
| explicitly ruled scope or contract change while 0.x API is unstable (new image/profile, new precompile, language extension, CLI surface change, new receipt/wire version requiring a new image pin) | **MINOR** (call it out in release notes) | `0.1.0 → 0.2.0` |
| first stable/audited public contract | **`1.0.0`** | `0.x → 1.0.0` |
| incompatible contract change after 1.0.0 | **MAJOR** | `1.2.0 → 2.0.0` |

Pre-releases use `-rc.N` / `-beta.N`; npm `latest` points only at a final
release and prereleases use `next` / `beta`.

## Independent version axes

Package/release versions are **not** the same as wire, image or spec versions.
These bump only when their own contract changes:

| axis | example | when it changes |
|---|---|---|
| **package/release** | `v0.1.0` | release cut (this policy) |
| **receipt format** | receipt `v: 2` | receipt layout/status-map change; verifier rejects unsupported `v` (`VR-B4`) |
| **hash labels** | `zksandbox/*/v1\0` | commitment domain changes |
| **image** | manifest `image_id` / `backend.version` / artifact version | image build/contract change |
| **language spec** | `language.spec_version` | language contract change |

Never derive one axis from another. A package release can contain no wire
change, and a wire change always produces a new image/format version.

## History

- The **first public release is `v0.1.0`**; development commits before it are
  not numbered.
- The earlier patch-per-commit / “99 patches → minor” rule (2026-12-19(j)) is
  retired — see `spec/zksandbox.md` §8 and changelog 2026-12-21(h).

## Official image release automation

The `publish` workflow rebuilds the committed official image with the pinned
toolchain, verifies `images/official-images.json` with
`python3 images/official_images.py --check`, and creates the versioned
`image-<image>-<version>` GitHub release when it is new. Creating that release
needs a token with repository contents write permission. If the Actions
`GITHUB_TOKEN` cannot create releases (`403 Resource not accessible by
integration`), set a `GH_RELEASE_TOKEN` repository secret to a PAT with `repo`
(contents write) access; the workflow uses it when present, falls back to the
Actions token, and the release can always be created manually with `gh release
create` from the recorded tag/assets.

