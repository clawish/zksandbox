# F-53 — optional wall-clock timeout for host run/prove (config + flag)

**Status:** DONE 2026-12-30 (owner ruling 2026-12-25: default **300s**). **Type:** CLI host
guard; no proof/receipt/wire/guest-semantics change.

## Implementation evidence (2026-12-30)

- `engine/crates/zks/src/config.rs`: `[run] timeout` in the dependency-free
  config parser (`parse_duration_seconds`: decimal seconds or `s`/`m`/`h`
  suffix; `0`/`0s` disables), `DEFAULT_RUN_TIMEOUT_SECS = 300`, precedence
  `--timeout` > config file > default; `zks init` template includes `[run]`.
- `engine/crates/zks/src/main.rs`: `--timeout <duration|0>` on `run`, `prove`,
  `prerun`, `doctor`; `zks doctor` prints the effective timeout and source;
  allocation-free `Watchdog` thread writes the exact out-of-model message to
  fd 2 and `_exit(124)`; armed only around in-process execution/proving
  (never compile-on-demand child processes or verification), disarmed before
  in-process `zks verify` or output writing. `libc = "=0.2.191"` in `zks`.
- Paged scratch backing files are unlinked at open (`zks-paged`), so forceful
  `_exit` leaves no scratch files, proof, instance or receipt behind.
- `engine/crates/zks/tests/cli.rs`: 3 new tests (17/17 in `--test cli`):
  `f53_timeout_aborts_run_prove_prerun_without_outputs_and_clean_scratch`
  (exit 124, exact message, no outputs, clean scratch for all three commands),
  `f53_timeout_precedence_zero_disables_and_doctor` (default/user/project/
  `--config`/`--timeout` precedence, `0` disables, init template, malformed
  durations, functional CLI-over-config behavior), and
  `f53_normal_timeout_keeps_pinned_proof_and_verify_unaffected` (echo pinned
  proof `f02980aa…` byte-identical under `--timeout 300s` and `--timeout 0`,
  `zks verify OK`, `zks verify` rejects `--timeout`, `zks run` derives receipt).
- Gates: CLI 14/14 + 3 new = 17/17 (debug and release), unit config duration
  tests, vector 102/102, GC gate PASS, V-05 11/11; `--timeout 300s` proves
  byte-identical pinned echo `f02980aa…` (247,342 B), CT `0e70358d…fe9985`
  (467,670 B) and batch `6dab3860…38ea` (569,414 B) with standalone
  `zks verify OK` (bundle vk for CT/batch); `verifier.wasm 3e1f19c3…`
  unchanged. F-48e.7 remains OPEN separately.

## Idea

`run`/`prove` can otherwise grind indefinitely on a huge trace or pathological
memory thrash (e.g. default gc T=8,388,608 on an 8 GB box). Add a host wall-clock
timeout so a user/automation can cap how long a host process runs.

## Proposed semantics

- Host config entry `[run] timeout = "300s"` (default **300s**; `0` disables),
  plus `--timeout <duration|0>` per-command override on `run`/`prove`/`prerun`.
  Document in `examples`/`docs/cli.md`, `zks init` template, `zks doctor`
  effective value. Precedence: `--timeout` > config file > default 300s.
  (Owner ruling 2026-12-25: default 300s; documented A=24 batch proof is
  141s in-memory / 228s at 512 MiB, so 300s default is deliberate.)
- Applies to the host run/prove process (execution + proving); on expiry the
  host stops the computation as an **out-of-model host failure**:
  `error: host run timed out after <n>s; no proof and no receipt produced`
  (no guest status, no `memory_used`, no forged status). Do not emit/leave a
  partial proof/instance path; exit nonzero (e.g. 124). Clean scratch files.
- Where to check: watchdog thread/timer that can interrupt/exit the process
  safely (or periodic checks in prover loops); must not change successful
  proofs/T/receipts or placement determinism. `--max-t` remains the
  deterministic cost cap; timeout is a host-side wall guard only.
- `zks doctor` / diagnosis must not be affected; `zks verify` no timeout.
- Tests: forced tiny timeout aborts with clear message and no proof/receipt;
  normal timeout completes and yields byte-identical proof; precedence
  config < CLI flag; 0 disables; doctor shows effective value. Update
  spec §4.4/config notes + docs/cli.md + tests.

## Settled design points

- Config key `[run] timeout`; default 300s; applies to `prerun` too (it executes/traces).
- Watchdog is armed around in-process execution/proving only, so compile-on-demand
  subprocesses are never orphaned and `zks verify` is never killed.
