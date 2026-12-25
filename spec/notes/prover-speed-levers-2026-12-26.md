# Prover speed levers — working note (2026-12-26)

Context: ram-twist timing probe (2026-12-25) + P-12 sparse probe. The measured
hotspots and candidate methods; no production change is made by this note.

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

## Rules for any speed change

- Proof bytes, receipt, T, image, wire, verifier unchanged; byte-identical
  proof hash is the primary test.
- Measure before/after on the same box for echo, CT T=262,144 and batch T=2^20
  (p50/p95 wall, peak RSS); no speed claim without numbers.
- Feature-gate prototypes until verified; keep fallbacks and density guards;
  do not silently disable an optimization via a plain env var in release.
- Sleep the box after runs; bound memory to avoid OOM.
