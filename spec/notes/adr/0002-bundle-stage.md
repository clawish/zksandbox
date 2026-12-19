# ADR 0002 — Stage-1 bundle stage: pinned esbuild

Date: 2026-12-17. Status: accepted.

## Decision

Stage 1 (bundle & prune) uses **esbuild 0.28.2** under the pinned Node runtime
(`26.12.1`, recorded in `compiler/tool-versions.json`), installed only with
`npm ci` from `compiler/tools/bundler/package-lock.json`. The defined Rust
in-crate fallback (parser + emitter) is **not** invoked; it remains the fallback
if the pinned bundler fails the two-runner byte-identity test.

The bundle wrapper normalizes output deterministically:
- `--bundle --format=esm --platform=neutral --target=es2022
  --legal-comments=none --sourcemap=false --log-level=warning`
- no source maps, no paths in output, no timestamps/build IDs;
- module order sorted by canonical module ID (the wrapper sorts reachable
  modules into the entry import list before bundling; esbuild's module order
  follows the sorted graph deterministically);
- trailing whitespace normalized; single final newline;
- **semantic `// shape:` annotations are preserved** (canonical `// shape:`
  form) while ordinary comments are stripped. The spec's "no comments" wording was
  clarified 2026-12-17 to mean "no comments except canonical `// shape:`
  annotations": shape annotations are language syntax (`language/js.md` §2.10)
  and must survive to stage 2.

## Why

esbuild is a single pinned binary, fast, and produces deterministic output for
the same inputs/version/platform; it handles ESM bundling and comment stripping
without a Node AST dependency. A Rust in-crate parser+emitter is the defined
alternative but is a project-scale rewrite; we do not take it unless the
two-runner identity test proves the pinned bundler unstable.

## Consequences

- `compiler/tool-versions.json` pins Node + esbuild; CI installs with `npm ci`
  (missing lockfile = hard failure).
- CI runs stage 1 twice on two runners and compares hashes (F-02.3).
- If byte identity fails at this pinned version, F-02.0 is reopened and the
  Rust fallback is selected explicitly — never silently.
- Shape annotations are preserved as semantic directives; other comments are
  stripped per normalization. (Spec §5 wording "no comments" to be clarified.)
