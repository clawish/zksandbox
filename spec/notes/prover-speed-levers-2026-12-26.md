# Prover speed levers — working note (2026-12-26)

Context: ram-twist timing probe (2026-12-25) + P-12 sparse probe. The measured
hotspots and candidate methods; no production change is made by this note.

> **2026-12-31 update (F-56 slice 1):** see
> [`f56-speed-slice1-2026-12-31.md`](f56-speed-slice1-2026-12-31.md) for the
> thread-scaling harness (`compiler/tools/f56-thread-scale.mjs`), the
> remaining ram-twist attribution timers (`ZKS_TWIST_PROFILE=1`
> `[f56-m0]`/`[f56-twist]`) and the first measured byte-identical win
> (CSR-order bulk `PagedWriteLog` fill, hoisted cycle0/bind buffers/constants,
> sequential paged `eval_round` because the BlockStore lock made rayon chunks
> slower at default threads). Clean interleaved batch-default A/B wall
> 151.88/151.66→149.07/145.26 s (paged cycle rounds 6.41/3.98→3.22/2.51 s);
> CT trace pair 40.53/41.77→41.08/37.64 s; pinned proofs byte-identical,
> gates green. **2026-12-31 update (F-56 slice 2):** see
> [`f56-speed-slice2-2026-12-31.md`](f56-speed-slice2-2026-12-31.md) for
> `[f56-virt]`/`[f56-onehot]` sub-step attribution (combine+round_evals =
> 65–80% of sumcheck worker time) and the prover-only `f56_prover.rs` wins
> (`U256` combine, `lam·c` precompute, `AddrComps::Addrs` row fast path,
> duplicate-cycle `VirtTerm` merge; batch `a=24` onehot 3.478→2.944 s,
> combine -13%, row -31%; clean batch-default A/B 152.07/128.83→126.55/126.51 s;
> `verifier.wasm` unchanged, V-05 11/11). Remaining candidates below stay open;
> the parallel paged/dense fallback scan needs the dense-forced measurement.

## Measured baseline (single-threaded, A=24)

- ram twist was ~13–14 s of a 15.6 s echo proof and ~10.8 s of a 44 s CT proof;
  address-round scan/eval was 9.3 s (round 0 alone 5.2–5.4 s), fold 0.51 s,
  vtab init 0.18–0.54 s.
- P-12 sparse address rounds (GO, not production) drop address rounds to
  0.17–0.30 s and remove the 768 MiB `hist`/`vtab` tables; total wall gain is
  ~5.1× echo, ~1.33× CT, ~1.13× batch (other phases now dominate CT/batch).
- After sparse ram twist, the largest remaining costs are (a) the non-address
  part of `ram twist` (WriteLog, cycle rounds, Val/fin/virt/onehot), (b)
  PCS open/commit/Merkle (batch peak ~1.9 GiB and next dominant phase), (c)
  Spartan, witness/trace generation and Shout `phi` streaming.

## Status of the quick fixes

- **Already landed (7295b30):** `make_m0_storage` (pinned Vec) and
  `build_sorted_m0` now zero-initialize and fill only the sparse `m0` map
  entries instead of 2^A `BTreeMap::get` lookups (previously 0.8–1.9 s/proof).
- **Still open (F-55 / F-56):** the rest below.

## Candidate levers (all CPU unless noted)

0. **Parallel address-round pair scan (fallback + dense path)** — the dense
   in-memory loop already used rayon; the F-48e.3 paged loop is sequential.
   For pinned slices split each chunk into per-thread slices and reduce the
   four field sums; for paged tables load a contiguous chunk under the cache
   lock sequentially, then evaluate that chunk in parallel. Expected
   near-linear scaling on rounds 0–3 (roughly 2–4× on 4 vCPUs); verify proof
   hashes with `RAYON_NUM_THREADS=1` vs default.
1. **Finish sparse Twist (F-55)** — `a>=24`, density guard + dense/paged
   fallback, seed initial `vtab` directly from sparse `m0` (drop ~0.17–0.28 s
   full-`M_0` stream), linear-merge pair lookup instead of per-round
   `binary_search`/`sort`, deterministic parallel active-pair eval; profile
   remaining `ram twist` attribution before targeting cycle rounds.
