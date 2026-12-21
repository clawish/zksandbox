# F-34 — `zks doctor` + `zks run` startup memory preflight

**Status:** DONE 2026-12-21.

- `zks run` now does a **startup preflight** instead of a post-trace admission check:
  required budget = `--max-memory-bytes <n>` or default **5 GiB**; host available memory
  (`MemAvailable`, constrained by cgroup v2 headroom when present) must be ≥ required or
  `run` exits before compiling/tracing with
  `host memory insufficient: available … < required …; not starting`.
  Default 5 GiB covers the declared A=24 footprint estimates up to T=262,144 (4.90 GB,
  credit-transfer example); the small T=8192 echo estimate is 4.38 GB.
- `zks doctor [--max-memory-bytes <n>]` reports host total/available memory, cgroup
  headroom, budget/default, memory fit, `js-v1` manifest, and compile tools (`node`,
  `clang-20`, `cargo`, `rustc`), with PASS/WARN/FAIL and nonzero exit on blocking failure.
- `run` no longer calls the estimate-based `prove_with_budget`; runtime memory failure is
  left to the host/OS as-is. `prove --max-memory-bytes` keeps its explicit estimate gate.
- Verification: `cargo test --release -p zks` (2 unit + 4 CLI tests) passes; manual
  `zks doctor` on this host reports memory fit FAIL (3.7 GiB available < 5 GiB required);
  manual `zks run … --max-memory-bytes 999999999999999` refuses pre-start with no receipt.
