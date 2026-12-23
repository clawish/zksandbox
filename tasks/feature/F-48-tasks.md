# F-48 — host memory config: ram/scratch budgets, config file, `zks init` (0.2.0)

**Status:** OPEN — 0.2.0, next (owner 2026-12-23 22:26: update spec/docs/tasks
first, then implement). **Type:** host-interface change; no protocol/receipt/
circuit/image-byte/verifier change. Must land before the 0.2.0 release cut.

## Job

Replace the F-25 `ZKS_HOST_MEMORY_*` env-var interface with a host-scoped memory
config that matches the actual model: the host memory manager is always part of
the host, owning one memory block for any client (runtime, prover, ...), and the
host is configured by two budgets:

- `ram` — RAM budget (default **1g**)
- `scratch` — explicit disk scratch budget (default **2g**; `0` = pure RAM)
- `total working capacity = ram + scratch` (not a receipt field; host-only)

The manager does not care which step uses memory; it allocates/release the whole
block. Remove legacy env flags entirely (owner: no users yet, no deprecation
window). Image/language selection (`[image] default`) is 0.3/F-47 — do not add.

## Read first

- `spec/zksandbox.md` §1.2, §4.3, §9.3; `spec/TERMS.md` (host memory manager)
- `spec/notes/f25-host-memory-manager.md`, `spec/notes/f40-tenant-housekeeping.md`,
  `spec/notes/f44-large-example.md`
- `engine/crates/zks-prover/src/hostmem.rs`, `engine/crates/zks/src/main.rs`
  (`--max-memory-bytes`, `zks doctor`, `cmd_run`/`cmd_prove`), `engine/crates/zks-sdk`
- `docs/cli.md`, `README.md` (dynamic memory bullet + performance table),
  `packages/cli/README.md`

## Owner-decided interface (2026-12-23)

```toml
# .zksandbox/config.toml (project)  or  ~/.zksandbox/config.toml (user)
[memory]
ram = "1g"          # default 1g
scratch = "2g"      # default 2g; 0 = pure RAM
# scratch_dir = "~/.zksandbox/tmp"   # default user-level scratch dir; override allowed
```

- Defaults (zero config): `ram=1g`, `scratch=2g`, `scratch_dir=~/.zksandbox/tmp`.
  Low-memory profile is just a config example: `ram=512m`, `scratch=2g` (enough
  for current examples; document as example, not a fixed mode).
- Config resolution: `--config <path>` (explicit) > project
  `.zksandbox/config.toml` (nearest ancestor of cwd) > user
  `~/.zksandbox/config.toml` > defaults. No config file is fine; zero-config
  works silently, no reminder to run init.
- `zks init` creates `.zksandbox/config.toml` with commented defaults
  (optional; `--global` may write `~/.zksandbox/config.toml`); never auto-run.
- Per-run overrides: `--ram <size>`, `--scratch <size>` (also `--config`) on
  run/prove/prerun/doctor (make it a global option if cleaner). Sizes accept
  `k/m/g` (e.g. `1g`, `512m`) and bytes.
- `scratch_dir`: default `~/.zksandbox/tmp`; must be a real disk (not tmpfs)
  with enough free space; check and fail/warn clearly. Scratch files stay
  unlinked at mmap.
- **Remove all `ZKS_HOST_MEMORY_*` env vars** (MANAGER/DIR/THRESHOLD/CAP/STATS)
  from code, docs and tests. Diagnostics: `zks doctor` prints effective `ram`,
  `scratch`, `scratch_dir`, source (flag/file/default), scratch free, pool
  capacity, live/peak; add `--memory-stats` (or equivalent flag) for the exit
  accounting line if tests need it (do not use env vars).
- Manager is always present; `scratch=0` disables spilling (pure RAM, behavior
  byte-identical to manager-off today).

## Deliverables (slices; one commit each, pushed to origin/develop)

- [ ] **F-48a — config parsing + CLI surface.** TOML (or simple key=value if
      dependency-avoiding; record choice in ADR if TOML adds a dep) parser for
      `[memory]`; resolution precedence; size parser; validation; `--config`,
      `--ram`, `--scratch`; `zks init` (+ `--global`) template; zero-config
      defaults; `zks doctor` effective values/source. Tests for precedence,
      malformed files, sizes, init, zero-config.
- [ ] **F-48b — manager always-on + budget accounting.** Initialize the manager
      unconditionally with the resolved budgets; spill file-backed allocations
      when over the RAM budget / use scratch up to `scratch`; scratch=0 disables;
      remove env-var reading entirely; keep proof bytes identical; ensure
      scratch_dir default/override + non-tmpfs check; update unit/CLI tests and
      remove env-var test usage. Update `docs/cli.md` / README / spec from env
      table to config/flags.
- [ ] **F-48c — admission gate reconciliation + evidence.** The current
      conservative estimate gate refuses T=2^20 (estimated ~6.5 GB) under
      `ram=1g+scratch=2g`, although actual peak live ~2.2 GB fits. Reconcile:
      admission must accept workloads that fit the configured `ram+scratch`
      pool (e.g. recalibrate the footprint model/use actual post-F-40 numbers or
      separate the admission estimate from the configured budget), and still
      refuse cleanly when the pool is truly too small; keep no receipt/status.
      Verify on the 8 GB box (or VPS): echo, credit-transfer and
      credit-transfer-batch run under defaults (batch with `1g+2g`), proofs
      byte-identical, `zks verify` OK, scratch empty; record evidence note
      `spec/notes/f48-memory-config.md`; update F-25/F-40/F-44 notes to the new
      interface wording (old env vars only in historical context), TASKS/PLAN.

## Constraints

- No wire/receipt/circuit/image/verifier change; host settings never in the
  receipt. No `zks image` / language-default config (0.3/F-47). Keep zero-config
  working. Don't force `init`/reminders. Don't break custom image builds
  (`OFFICIAL_IMAGE_BUILD` is separate and only for images/*/build.sh).
- Tests: `cargo test --release --offline -p zks-prover`, `-p zks-sdk --test sdk`,
  `-p zks --test cli`, vector runner 102/102, V-05 gate; run heavy proofs on the
  8 GB box / VPS with clang-20 and sleep the box after.

## Acceptance

Zero-config works with `ram=1g scratch=2g`; `--config`/project/user precedence
and `--ram/--scratch` overrides tested; `zks init` template valid; no
`ZKS_HOST_MEMORY_*` references remain; manager always on (`scratch=0` pure RAM);
defaults can prove echo, credit-transfer and the T=2^20 batch (admission passes
for 1g+2g, clean refusal below capacity); `zks doctor` shows effective config +
source; proofs byte-identical/verify OK; docs/spec/TASKS/PLAN updated.