2. **Restore/keep parallel scan in the dense/paged fallback** — the dense
   in-memory address loop already used rayon; the F-48e.3 paged path scans
   sequentially. Chunk-load `PagedTable` ranges sequentially then evaluate
   chunks in parallel; field sums are associative/exact and must stay
   byte-identical across thread counts.
3. **128-bit field arithmetic (`K(u128)`)** — the inner cost is 128-bit
   modular multiply. Try Montgomery/Barrett form, x86 `mulx`/ADX or portable
   limb optimization, AVX2/NEON multi-lane eval, fused loop/load scheduling;
   benchmark in isolation and in `ram twist`; keep field values/proof bytes
   unchanged.
4. **Phase targets after ram twist** — PCS open (`commit_stripped` /
   `open_inner_repack` / `ring_switch`, Merkle hashing), Shout `phi` streaming,
   Spartan sumcheck, witness/trace build, commit tree. Profile with
   `ZKS_TRACE=1`/timing hooks first; parallelize/chunk/fuse; memory paging
   (F-48e.4) and speed work can share the same table abstractions. Fuse the
   four evaluation points and table loads per chunk; precompute `phi`/`eq`
   terms once per chunk instead of re-reading `hist`/`vtab`.
5. **Thread scaling** — measure default rayon vs `RAYON_NUM_THREADS=1` on the
   box (wall, p50/p95, RSS); verify proof hashes match across thread counts.
7. **Larger redesign — out of scope for F-56:** changing the memory
   argument/table layout so the fixed 2^24 domain is never dense (e.g. a
   different Twist/memory-checking scheme or chunked/recursive proving like
   F-06b) is a research redesign, not a local optimization. F-06b is closed
   (owner ruling: memory management supersedes chained receipts); any revisit
   needs its own probe task and owner GO, not F-56.
6. **GPU (F-43, separate roadmap)** — optional CUDA/Metal/ROCm backend for the
   heavy data-parallel fields (dense twist/PCS), same proof/verifier; larger
   project and only after CPU parallelism/SIMD is saturated.

## PCS (Ligerito) specifics — dedicated task F-57

PCS = polynomial commitment to the packed witness polynomial: `commit` runs
`pack_packed` + additive-NTT Reed–Solomon encoding of rows + SHA-384 column
Merkle tree (stripped state keeps the tree only); `pcs open` at the end runs
ring switching + per-level sumcheck/fold/query Merkle multi-openings, with
`open_packed` re-packing from bits (`repack0`) and several dense `Vec<K>`
temporaries. Candidate work (all must preserve proof bytes): parallel/batched
column NTT and leaf hashing, faster SHA-384/Merkle + avoid duplicate hashes,
remove `f.clone()`/`f_next.clone()` copies and reuse buffers, chunk/stream the
dense level tables (`b_next`/columns) through F-48e.4's shared store, parallel
Merkle tree build/path generation and field arithmetic; profile sumcheck vs
NTT/encode vs hashing vs repack before choosing. Parameters/profile
(`ligerito/provable-120/sha384`) and proof format are pinned, so gains are
implementation-level (likely 1.5–3×, to be measured), not protocol changes;
GPU (F-43) is a separate larger project. The PCS-specific work is tracked in
`tasks/feature/F-57-tasks.md`; F-56 covers the other phases.

**F-57 result (2026-12-31, `spec/notes/f57-pcs-perf-2026-12-31.md`):**
profiling showed production A=24 commit/open runs through
`zks-pcs/src/paged.rs` on the shared `zks-paged` store, so dense `ligerito.rs`
clones are non-dominant. The measured hotspot is `encode_coset_paged` plus
level-0 SHA-384 leaf hashing / query-column extraction (batch default
`cpp_ntt` 14.636 s + `cpp_hash_store` 4.669 s; `ccp_encode` 14.652 s).
Landed byte-identical wins: 1 MiB fused-tile paged coset NTT (one paged
load/store pass per fused tile), inline SHA-384 hashing directly into
`PagedTable<u8>` leaves, inline query-column extraction, and sequential
`U256::clmul` degree-2 sumcheck round evals. Batch default `commit_packed`
21.365→15.932 s, `open_paged` 20.931→18.977 s, 3-repeat wall p50
131.11→107.99 s; CT default 30.23→27.70 s; peak RSS unchanged or lower.
Rayon fused-NTT chunks, 2 MiB tiles and a flat leaf buffer regressed and were
rejected. Remaining headroom is NTT field arithmetic and SHA-384/Merkle.

