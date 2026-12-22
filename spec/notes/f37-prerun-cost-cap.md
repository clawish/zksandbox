# F-37 — split `zks prerun` from `zks run`; add `run --max-t`

**Status:** DONE 2026-12-22 (owner ruling 2026-12-22(s); brief `tasks/feature/F-37-tasks.md`).
**Type:** CLI feature only; no protocol, receipt, image, circuit, layout, manifest, or
`backend.id` change. No guest meter was added.

## Implemented

- **F-37a (`69315bb`)** — added `zks prerun <bundle.zks | script.js>` and removed
  `run --no-prove`/`-n`.
  - SDK `zks_sdk::execute_traced` returns `(output, exit_code, T)` straight from the real
    trace path (`zks_prover::execute`), so `T` is the exact padded trace length, not an
    estimate. Existing `execute`/`prove` signatures remain unchanged.
  - `prerun` shares the same one-source, suffix/magic, bundle validation, bound-region,
    input (`--input` text / `--input-file` raw bytes), seed (`--seed-hex`) and script
    compile-on-demand (`--image`) path as `run`/`prove`. It executes/traces locally, calls
    no prover and writes no proof or receipt. Output starts with
    `PRERUN / NO PROOF — executed locally; no proof, seal, or receipt produced`, then
    `source`, `image_id`, `status`, `exit_code`, `T`, `output_len`, `output` hex.
  - `prerun` rejects `--max-memory-bytes`, `--max-t`, and `--out` as usage errors and touches
    no file. `run --no-prove`/`-n` is now a usage error pointing at `prerun`.
- **F-37b (`944fb32`)** — added `zks run --max-t <n>`.
  - Positive-integer option (`0`, negative, non-numeric are usage errors).
  - SDK `zks_sdk::prove_with_max_t` executes/traces once, then compares public padded `T`
    with the cap before proving. If `T > n` it returns `SdkError::CostCap { t, max_t }`
    displayed as `padded trace length T=<v> exceeds --max-t=<n>; not proving`; the CLI exits
    nonzero with that exact message prefixed by `error:` and leaves no proof, receipt, or
    `--out` file (the receipt is only written after prove + verify). If `T <= n` it proves
    normally.
  - `run --max-memory-bytes` startup preflight, `zks prove` behavior, raw escape-hatch
    verbs, receipt v2 fields, proof format, and image manifests are unchanged.
- **F-37c** — help/docs/sweep/package smoke:
  - `zks --help`, `prerun --help`, `run --help` document the split and `--max-t`.
  - Active docs updated (`spec/zksandbox.md` §4.4/changelog from `b82d0ec`; `docs/cli.md`,
    `docs/overview.md`, `docs/README.md`, `README.md`, `examples/README.md`,
    `packages/cli/README.md`, plus active `engine/README.md` and CI step naming).
  - `packages/cli/scripts/verify-package.sh` smoke now runs packaged `zks prerun` on the
    compiled bundle, checking the `PRERUN / NO PROOF` banner, `T:` line, and output bytes.
  - Historical notes/task briefs are left unchanged for past rulings.

## Tests and evidence

- SDK unit tests (`engine/crates/zks-sdk/tests/sdk.rs`):
  - `execute_traced_reports_padded_t` — fib test profile: `T=64`, same output as `prove`,
    `T` equals the proving instance's `T`.
  - `prove_with_max_t_refuses_above_t_and_proves_at_cap` — cap 63 refuses with
    `SdkError::CostCap { t: 64, max_t: 63 }`; cap 64 proves and verifies.
  - Release run: `cargo test --locked --release -p zks-sdk --test sdk` → 7 passed.
  - Debug run of new trace test → passed.
- CLI integration tests (`engine/crates/zks/tests/cli.rs`):
  - `prerun` on compiled `string-ascii-hello` bundle: banner, source, image_id, status OK,
    exit_code 0, `T: 8192` (power of two), output_len 5, output `68656c6c6f`; no proof or
    receipt fields; compile-on-demand script source also works.
  - `run --no-prove` and `run -n` rejected as usage errors mentioning `prerun`; no receipt.
  - `prerun --out`, `prerun --max-t`, `prerun --max-memory-bytes` rejected; no receipt file.
  - `run --max-t 0/abc/-1` rejected as usage errors; no receipt.
  - `run --max-t 8191` on `T=8192`: nonzero with
    `error: padded trace length T=8192 exceeds --max-t=8191; not proving`, no `--out` file.
  - `run --max-t 8192`: succeeds, proves/verifies, prints `T: 8192`, `verify: OK`, and writes
    the canonical v2 `--out` receipt.
  - Release run: `cargo test --locked --release -p zks --bin zks` → 2 passed;
    `cargo test --locked --release -p zks --test cli` → 4 passed. Debug CLI run also 4 passed.
- Package smoke: `CARGO_BUILD_JOBS=1 npm --prefix packages/cli run verify-package` → PASS
  (`zks --help OK; verify OK; packaged zks compile OK; bundle prerun OK`). Tarball:
  `zksandbox-cli-0.1.0.tgz`, 212 files, 2.6 MB packed / 9.3 MB unpacked, sha256
  `a3c1e58505603122d2eae5b2f44da8da06c0a38b57bf02f0a7c34428a3231c7a`, shasum
  `dc6577a11264965825ee5374b19bc73be412274e`. No npm publish, registry write, `main` merge,
  or tag was made; generated `packages/cli/{assets,vendor}` remain ignored/untracked.

Scope note: no compiler, image, verifier, circuit, receipt, or protocol code changed, so
the full workspace/vector/release-gate suites were not rerun; targeted SDK + CLI release
tests and the packaged CLI smoke cover this CLI-only task.
