# F-07 — vector runner task split

Date: 2026-12-19. **STATUS: DONE (2026-12-19)** — F-07a/F-07b/F-07c all
green: runner `compiler/tools/vector-runner.mjs`, CI `vectors` job, and 9
negative/fixture tests in `compiler/crates/zkvm-subset/tests/vector_runner.rs`.
Current strict corpus result: **102/102 pass, exit 0**. Goal: one deterministic command executes all seven vector classes
and gates CI. The verified adapter (`compiler/tools/vector-adapter.mjs`) is the execution
engine; the runner wraps it and must not weaken checks.

## F-07a — runner CLI + acceptance behavior (DONE)
- Single entrypoint (prefer `zksandbox vectors` if CLI wiring is ready; otherwise a
  checked-in wrapper invoking the adapter) runs all classes: float-edge, string, control,
  slot, reject, determinism, limits.
- Default/strict mode has **no gap allowance**: every non-reject case asserts both
  `expected_output_hash` and `expected_status`; caught-fault cases assert output; reject
  cases assert exact rule ID + location; all seven classes must total >0.
- Deterministic ordering, no network, explicit failure report per case (name, class,
  expected/got hash or status or rule/location), class summary lines, exit 0 only when all
  pass. Optional `--class <name>` filter for local dev, but full default is required.
- Optional `--compile-only` explicitly labelled non-acceptance (must never be treated as
  full pass).
- **Acceptance:** command run in repo over current corpus yields 102/102 pass, exit 0;
  intentional wrong-hash/status fixtures produce non-zero with clear failure.

## F-07b — CI job + standalone docs (DONE)
- Add GitHub Actions job (pin Node per `compiler/tool-versions.json`) running the same
  runner command on PRs/push; install any required host tools or fail clearly when full
  mode prerequisites are absent. Keep standalone local instructions in
  `vectors/README.md` / tasks/PLAN.md.
- **Acceptance:** CI job green on current corpus; local command documented and reproduce
  same result.

## F-07c — runner negative tests + docs (DONE)
- Tests via temp fixtures: wrong expected hash, wrong status, missing/malformed
  `case.json`, reject wrong rule ID/location, missing class, empty class, adapter gap
  exit non-zero.
- Update `TASKS.md`, `tasks/feature/F-RT-tasks.md` (mark RT-6b consumed), `vectors/README.md`.
- **Acceptance:** runner test suite green; F-07 can be marked done only after F-07a+b+c.
