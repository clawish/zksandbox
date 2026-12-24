# F-53 — optional wall-clock timeout for host run/prove (config + flag)

**Status:** OPEN (owner suggestion 2026-12-25, e.g. 120s). **Type:** CLI host
guard; no proof/receipt/wire/guest-semantics change.

## Idea

`run`/`prove` can otherwise grind indefinitely on a huge trace or pathological
memory thrash (e.g. default gc T=8,388,608 on an 8 GB box). Add a host wall-clock
timeout so a user/automation can cap how long a host process runs.

## Proposed semantics

- Host config entry, e.g. `[run] timeout = "120s"` (or `timeout_s`), plus
  `--timeout <seconds|0>` per-command override; `0`/absent = no timeout.
  Document in `examples`/`docs/cli.md`, `zks init` template, `zks doctor`
  effective value. **Default recommendation: off (0) or generous (300s), not
  120s**, because documented A=24 batch proof is 141s in-memory / 228s with
  512 MiB pool; a 120s default would break valid workloads. Users who want a
  120s guard can set it.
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

- Exact config section/key name (`[run] timeout` vs `[host] timeout_s`) and
  default value; whether compile/prerun also respected (prerun = yes, it can
  loop too).
