# zksandbox 0.3.1 — release notes

Released 2027-01-02.

## Highlights

- **Prover speed: PCS commit/open (F-57).** Production A=24 PCS now uses a bounded
  1 MiB fused-tile paged coset NTT, inlines SHA-384 leaf hashing directly into the
  paged table (no flat leaf buffer or encoded-table writeback), extracts query
  columns inline from the final fused tile, and evaluates degree-2 sumcheck rounds
  with sequential `U256::clmul`. Measured default-thread sub-steps on batch:
  `commit_packed` −25%, `open_paged` −9%, `ccp_encode` −25%, `rs_prove` −21%;
  CT `commit_packed`/`open_paged` −15%/−35%.
- **Prover speed: Twist and virt/onehot (F-56).** CSR-order bulk `PagedWriteLog`
  fill, hoisted cycle buffers/constants, and sequential paged cycle-round
  evaluation remove `zks-paged` lock contention. Prover-only `f56_prover.rs`
  adds `U256` carry-less combine accumulation, `lam·c` precomputation, an
  `AddrComps::Addrs` row fast path, and duplicate-cycle `VirtTerm` merging.
  Adds the `f56-thread-scale.mjs` thread-scaling harness and opt-in
  `ZKS_TWIST_PROFILE=1`/`[f56-m0]`/`[f56-twist]`/`[f56-virt]`/`[f56-onehot]`
  attribution telemetry.
- **Prover speed: Spartan (F-58, slices 1–4).**
  - Bounded 16-row contiguous row-slab cache (one `zks-paged` block per rayon
    worker) cuts paged row loads 14.8× on CT and 15.7× on batch.
  - Relation-specialized prover evaluators compile each active pair once per
    round (`SpecRow`, bit-sliced `BinPairSpec`, `Gf2LutFast`), with equivalence
    tests against the generic evaluator.
  - Reusable compiled-row arenas and persistent round buffers remove per-round
    allocation churn; setup/pre-analysis runs once per proof.
  - x86_64 runtime-dispatched fast path (`popcnt` + `pclmulqdq`), branchless
    4-way flat parity XOR, SoA field arena, and deterministic contiguous chunk
    parallelism. CT single-thread Spartan fold −27–30% in re-profiling;
    deterministic across 1–12 threads and chunk sizes.
- **CLI packaging fix.** `zks` npm package now ships the image-build helper
  scripts in its packaged assets.

All optimizations keep proof bytes, transcripts, receipts, image identities and
the deterministic verifier wasm unchanged; proofs remain byte-identical across
`RAYON_NUM_THREADS=1` and default thread counts.
