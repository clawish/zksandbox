# F-34 — `zks doctor` + `zks run` startup memory preflight

**Status:** DONE 2026-12-21. **Type:** CLI feature; no proof/circuit/receipt change.
**Owner ruling (2026-12-21):** add a startup host-memory preflight for `zks run` with a
default required budget of ~5 GiB (covers production A=24 footprint up to T=262,144, the
credit-transfer example); add a standalone diagnostic; runtime failure stays as-is.

## Implemented

- `DEFAULT_PROVER_MAX_MEMORY_BYTES = 5 GiB` in `backend/crates/zks`.
- `zks doctor [--max-memory-bytes <n>]`: read-only environment check — prints host total /
  available memory, cgroup memory headroom, required budget + default, memory fit, `js-v1`
  image, and compile tools (`node`, `clang-20`, `cargo`, `rustc`) with PASS/WARN/FAIL;
  exits nonzero if a blocking check fails.
- `zks run` preflight: before compiling/tracing, compares host available memory
  (`MemAvailable`, capped by cgroup headroom) with required budget (`--max-memory-bytes`
  or default 5 GiB). If available < required, refuses to start:
  `error: host memory insufficient: available … < required …; not starting (see zks doctor, free memory, or pass --max-memory-bytes <n>)`.
  `--no-prove` skips the check and still rejects `--max-memory-bytes`.
- No post-trace estimate admission in `run` (runtime memory failure stays host/OS as-is).
  `zks prove --max-memory-bytes` keeps its explicit `(A,T)` estimate gate.
- Spec §4.4 + §1.2 note + changelog (p); `docs/cli.md` run option, preflight and doctor
  sections; `zks --help`, `run --help`, `doctor --help`; CLI tests updated.
