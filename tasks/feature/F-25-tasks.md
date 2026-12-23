# F-25 — host memory manager (0.2.0; production hardening of P-03)

**Status:** DONE 2026-12-23 (evidence `spec/notes/f25-host-memory-manager.md`). **Type:** feature. Owner direction 2026-12-23: add the
memory manager; internal prover improvements are a separate task (F-40).

## Job

Replace the P-03 LD_PRELOAD prototype with a production **host memory manager**:
the host supplies prover working memory as one pool over RAM + disk; the prover
allocates/frees ordinary memory (`Vec`) and never observes placement
(`spec/TERMS.md`). No proof, receipt, circuit, manifest or wire change — proofs
MUST remain byte-identical to the in-memory baseline.

## Read first

- `spec/TERMS.md` (**host memory manager**, **prover scratch**)
- `spec/zksandbox.md` §1.2, §4.3, §9.3
- `spec/notes/p03-out-of-core.md`; `probes/p03-mem-manager/`
- `engine/crates/zks-prover/src/memtrace.rs` (the existing `CountingAlloc` global
  allocator and `ZKS_TRACE` markers), `engine/crates/zks-prover/src/prove.rs`
  (phase boundaries/order), `engine/crates/zks-sdk/src/lib.rs` (prove paths),
  `engine/crates/zks/src/main.rs` (`--max-memory-bytes`, `zks doctor`,
  `host_memory_facts`), `compiler/crates/zkvm-receipt/src/prover_budget.rs`
  (admission gate)
- `probes/p03-mem-manager/spill_malloc.c` (proven prototype; note the aligned
  allocation base-pointer fix) and `probes/p03-mem-manager/plain.rs`

## Deliverables (slices; one commit each, pushed to origin/develop)

- [x] **F-25a — manager allocator/pool.** Extend/replace the `CountingAlloc`
      global allocator used by `zks` (keep live/peak counting intact): allocations
      >= a threshold (P-03 used 1 MiB) become file-backed anonymous RAM+disk
      scratch via `ftruncate`+`mmap(MAP_SHARED)` in a host-configured directory;
      small ones stay on the system heap; `dealloc`/`realloc` handle both kinds
      correctly (including the aligned-allocation base-pointer fix from P-03);
      scratch files are unlinked at mmap or on free; **default off** so existing
      behavior is byte-identical. Host config via env (e.g. scratch dir/cap;
      record the exact names in the brief's evidence/ADR). No change to public
      `Vec` code, proof bytes, or receipt. Add unit tests for alloc/free/realloc
      round-trips and that the default path is unchanged.
- [x] **F-25b — budget + failure semantics.** Connect to `prover.max_memory_bytes`
      admission and `zks doctor`: when the manager is active, pool capacity
      (scratch dir free space + `prover.max_memory_bytes`) is reported; if the
      pool is full, refuse cleanly (out-of-model host failure like
      `ProverGateError::OutOfModelHostFailure`: no proof/instance/receipt) instead
      of OOM-killing; `zks doctor` prints effective manager config/headroom and
      keeps the existing PASS/FAIL semantics. No guest status/receipt field.
- [x] **F-25c — measurement + docs.** On the 8 GB box: compile echo +
      credit-transfer bundles, prove with manager **on** under cgroup caps (echo
      ≤475 MiB, ct ≤450 MiB) and with manager **off** baseline; verify proofs
      byte-identical (sha256) + `zks verify` OK; record peak RSS (VmHWM/cgroup
      memory.peak), wall, scratch bytes/peak live; keep cgroup enforcement
      evidence; update `spec/notes/p03-out-of-core.md`, `spec/zksandbox.md` §9.3,
      README/docs and TASKS/PLAN with measured numbers and the agent's follow-up
      notes. Probe numbers to compare: echo 14.84 s/1,996 MiB → 28.33 s/470 MiB;
      ct 41.17 s/2,374 MiB → 64.41 s/448 MiB.

## Constraints

- Host-side only; no client placement API (`SpillVec`-style types are out); no
  receipt/claim change; **prover scratch** is the store, the manager is the layer.
- P-03 probe stays under `probes/` as the report; production manager has tests.
- No A=28 proof on a constrained host.

## Acceptance

Default (manager off) behavior byte-identical; manager on at A=24/T=262,144 under a
≤475 MiB cgroup cap proves a byte-identical proof, `zks verify` OK, cap respected,
scratch released, and configuration is documented.

## Review fix-ups (2026-12-23, reviewer verification at d7cd409)

Independent check on the 8 GB box confirmed the manager works (echo on @475 MiB:
30.41 s / 470.1 MiB, proof `4fb1f9c9…`, verify OK; ct on @450 MiB: 71.31 s /
448.3 MiB, proof `c5bcc3db…`, verify OK; cgroup peak == cap; scratch empty) but
found two defects to fix:

- [ ] **Correct the evidence hashes.** `spec/notes/f25-host-memory-manager.md` and
      the `spec/notes/p03-out-of-core.md` addendum list echo `ebf66424…` and ct
      `9d0871ad…`. Those are not what this build produces: echo is
      `4fb1f9c9c9…` (`4fb1f9c9053b17796649273760294e6024cc0d78c5191c92dc2581f25b13732f`,
      247,406 B — the old `ebf66424…` is the stale committed example proof) and ct
      is `c5bcc3dbf5308dd5850e4a39eb7a5b1930e91e45cf594d7af931ab75172a73f3`
      (473,766 B). Re-derive every hash in the tables from the actual run outputs
      (off and on must match), fix the notes, and don't copy stale example files.
- [ ] **Make `zks doctor` memory-fit manager-aware.** With the manager ON it still
      fails on RAM-only `available < required`; on a constrained host (the point
      of F-25) doctor reports FAIL even when the pool has space. When manager ON,
      the memory-fit check should use the pool (scratch free + budget, bounded by
      cap) or otherwise not fail on RAM availability; keep the manager-OFF
      behavior unchanged.
- [ ] **Deflake the CLI test.** `cargo test --release -p zks --test cli` failed in
      parallel on the 8 GB box (`doctor on: doctor found 1 blocking environment
      issue`) and passed alone, because doctor's RAM-only fit check saw other
      tests' memory. After the doctor fix, make the test pass `--max-memory-bytes`
      or rely on the pool so it does not depend on host free RAM; run the full cli
      test binary (parallel) on an 8 GB box and report the result.
- [ ] Update `spec/notes/f25-host-memory-manager.md` verification section and
      TASKS/PLAN with the corrected hashes and doctor behavior; no wire/proof/
      receipt change.

Stop condition: report if the doctor fix would change the manager-off PASS/FAIL
contract or require a spec change.
