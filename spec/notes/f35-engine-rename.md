# F-35 — rename top-level `backend/` workspace to `engine/`

**Status:** DONE 2026-12-21. Repository layout/active-path rename only; no
protocol, wire, circuit/layout, receipt-v2, image-ID, proof/verify or
`backend.id` change.

## What moved

- `backend/` → `engine/` (`git mv`): the vendored Rust proof-engine workspace
  `zks-*` and host CLI `zks`, including `crates/`, `guest/`, `reference/`,
  `docs/spec/` (historical protocol notes, untouched), `papers/`, `PROVENANCE.md`
  and licence files. `drafts/` stays at the repository root; no root `src/` was
  introduced.
- Active path references updated:
  - CI (`.github/workflows/ci.yml`): working directories → `engine` and the
    two `Build backend release zks CLI` step names → `Build engine release zks CLI`.
  - Verifier: `verifier/build.sh` stages `$STAGE/engine` and copies
    `$REPO/engine/{Cargo.toml,Cargo.lock,crates}`; `verifier/Cargo.toml`,
    `dep-check.mjs`, `v01-e2e.mjs`, `fixtures/gen_fixtures.py` use `engine/`.
  - Compiler: `compiler/crates/zkvm-backend/Cargo.toml`/README path to
    `engine/crates/zks-sdk`; bridge tests use `ZKS_ENGINE_DIR`/`engine_dir` and
    fallback `../../../engine`; runtime hello scripts/README and
    `compiler/tools/v05-image-repro.mjs` point at `engine/`.
  - Images: all `images/*/build.sh` use `$ROOT/engine/guest/...` and
    `$ROOT/engine/target/release/zks`; image tests/READMEs updated.
  - Examples/docs/root: `examples/README.md`, `examples/generate.sh`,
    root `README.md` (`engine/` row + `drafts/` row, quickstart/provenance/licence
    links), `docs/README.md`, `docs/cli.md`, `docs/overview.md`.
  - Tasks: `tasks/feature/F-34-tasks.md` and `tasks/PLAN.md` active path
    updated; this task brief and `TASKS.md` F-35 row added.
  - `.gitignore` ignores `engine/target/`.
- `compiler/tools/__pycache__/vector-oracle.cpython-312.pyc` (tracked bytecode)
  restored with `git checkout --`; no real change.

## Explicitly unchanged

- Protocol identifiers and schema fields: `backend.id`, receipt/manifest
  `backend` fields/`backend.*` keys, `zkvm-backend` crate and test names,
  wire magics/domains and pinned image/proof hashes.
- Historical `spec/notes/`, `probes/`, `engine/docs/spec/`, historical
  changelog rows, licence/provenance text, and ordinary prose uses such as
  "proving backend". No broad word replacement was performed.

## Verifier wasm rebuild

`bash verifier/build.sh` rebuilt the deterministic verifier wasm from the
renamed staging tree (`/tmp/zksandbox-verifier-canonical-src/engine/crates/...`):
bytes changed (crate path metadata under `/zkroot/engine/...`), new artifact
**756,004 B**, sha256
`3e1f19c39e9ac46a062717cf55c58edb242bca53670e86077a32f18b0ebb54a3`
(previous was 756,036 B / `e25b7744…`). `verifier/README.md` pin refreshed;
historical notes retain their historical hashes. No prover/verifier semantics
changed.

## Verification

All commands run sequentially with `CARGO_BUILD_JOBS=1` on the 7.6 GiB no-swap host.

- Engine: `cargo test --workspace --release -- --test-threads=1` in `engine/`
  (fresh target after the directory move): **PASS**, 68 `test result: ok` groups,
  0 failures. (An initial run against the moved `engine/target` reused stale
  absolute build paths under `backend/`; removing `engine/target` and rebuilding
  fixed that. No source change was needed.)
- Compiler: `cargo test --workspace -- --test-threads=1` in `compiler/`:
  **PASS**, 62 `test result: ok` groups, 0 failures.
- `node compiler/tools/vector-runner.mjs`: **PASS 102/102** (78 runtime,
  24 explicit gaps), all seven classes gap-free.
- Extension gates (sequentially):
  - `F14 MAP-SET PASS: conformance=8 oracle=4 reject=5 activation=ok v1_corpus=unchanged`
  - `F15 BIGINT PASS: conformance=8 oracle_calls=119 rust_diff=ok reject=9 activation=ok v1_corpus=unchanged`
  - `F17 LIBM PASS: conformance=7 oracle_calls=74 rust_diff=ok reject=11 activation=ok v1_corpus=unchanged`
  - `F18 NUMBER-FORMATS PASS: conformance=18 oracle_calls=146 rust_diff=ok reject=9 activation=ok v1_corpus=unchanged`
  - `F20 JSON-NUMBER PASS: vectors=5 oracle=5 fastpath=ok outbound_const=504B dynamic_helper=ok runtime_exact=ok v1_corpus=unchanged`
- `verifier/build.sh` rebuilt `verifier/verifier.wasm`: **756,004 B**, sha256
  `3e1f19c39e9ac46a062717cf55c58edb242bca53670e86077a32f18b0ebb54a3`
  (changed from `e25b7744…` / 756,036 B). `verifier/README.md` pin refreshed;
  `verifier/dep-check.mjs` PASS, `verifier/bundle-scan.mjs` PASS (imports=0,
  minimal exports), `verifier/node-test.mjs` PASS 20/20 (VR-B1..B9),
  `verifier/browser-test.mjs` PASS 20/20 (headless Chrome).
- `python3 images/js-v1-a20/test_claim_runtime.py`: PASS (exercises renamed
  image `build.sh` path `$ROOT/engine/...`).
- `node --test compiler/tools/v05-release-gate.test.mjs`: PASS 3/3.
- V-05 release gate on the committed tree: **PASS mandatory 10/10** —
  V-01 live==evidence (A=20 artifact `7a636322…`, proof 192,902 B), V-02 102/102,
  V-03 39/39 + 79/83 + 4 explicit skips, V-04a 2,416 / V-04b 14,968, V-05a PASS,
  V-05b clean rebuild PASS (`image_id=54594194…`/artifact `7a636322…`), F-08
  dependency/scan/Node+browser 20/20 PASS, deterministic verifier build PASS
  (sha256 `3e1f19c39e9ac46a062717cf55c58edb242bca53670e86077a32f18b0ebb54a3`);
  gated/pending F-05b and P-02 sweep remain explicitly uncounted.
