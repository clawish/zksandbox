# F-29 — npm packaging + first `@zksandbox` publish (later)

**Status:** PREPARED 2026-12-22 — F-29a package/workflow/tarball prepared, NOT PUBLISHED (F-29c waits for owner GO via merge/push to `main`; F-29b verifier package later). Owner has created npm org `zksandbox` (scope `@zksandbox`,
public packages) and has an npm token; CI auto-publish on `main` is now the
owner-approved publish path (ruling 2026-12-21(m)). Prepare + dry-run first;
a manual publish without the workflow is not the default path.
**Type:** feature (packaging/distribution; no protocol, layout, wire,
image-id, backend-id or receipt change).
**Read first:** `README.md`; `tasks/feature/F-28-tasks.md` (binary/engine
rename `om`→`zks`); `tasks/feature/F-26-tasks.md` (RV64IM/c6 image);
`TASKS.md`; `spec/zksandbox.md` §3.4/§3.7 (receipt/verify); `verifier/README.md`;
`images/*/build.sh`; `compiler/` package layout.
**Depends on:** F-26.6 (new c6/RV64IM image + runtime) and F-28 (`zks` binary
and `zks-*` crates) so npm packages ship final names and images.

## Job

Create the first npm packages for standalone zksandbox under the owner's
`@zksandbox` org, starting with the CLI package that provides the `zks`
command. Keep package scope small; the Rust crates stay Rust crates (no npm
package unless a wasm build is explicitly shipped). Do not mix Clawish/claw
branding into package names or metadata.

## Package plan

- **`@zksandbox/cli`** — first package: `bin: { "zks": ... }`; wraps/ships the
  host CLI (`keygen`/`prove`/`verify`/`run`). Decide and document delivery
  mechanism: prebuilt per-platform native binaries (os/cpu optional deps or
  download script) or wasm build if available; no silent network fallback at
  run time; version pin matches protocol/image version.
- **`@zksandbox/verifier`** *(later; may be its own slice)* — lightweight
  receipt verifier (`verifier/verifier.wasm` + JS wrapper; browser/node).
- **`@zksandbox/sdk`** *(later only if needed)* — JS/TS client for
  compile/run/prove/verify/receipt handling.
- optional unscoped **`zksandbox`** umbrella/meta package is NOT required;
  prefer org scope for all packages. Never use bare `zks` (taken on npm).

## Slices

- **F-29a — package skeleton + local pack.** `packages/cli/`
  with `package.json` (`name: "@zksandbox/cli"`, `version`, `license`, repo,
  `engines`, `files`, `bin: {"zks": ...}`, `publishConfig.access = "public"`,
  `private` not set), wrapper entrypoint, version-source linkage, README.
  `npm pack` / `npm install <tarball>` in a clean temp dir: `zks --help` and
  keygen/prove/verify smoke work. No publish.
- **F-29b — verifier package (optional same arc).** `@zksandbox/verifier`:
  bundle `verifier.wasm`, JS API to verify a receipt (F-08 fixture OK /
  tampered reject), browser+node test, `npm pack` clean install.
- **F-29c — first publish + CI (owner GO required).** Package lives at
  `packages/cli` (`name: @zksandbox/cli`, `publishConfig.access: public`).
  `.github/workflows/publish.yml` publishes on merge/push to `main` via the
  `NPM_TOKEN` repository secret, skipping an already-published version and
  using `--provenance`; keep the template's guard/steps in sync with the
  package build. Verify registry entry, clean-dir `npm i -g @zksandbox/cli` +
  `zks` smoke; record exact versions/tarball hashes and registry evidence in
  `spec/notes/f29-npm-packages.md`; update TASKS/PLAN.

## Gates / constraints

- No protocol/layout/wire/image-id/backend-id change; package versioning does
  not alter image pins or receipt rules.
- Publish only by the owner-approved path: merge/push to `main` triggers
  `.github/workflows/publish.yml` (owner ruling 2026-12-21(m)); do not publish
  from `develop` or manually. No npm token/secret in repo/chats; no `latest`
  tag reuse across incompatible versions. First publish uses the short-lived
  `NPM_TOKEN` secret; the owner then configures Trusted Publishing on the
  package and removes the secret, and the workflow's OIDC branch takes over.
- Package metadata: standalone zksandbox project, MIT license, repo URL,
  provenance/lineage only in NOTICE; no Clawish branding.
- Verify tarball contents (`npm pack --dry-run` / unpack): only intended
  files, no target/, probes, credentials or test fixtures bloat.

## Agent execution brief (2026-12-22)

Work in `~/zksandbox` on `develop` (base `55a47f7`). Implement F-29 so `@zksandbox/cli`
is real and `.github/workflows/publish.yml` can succeed. **Do not merge to `main` or
publish; commit on `develop` only.**

1. **Package skeleton** — `packages/cli/package.json` for `@zksandbox/cli`: `bin: { "zks": ... }`,
   MIT, public publish config, first-release version, repo URL, `engines`, `files`,
   `publishConfig.access = "public"`, no Clawish branding. Add `packages/cli/README.md`.
2. **Delivery design** — decide and document how the package ships a working CLI:
   bundled prebuilt binary + required assets in the package, or per-platform optional
   packages. No silent network download at run time; don't require Rust/cargo for normal
   CLI use. Today `zks compile`/`run` calls `find_repo_root()` and needs `images/`,
   `compiler/tools/`, Node, clang-20 — determine what ships, how the package locates its
   root (`ZKS_ROOT`/package-relative), and what external tools remain required (document
   them plainly). After `npm pack` + clean-dir install, `zks --help`, `zks verify`, and
   running a `.zks` bundle must work without a repo checkout; `zks compile` must work as
   far as the packaged assets allow (state any remaining tool requirement).
3. **Publish workflow** — update `.github/workflows/publish.yml` only as needed to
   produce the package contents (e.g. build the `zks` binary before pack/publish). Keep
   the owner path: push/merge to `main`, skip already-published version, `NPM_TOKEN`
   secret + `--provenance --access public`. Don't touch the secret.
4. **Gates** — `npm --prefix packages/cli pack --dry-run` (only intended files; no
   `target/`, probes, credentials, fixture bloat); `npm pack` then install the tarball in
   a clean temp dir and smoke `zks --help` + `verify`/bundle-run from outside the repo;
   check `zks compile` path as far as possible.
5. **Bookkeeping** — `spec/notes/f29-npm-packages.md`, `TASKS.md` F-29 row (prepared,
   not published), commit on `develop`. No protocol/layout/wire/image-id/`backend.id`/
   receipt changes; no `main` merge; no npm publish.
