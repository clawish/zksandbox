# F-37 — split `zks prerun` from `zks run`; add `run --max-t`

**Status:** DONE 2026-12-22 — owner ruling 2026-12-22(s); evidence `spec/notes/f37-prerun-cost-cap.md`. **Type:** CLI feature; no protocol, receipt, image, circuit, or manifest change.
**Read first:** `spec/zksandbox.md` §4.4, §4.3; `tasks/feature/F-31-tasks.md`; `tasks/feature/F-34-tasks.md`; `docs/cli.md`; `packages/cli/README.md`.

## Owner ruling (2026-12-22)

Cost is known only after execution/tracing. Split the two operations instead of hiding one behind `--no-prove`:

- **`zks prerun <bundle.zks | script.js>`** — the real local execution/trace before proof. Same source/input/seed/image rules as `run`; prints result/status/exit and the exact padded **`T`**; no proof, seal, or receipt; explicitly labeled `PRERUN / NO PROOF`. It is the cost-preview path (like simulating/estimating a transaction), not an estimate — the script actually runs. It does not take `--max-memory-bytes`, `--max-t`, or `--out`.
- **`zks run`** — full product path: execute → prove → verify → receipt. **Remove `--no-prove`/`-n`** (use `prerun` instead). Add **`--max-t <n>`**: after tracing, if padded `T > n`, refuse before proving with a clear error and no proof/receipt; otherwise prove as usual. Host-side cost cap; no guest meter, no receipt/format change.
- Default `run` startup host-memory preflight (`--max-memory-bytes`, default 5 GiB) stays unchanged and applies to `run` only.

## Slices

- **F-37a — `prerun` command + remove `--no-prove`.** Implement `zks prerun` for bundle/script with `--input`/`--input-file`/`--seed-hex`/`--image`, execute/trace locally, print `source`, `image_id`, `status`, `exit_code`, **`T`**, `output_len`, `output` hex and banner `PRERUN / NO PROOF — executed locally; no proof, seal, or receipt produced`. Remove `--no-prove`/`-n` from `run` (now a usage error; `--out`/`--max-t`/`--max-memory-bytes` rejected with `prerun`). No prover call, no receipt file. Expose padded `T` from the trace path if the backend does not already surface it to the CLI.
- **F-37b — `run --max-t <n>`.** Positive-integer option (usage error if invalid). After tracing and before proving, compare public padded `T` with `n`; if `T > n`, exit non-zero with a clear `error: padded trace length T=<v> exceeds --max-t=<n>; not proving` (no proof, no receipt, no `--out` file). If `T <= n`, continue prove/verify/receipt normally. Must not change `--max-memory-bytes` startup preflight, `prove` behavior, or any wire/receipt field.
- **F-37c — help/docs/tests/package.** Update `zks --help`, `prerun --help`, `run --help`; update active docs (`docs/cli.md`, `docs/overview.md`, `docs/README.md`, `README.md`, `packages/cli/README.md`, `examples/README.md`) and `packages/cli/scripts/verify-package.sh` smoke to use `prerun`; add CLI integration tests for prerun output (includes `T`), `run --no-prove` rejection, `prerun --out/--max-t/--max-memory-bytes` rejection, `run --max-t` refusal above cap (no receipt/out file) and success at/above actual `T`; update `spec/notes/f29`/`f31` historical notes only if needed for package smoke? No — leave historical notes; add `spec/notes/f37-prerun-cost-cap.md` and tick `TASKS.md`/`PLAN.md` with evidence.

## Constraints

- No change to receipt v2 fields, bound region, proof format, circuit/layout, image manifests, or existing raw escape-hatch verbs.
- `prerun` must not produce a proof or a fake receipt; `run --max-t` refusal must not leave a proof/receipt file behind.
- Keep one-source and suffix/magic validation shared between `prerun`, `run`, and `prove`.
- One slice → one commit → push `origin/develop`; tick `TASKS.md` with evidence.
