# F-55 — sparse Twist address-round production migration (P-12 GO)

**Status:** DONE 2026-12-30 (owner 2026-12-26; P-12 `GO` migration landed on
`work/f55-sparse-twist` off `origin/develop 403e41b`). **Order:** after
F-48e.6/F-48e hard-cap close, before F-53/F-54 release cut. **Type:**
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
- Sparse address rounds are production code under `prover`; no legacy probe Cargo feature or env switch remains;
  don't leave a production env switch that silently disables the policy.
- Do not start this task before F-48e.5 hard-cap close unless owner reschedules.

## Implementation evidence (2026-12-30)

- **Production policy (`engine/crates/zks-memcheck/src/twist_prover.rs`, `twist_sparse.rs`):** `address_rounds_dispatch` promotes P-12 sparse address rounds for `a >= 24` (A=24 RAM Twist) on both paged and dense callers; small profiles (register Twist a=6) stay on the dense/in-memory path. The density guard requires `round0 active_pairs * 8 <= half` (≤ 1/8 of dense pairs) and sparse `vtab` support `<= 1,048,576` nonzero `M_0~` entries; otherwise it falls back to the bounded paged (or no-plan dense) `hist`/`vtab` path, preserving proof bytes exactly. The single dense A/B switch (`ZKS_FORCE_DENSE_ADDRESS_ROUNDS`) compiles only under the non-default `test-policy-switch` feature; release builds have no env kill switch and the dead `p12-sparse-twist` Cargo feature has been removed.
- **Sparse `M_0` seeding:** `zks-prover::prove` retains ascending nonzero `M_0` words and passes them via `twist_prove_m0_with_sparse_plan`; `vtab` is seeded directly from those entries with exact two-pointer `log.v_group_active` **override** semantics (`ie.eval(0) = K::ZERO`, so omitted zero words are exact), plus a bounded chunked scan fallback (`build_initial_vtab_chunked`) for raw-ELF callers. Setup dropped from ~0.17–0.28 s (P-12 full `M_0` scan) to **0.0151 s CT / 0.0431 s batch**.
- **Bookkeeping optimizations:** monotonic `PairCursor` linear merge (`O(len + active_pairs)`) replaces per-pair `binary_search`; `PhiEval::reset`, double-buffered `SparseTab::fold_into_with`, and reused `pair_keys`/`ev_chunks`/`msg` buffers remove per-round allocations; active-pair evaluation uses deterministic chunked rayon sum (`PAR_PAIRS_THRESHOLD=2048`, `CHUNK_PAIRS=4096`) with per-chunk cursors and fixed-order chunk reduction.
- **Profiling (`ZKS_TWIST_PROFILE=1`, `ZKS_SPARSE_STATS=1` / `[f55-twist]`, informational only):** CT sparse `setup_s=0.0151`, `address_total_s=0.0053`, `address_rounds_s=0.0218` vs `paged_cycle_rounds_s=0.7343` (active_pairs=424, `init_vtab=186083`); batch `setup_s=0.0431`, `address_total_s=0.0078`, `address_rounds_s=0.0523` vs `paged_cycle_rounds_s=3.2053` (active_pairs=722, `init_vtab=232585`). Cycle rounds / `WriteLog` (not address rounds) now dominate `ram twist`.
- **F-48e interaction decision (measured):** the bounded paged `hist`/`vtab` fallback and pinned/sorted `m0_list` path are **retained** — the fallback requires them and cycle rounds still read `m0_list`; admission, `zks doctor`, `prover_budget` and the hard `ram` cap are unchanged. Sparse default removes the 768 MiB `hist`/`vtab` backing tables and their I/O (shared `BlockStore` cache remains for Shout/cycle tables); at `--ram 256m` (cap 288 MiB) peak RSS is echo **100.4 MiB**, CT **164.6 MiB**, batch **190.4 MiB**, all well under cap.
- **Proof identity and gates:** echo `f02980aaca0952f51a87820eacd479b5face24e34040b136a921a2fc532d3a54` (247,342 B), CT `0e70358d43a15e77786b6b6a8e209e89bd5de8c46c8ac616922ed134fcbe9985` (467,670 B), batch `6dab38600420dd16766d9eb59fce3f5ccd91aacd24b81f0da3fbb998844f38ea` (569,414 B); standalone `zks verify OK` and `zks run` (receipt seal == proof hash) OK; forced-dense fallback CT proof byte-identical (`0e70358d…`). Unit tests: `zks-memcheck --features prover,test-policy-switch` lib 21/21 (sparse fold, pair cursor, density boundary, sparse `m0` seed/override/cap, direct sparse-vs-dense evaluator, all-zero `hist`, `n=0`, repeated proofs) and `--test twist` 22/22; `zks` CLI 14/14; `zks-paged` 13+12; `pre_init_free_budget` / `over_budget_reservation` 1/1 each; vector 102/102, GC gate PASS, V-05 11/11, `verifier.wasm 3e1f19c3…` unchanged.
- **Local WSL2 repeat gate (3 repeats, `--ram 256m`, `RAYON_NUM_THREADS=1`, driver `compiler/tools/f55-sparse-gate.mjs`):** echo p50/p95 wall **3.44 / 3.48 s**, RSS **100.4 / 100.4 MiB**; CT **52.25 / 53.54 s**, RSS **164.6 / 164.7 MiB**; batch **202.09 / 208.19 s**, RSS **190.4 / 190.4 MiB** (echo had one warm-cache 1.39 s run; wall is informational, no wall-time acceptance limit). The gate accepts --echo-bundle/--ct-bundle/--batch-bundle (default: compile locally) to use VPS-built bundles on the 8 GB box, extracting the vk from the same bundle, running zks run on that bundle and recording bundle_sha256 + image_id per case with unchanged pinned proof/seal checks (box image gap: box echo compiles to 3049764c.../246,990 B vs pin f02980aa.../247,342 B). 8 GB box gate PASS at `11dc323` (release binary; VPS-built bundles echo `d227ad18` / image `e7cfe70f`, CT `f5d93bb3` / image `13472f0c`, batch `d982b0eb` / image `57998dfb`; `repeat=3 --ram 256m --run-ram 1g --scratch 2g`): echo p50/p95 wall **1.99/2.01 s**, RSS **100.5/100.6 MiB**; CT **31.64/31.68 s**, RSS **165.3/165.3 MiB**; batch **123.91/125.25 s**, RSS **190.5/190.5 MiB**; all `policy=sparse`, pinned proofs verify OK, `zks run` 1g OK, `F55 SPARSE GATE PASS`, scratch clean, RSS <= `ram + 32 MiB`.
- **Honest limits:** density worst case (large `hist` support approaching `half/8`, or uniform dense `M_0` exceeding `SPARSE_VTAB_MAX_ENTRIES`) falls back to bounded dense/paged address rounds rather than a sparse speedup; in-memory (`ZKS_PAGED_TEST_DISABLE=1`) RSS has run-history variance, so no fixed in-memory RSS multiplier is claimed. Pre-existing on base `403e41b` (reproduced there): `zks run` on CT at `--ram 256m`/`512m` trips the F-48e.6 RSS-cap check by ~0.5–1.2 MiB from in-process verifier resident pages after proving (`zks prove` stays ≤ 165 MiB); F-55 adds only ~324 B accounted and no cap change (`zks run` at 1g passes; filed as follow-up **F-48e.7**, `tasks/feature/F-48e.7-tasks.md`). No proof/receipt/`T`/image/wire/verifier change.
