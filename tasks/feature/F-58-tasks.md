# F-58 — Spartan prover optimization (implementation-only)

**Status:** OPEN backlog 2026-12-26 (owner, after P-13 report / prioritization).
**Type:** prover performance/implementation; **no proof, transcript, receipt,
T, relation set, keygen/vk, image, wire or verifier change.**
Working note: `spec/notes/prover-speed-levers-2026-12-26.md` "Spartan specifics";
probe: `tasks/probe/P-13-tasks.md`; engine spec note:
`engine/docs/spec/06-spartan.md` implementation note.

## Context

Spartan is the remaining CPU-heavy prover phase after sparse RAM Twist (P-12 /
F-55) and PCS optimization (F-57). F-48e.4 paged `w` cut RSS but introduced a
~1.5–1.7× wall regression from repeated `packed_words()` row loads. Proof
hashes must stay byte-identical (`0e70358d…fe9985` CT, `6dab3860…38ea` batch)
and `zks verify`/`zks run` pass; no verifier-shared line shifts.

## Planned slices (order confirmed by P-13)

1. **Paged-w read path recovery (highest priority, small):** per-thread
   last-row cache (same row id + buffer skips `load_range`), bounded row-slab
   loading (contiguous rows sequentially; evaluate all relations/round
   contributions per slab), fused row scan across relations; chunk reads before
   parallel field eval; deterministic reduction order. Remove the 1.5–1.7× wall
   regression while keeping `active_tables()`/release behavior and proof bytes.
2. **Relation-specialized evaluators (from P-13 ranking):** for each hot
   relation, replace generic sparse loops where the fixed CPU structure allows:
   u64 bit-sliced GF(2) evaluation, byte-LUT K linear combinations, skip
   zero rows/columns and no-op entries, merge duplicate rows, compile
   structured templates (shift/mux/address selects) to direct bit/byte
   selection. Must compute identical values/messages, not merely equivalent
   claims.
3. **Setup/caching & allocation reuse:** compute relation structure once per
   proof; cache `eq_inst`/eq chunks/LUTs; reuse thread-local accumulators;
   remove `Vec<Vec<_>>` churn; hoist invariant work out of rounds/relations
   where protocol order permits.
4. **Parallelism/chunking + field math (coordinate F-56):** contiguous chunk
   parallelism with tuned sizes and thread scaling; keep proof hashes equal
   across `RAYON_NUM_THREADS`; apply byte-LUT/limb/SIMD field hot-loop wins
   only after measurement, sharing F-56 rules.

## Constraints

- Prover-only. Protocol/relations/transcript/keygen/vk/proof format fixed.
  Do not drop/merge/rewrite relations or change proof bytes; do not batch
  sumchecks in a way that changes transcript messages.
- Verifier-shared crates (`zks-spartan`, `zks-circuit`, etc.): new
  prover-only code must be `#[cfg(feature = "prover")]`/appended after existing
  bodies so `verifier.wasm` sha256 `3e1f19c39e9ac46a062717cf55c58edb242bca53670e86077a32f18b0ebb54a3`
  stays unchanged; `cargo check -p zks-verifier` + hash check each slice.
- No default-path env switches; feature-gate prototypes until verified; fall
  back to dense/current path for A<24/no plan/test-disable.
- Memory: stay within F-48e paging model; don't reintroduce a flat `w`/`g`.

## Acceptance per slice

- Same-box before/after timing (echo/CT/batch; wall, p50/p95 if feasible,
  peak RSS) with host stated; `f48e3-paging-gate.mjs` PASS and residual
  allowance not regressed; recover wall toward pre-paged-`w` baseline first.
- Proof hashes byte-identical (CT/batch/echo), `zks run` verify OK, vector
  102/102, V-05 mandatory gates, verifier hash unchanged; thread-scale hashes
  identical; relevant `cargo test` suites + CI all green.
- Update spec/notes/changelog/tasks with measured numbers and honest limits.
