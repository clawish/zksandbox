# F-53 — optional wall-clock timeout for host run/prove (config + flag)

**Status:** OPEN (owner ruling 2026-12-25: default **300s**). **Type:** CLI host
guard; no proof/receipt/wire/guest-semantics change.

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

## Open design points

- Exact config key settled as `[run] timeout`; default 300s; applies to
  `prerun` too (it executes/traces).
