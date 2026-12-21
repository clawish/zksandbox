# F-35 — rename top-level `backend/` workspace to `engine/`

**Status:** DONE 2026-12-21 — evidence `spec/notes/f35-engine-rename.md`. **Type:** repository layout / active-path
rename only; no protocol/wire/circuit/receipt/image change.

## Scope

Rename the top-level vendored Rust proof-engine workspace `backend/` to
`engine/` and update active references (`engine/` paths, CI working directories
and step names, verifier staging path, compiler/image/example/tool scripts,
`ZKS_ENGINE_DIR` in compiler bridge tests, docs/help/active task paths).
Keep `drafts/` at the repository root; do not introduce a root `src/`.

## Do not touch

Protocol identifiers (`backend.id`, receipt/manifest `backend` fields),
`zkvm-backend` crate/test names, historical `spec/notes/`, `probes/`,
`engine/docs/spec/`, historical changelog rows, licence/provenance text, pinned
image/proof hashes, and ordinary prose uses of "backend"/"proving backend".

## Verification

- `cargo test` in `engine/` and `compiler/`
- `node compiler/tools/vector-runner.mjs` (expect 102/102)
- affected extension gates (`f14`, `f15`, `f17`, `f18`, `f20`)
- `verifier/build.sh` deterministic wasm rebuild; refresh affected pin if bytes change
- V-05 release gate / verifier harnesses as applicable
