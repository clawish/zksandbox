# F-29 — npm packaging + first `@zksandbox` publish (later)

**Status:** OPEN — owner has created npm org `zksandbox` (scope `@zksandbox`,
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