## Rules for any speed change

- Proof bytes, receipt, T, image, wire, verifier unchanged; byte-identical
  proof hash is the primary test.
- Measure before/after on the same box for echo, CT T=262,144 and batch T=2^20
  (p50/p95 wall, peak RSS); no speed claim without numbers.
- Feature-gate prototypes until verified; keep fallbacks and density guards;
  do not silently disable an optimization via a plain env var in release.
- Sleep the box after runs; bound memory to avoid OOM.

## Spartan specifics — probe P-13, feature F-58

Spartan is the remaining CPU hotspot once sparse RAM Twist (P-12/F-55) and
PCS commit/open (F-57) are addressed. Baseline single-thread CT profile (P-03):
Spartan ~16 s of 44 s (~31–37%); echo 1.4 s; batch likely higher in absolute
terms. F-48e.4 paged `w` (9cb7621) made peak RSS much lower but raised wall
~1.5–1.7× (CT 35→53 s, batch 85→161 s) because `BitRow::packed_words()`
re-reads a row from the paged store under the store mutex on repeated calls.
That regression is a prover implementation issue first, before any algorithmic
work.

Rules: protocol, relations, transcript, keygen/vk, proof format and bytes are
fixed; optimizations are prover-only and must reproduce the same proof hashes
(CT `0e70358d…fe9985`, batch `6dab3860…38ea`) and verify. No relation removal,
no relation/claim reordering, no batching that changes sumcheck messages, no
verifier-shared source line shifts (pinned `verifier.wasm`). Use the same
box/threads/protocol for before/after; keep gate wall/RSS honest; no speed claim
without numbers.

Candidate levers (profile first, in this order):

1. **Paged-`w` read path (implementation):** per-thread last-row cache
   (same row + words reused, skip `load_range`), bounded row-slab per thread
   (load contiguous rows sequentially, evaluate all relations/round
   contributions for the slab), fuse row scan across relations; chunk reads
   before parallel field eval; keep deterministic reduction order and verify
   proof hashes across `RAYON_NUM_THREADS`.
2. **Relation specialization (implementation):** CPU relation set is fixed and
   regular (bit logic, muxes, linear checks). Profile per-relation time/call
   counts (`packed_words` calls, round-0 vs later rounds) on CT/batch.
   Classify each relation; evaluate GF(2) relations with u64 bit-sliced word
   ops and byte LUTs (extend the existing `FlatGf2Mat`/Gf2RelCache paths), K
   linear combinations with byte-LUT tables, skip all-zero rows/columns and
   no-op entries, merge duplicate rows; compile structured templates (shift /
   mux / address selects) to direct bit/byte selection instead of generic sparse
   matrix loops. Every evaluator must give bit-identical sumcheck messages.
3. **Per-proof caching / allocation reuse:** compute relation structure once per
   proof (`T`-fixed), reuse `eq_inst`/eq chunks/LUTs/accumulators across rounds
   and relations, avoid `Vec<Vec<_>>` churn, keep accumulators in low-width
   form where exact; avoid recomputing `A·w`/`B·w`/`C·w` arrays per round if
   protocol order allows (profile first).
4. **Parallelism & chunking:** parallel over contiguous instance ranges with
   one sequential paged stream per worker; tune chunk size and excess
   thread count/overhead; measure default rayon vs `RAYON_NUM_THREADS=1` and
   intermediate counts; proof hashes must match across all.
5. **Field arithmetic:** after read/specialization wins, benchmark hot K
   evaluation; byte-LUT linear forms, portable limb or `mulx`/ADX, AVX2/NEON
   if available; keep field values/proof bytes identical (same F-56 rule).

Out of scope: protocol-level relation batching/merging that changes messages or
transcript; dropping/swapping constraints; changing `w`/`g` layout or `T`/profile
(needs a new version/vk/verifier decision, not this task).

Probe P-13 (`tasks/probe/P-13-tasks.md`) measures per-relation time/calls and
the paged-w read pattern on box; feature F-58 (`tasks/feature/F-58-tasks.md`)
implements the winning implementation-only changes with proof identity + gate.
