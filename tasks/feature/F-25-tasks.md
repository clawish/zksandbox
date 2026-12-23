# F-25 — host memory manager (0.2.0; production hardening of P-03)

**Status:** open — 0.2.0. **Type:** feature. Owner direction 2026-12-23: add the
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
- `engine/crates/zks-prover/src/memtrace.rs`; `engine/crates/zks/src/main.rs`
  (`--max-memory-bytes`, `zks doctor`)

## Deliverables (slices; one commit each, pushed to origin/develop)

- [ ] **F-25a — manager allocator/pool.** Host/global allocator: allocations above
      a size threshold become file-backed RAM+disk scratch; small ones stay on the
      heap; configurable scratch directory and capacity; unlink/munmap on release;
      enabled by host config (default off/unchanged).
- [ ] **F-25b — budget + failure semantics.** Connect to `prover.max_memory_bytes`
      admission and `zks doctor`: report pool/scratch headroom; if the pool is
      full, refuse cleanly (out-of-model host failure, empty proof/instance, no
      receipt) instead of OOM-killing. No guest status/receipt field.
- [ ] **F-25c — measurement + docs.** Re-run A=24 echo and credit-transfer under
      cgroup caps (450–475 MiB), verify proofs byte-identical + `zks verify` OK,
      record peak RSS/wall/scratch size; update P-03 note, docs and TASKS/PLAN.

## Constraints

- Host-side only; no client placement API (`SpillVec`-style types are out); no
  receipt/claim change; **prover scratch** is the store, the manager is the layer.
- P-03 probe stays under `probes/` as the report; production manager has tests.
- No A=28 proof on a constrained host.

## Acceptance

Default (manager off) behavior byte-identical; manager on at A=24/T=262,144 under a
≤475 MiB cgroup cap proves a byte-identical proof, `zks verify` OK, cap respected,
scratch released, and configuration is documented.
