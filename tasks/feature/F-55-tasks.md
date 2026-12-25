# F-55 — sparse Twist address-round production migration (P-12 GO)

**Status:** OPEN (owner 2026-12-26, after P-12 `GO`). **Order:** after F-48e.5
hard-cap close, before F-53/F-54 release cut (or owner reschedule). **Type:**
prover optimization; no proof, receipt, wire, image, verifier or guest
`run_memory_limit` change.

Probe/report: [`../../spec/notes/p12-sparse-twist.md`](../../spec/notes/p12-sparse-twist.md);
probe code: [`../../probes/p12-sparse-twist/`](../../probes/p12-sparse-twist/);
feature-gated implementation: `engine/crates/zks-memcheck/src/twist_sparse.rs`.

## Job

1. Promote P-12 sparse address-round evaluation into the production prover:
   - enable sparse for `a >= 24` (A=24 RAM Twist); keep small profiles
     (register Twist a=6) on the dense/in-memory path;
   - add a **density guard**: track active pairs vs dense `half`; fall back to
     the existing dense/paged Twist path when sparse bookkeeping would not beat
     the dense scan (high-touch guests / uniform dense `M_0`). The fallback must
     be tested and preserve proof bytes exactly;
   - no plain env kill switch in release builds; if an A/B test switch is kept,
     compile it only under the non-default `test-policy-switch` feature like
     F-48e.3.
2. Seed initial sparse `vtab` directly from the sparse `m0` entries (the
   `BTreeMap` path in `prove.rs`; keep a chunked fallback for raw-ELF callers)
   instead of streaming all 2^24 `M_0` words — setup was the largest sparse
   address-round cost (~0.17–0.28 s). Keep merge override semantics exact.
3. Optimize sparse bookkeeping before benchmarks: replace per-round
   `binary_search` lookup with linear merge / cached pair index, avoid per-round
   allocations, parallelize active-pair evaluation with deterministic field sum;
   profile the remaining `ram twist` time (cycle rounds vs Val/fin/virt/onehot/
   WriteLog) rather than assuming cycle rounds are the only remainder.
4. Decide with F-48e results whether dense/paged `hist`/`vtab` tables and the
   128 MiB pinned/sorted `m0_list` path can be dropped from the sparse default
   (fallback still needs a bounded path). Update admission/doctor/spec memory
   partition only with measurements; do not weaken the F-48e hard-cap contract.
   Re-run the F-48e.5 box A/B if production peak RSS/memory changes after sparse
   migration.
5. Verify: byte-identical proofs (CT `0e70358d…fe9985` 467,670 B; batch
   `6dab3860…38ea` 569,414 B; echo baseline) + `zks verify`/`zks run`; unit tests
   for sparse fold/end-to-end, dense/uniform fallback, all-zero hist, mixed
   cases, repeated proofs; vector 102/102, GC gate, V-05 11/11, verifier wasm
   `3e1f19c3…` unchanged; box 8 GB p50/p95 wall/RSS on echo/CT/batch; update
   spec/changelog, notes, docs, TASKS/PLAN. Report honest limits (density worst
   case, in-memory RSS variance).

## Constraints

- No proof/receipt/T/image/wire/verifier change; default build must stay
  deterministic and gate-green.
- Keep `p12-sparse-twist` probe module/gates intact until migration is verified;
  don't leave a production env switch that silently disables the policy.
- Do not start this task before F-48e.5 hard-cap close unless owner reschedules.
