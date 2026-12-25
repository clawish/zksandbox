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

## Candidate levers (all CPU unless noted)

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
   (F-48e.4) and speed work can share the same table abstractions.
5. **Thread scaling** — measure default rayon vs `RAYON_NUM_THREADS=1` on the
   box (wall, p50/p95, RSS); verify proof hashes match across thread counts.
6. **GPU (F-43, separate roadmap)** — optional CUDA/Metal/ROCm backend for the
   heavy data-parallel fields (dense twist/PCS), same proof/verifier; larger
   project and only after CPU parallelism/SIMD is saturated.

## Rules for any speed change

- Proof bytes, receipt, T, image, wire, verifier unchanged; byte-identical
  proof hash is the primary test.
- Measure before/after on the same box for echo, CT T=262,144 and batch T=2^20
  (p50/p95 wall, peak RSS); no speed claim without numbers.
- Feature-gate prototypes until verified; keep fallbacks and density guards;
  do not silently disable an optimization via a plain env var in release.
- Sleep the box after runs; bound memory to avoid OOM.
