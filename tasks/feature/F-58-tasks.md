# F-58 — Spartan prover optimization (implementation-only)

**Status:** DONE 2027-01-02 — slices 1–4 DONE (`work/f58-slice1` …
`work/f58-slice4`); F-58 CLOSED (remaining levers parked in the slice 4
note).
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

## Slice 1 — paged-`w` read-path recovery (DONE 2027-01-01)

Branch `work/f58-slice1` off `origin/develop 4c9d839` (F-57 merged). Only
prover-side `engine/crates/zks-prover/src/witness_rows.rs` changed; no
verifier-shared source edited, no default-path env switch, no flat `w`/`g`,
`active_tables()`/release unchanged. Evidence:
`spec/notes/f58-slice1-2027-01-01.md`.

Host `shp` (WSL2 Ubuntu, 12 CPUs, 11,961 MiB RAM; 8 GB box unreachable this
session), `f56-thread-scale.mjs --repeat 3 --threads 1,default --ram 256m
--scratch 2g` on baseline `90456f1c…` vs branch `66551a8d…`:

| case | threads | baseline wall p50/p95 | slice 1 wall p50/p95 | baseline RSS p50/p95 | slice 1 RSS p50/p95 |
| --- | --- | --- | --- | --- | --- |
| echo | 1 | 3.40 / 3.49 s | 3.50 / 4.14 s | 100.6 / 100.8 MiB | 100.8 / 100.9 MiB |
| echo | default | 3.06 / 3.47 s | 3.27 / 3.42 s | 134.5 / 136.8 MiB | 138.4 / 140.7 MiB |
| CT | 1 | 50.34 / 54.43 s | 47.26 / 47.54 s | 164.8 / 165.1 MiB | 164.8 / 164.9 MiB |
| CT | default | 31.09 / 31.12 s | 30.85 / 31.55 s | 207.1 / 207.3 MiB | 210.6 / 210.7 MiB |
| batch | 1 | 169.02 / 173.99 s | 168.56 / 169.19 s | 190.6 / 190.6 MiB | 190.6 / 190.6 MiB |
| batch | default | 108.83 / 109.06 s | 106.01 / 107.00 s | 218.1 / 218.1 MiB | 220.3 / 220.5 MiB |

`SLAB_ROWS = 16` (256 KiB = one `zks-paged` block at `wpr=2048`, <3 MiB per
12 rayon workers) replaces the single-row last-row cache: paged
`load_range` calls fall 14.8× on CT (98,305 → 6,657, hit rate 4.00 → 93.50%)
and 15.7× on batch (393,217 → 25,021, 4.00 → 93.89%); CT `spartan` phase
6.29 → 6.04 s. Proofs byte-identical across 1/default threads (echo
`f02980aa…`, CT `0e70358d…fe9985`, batch `6dab3860…38ea`), `zks verify OK`,
`zks run --ram 1g` verify + sealed receipt pins OK, vector 102/102, GC PASS,
V-05 mandatory 11/11, engine + compiler `cargo test --offline` green,
`verifier.wasm 3e1f19c3…` unchanged.

Attribution / honest limits: temporary `ZKS_F58_PROFILE` timers showed
`pair_sums` fold = 4.308 s of 5.809 s Spartan on CT; the dominant inner loop
is `Gf2RoundLut::accum_instance` (~35,938 active `bin` pairs × `q` × 14 rounds)
plus `CompiledRow::eval_words`/`equ.clmul`, not paged reads. Dense-`w`
reference (`ZKS_PAGED_TEST_DISABLE=1`, `--ram 1g`) on this host gives CT
`spartan` 6.47 s vs 6.04 s paged+slab16, so the 1.5–1.7× paged-`w` regression
from P-13 (4-core box) does not reproduce here; remaining row-round speedup
belongs to slices 2–4. `compiler/tools/f48e3-paging-gate.mjs` fails on its
`batch-inmem` baseline arm at `origin/develop 4c9d839` on this host
(F-48e.6 budget 1,205,857,799 > 1,107,296,256 B; branch differs by 50 B only),
and its two-telemetry-line assertion is stale after F-55 sparse Twist; the
eight paged arms were checked separately (`4968d842…` vs branch): all
residuals negative (CT -30.1/-27.1/-35.9/-219.6 MiB, batch
-19.9/-19.3/-17.7/-147.3 MiB at 256/448/512/1024 MiB, ≤ +6.8 MiB delta from
baseline) and pinned proofs identical (see note).

## Slice 2 — relation-specialized evaluators (DONE 2027-01-01)

Branch `work/f58-slice2` off `origin/develop 753b8a0` (F-58 slice 1 merged).
Evidence: `spec/notes/f58-slice2-2027-01-01.md`.

Re-profiled current develop with temporary `ZKS_F58_PROFILE` timers (removed
before commit) on host `shp` (12 CPUs): CT single-thread `pair_sums` fold
16.12 s of which `bin` relation 14.36 s (89%) and `fld` 1.59 s (10%),
compiled-row build 0.48 s; batch fold 67.18 s, `bin` 59.35 s (88%), `fld`
6.61 s. Correction to slice 1 attribution: production CT/batch uses
`rho = 15`, so `Gf2RoundLut::accum_instance` (the `rho <= 10` GF(2) cache) is
not on the production hot path; the heat is round-0 `is_gf2` bit evaluation
and rounds 1–14 `skip_c` `CompiledRow::eval_words` on the six rows of
each `bin` active pair.

Landed (prover-only): new `engine/crates/zks-spartan/src/f58_prover.rs`
(`SpecRow` compiled once per active pair per round: no-op entries dropped,
merged GF(2) masks, flat parity terms, structured unit/scaled geometric runs,
empty-row short circuit; `BinPairSpec` bit-sliced 6-word GF(2) map per `bin`
pair; `Gf2LutFast` precomputed positions for the `rho <= 10` cache), appended
to `spartan.rs` as `#[path = "f58_prover.rs"] pub mod f58_prover;` after the
existing file end (zero shifted lines, `verifier.wasm` `3e1f19c3…`
unchanged); two call sites in `zks-prover/src/prove.rs` point to
`f58_prover::prove`. Four equivalence tests in
`engine/crates/zks-spartan/tests/f58_specialized.rs` compare full
`SpartanProof` + `Claim` against `spartan::prove` (GF(2) cache `rho=7`,
folded `rho=11`, packed/unpacked, public input, `unchecked`).

Same-host 3-repeat `f56-thread-scale.mjs` wall p50/p95 baseline `64003b06…`
→ branch `b4e50271…`: CT single 48.91/51.14 → 40.45/40.56 s
(-17.3% / -20.7%), CT default 29.86/30.31 → 28.84/28.88 s (-3.4% / -4.7%),
batch single 174.44/174.75 → 149.22/151.44 s (-14.5% / -13.3%), batch
default 111.24/112.18 → 101.19/103.90 s (-9.0% / -7.4%), echo within
noise; peak RSS +0.1 to +4.3 MiB CT/batch (+3.7 to +7.2 MiB echo). Pinned
proofs byte-identical at 1/default threads (echo `f02980aa…`, CT
`0e70358d…fe9985`, batch `6dab3860…38ea`); `zks run --ram 1g`
verify + sealed receipt pins OK; vector 102/102; GC PASS; V-05 11/11;
engine + compiler `cargo test --offline` green; `verifier.wasm 3e1f19c3…`
unchanged. The 8 GB box was unreachable; box A/B at review. `equ.clmul` not
touched (`fld` ~10%, measured not to matter here); slice 4 DONE
below.

## Slice 3 — setup/caching and allocation reuse (DONE 2027-01-01)

Branch `work/f58-slice3` off `origin/develop db568db` (F-58 slice 2 merged).
Evidence: `spec/notes/f58-slice3-2027-01-01.md`.

Re-profiled current develop with temporary `ZKS_F58_PROFILE` timers (removed
before commit) on host `shp` (12 CPUs; 8 GB box unreachable): baseline CT
single-thread Spartan 13.06 s (`fold` 10.81 s, `compile` 0.628 s, instance
`tabs` 1.374 s), CT default 4.09 s (`compile` 0.538 s, `tabs` 0.869 s);
batch single `tabs` 3.648 s / compile 0.530 s, batch default `tabs` 2.340 s /
compile 0.709 s. Compile was concentrated in tail rounds (CT r12–r14
0.091/0.137/0.179 s), and `tabs` rebuilt `CompiledRow::from_entries` ×3 per
relation and evaluated per instance. After the arena rewrite (v1 probe,
timers removed): CT single Spartan 8.19 s (`compile` 0.053 s, `tabs` 0.394 s,
`fold` 7.54 s); CT default 2.66 s.

Landed (prover-only, `engine/crates/zks-spartan/src/f58_prover.rs` only;
`spartan.rs` untouched since slice 2): compact reusable arenas
(`FlatTerm`/`RowSpec`/`FieldArena`, `BinWord`/`BinSpec`/`BinArena`), a
persistent `RoundRel` per relation cleared in place across rounds (`active`
and arenas retain capacity; no per-round `CompiledRow`/`SpecRow`/
`BinPairSpec`/`cmats` Vec churn), reused `FlatTerm` scratch, persistent
`n_chunks × t` `partial_sums` buffers zeroed/resized per round with
deterministic chunk merge, transcript labels and relation setup (`setup`,
`OuterRel`, `eq_table` halves, GF(2) pre-analysis/`c_sums`/`Gf2RelCache`)
once per proof, instance phase compiles three final rows per relation once
into a local arena via `eval_row_or_entries`, and early drops of round
buffers before instance tables. `f58_specialized` adds
`small_rho_and_multichunk_equivalence` (5/5 pass). Pinned proofs
byte-identical at 1/default threads; `zks run --ram 1g` v2 receipts
byte-identical to baseline; vector 102/102; GC PASS; V-05 11/11; engine +
compiler `cargo test --offline` green; `verifier.wasm 3e1f19c3…` unchanged;
8 paged arms residual/pin verified (residual improved by 0.6–11.8 MiB).
Same-host 3-repeat wall p50/p95 baseline `7f9f975b…` → branch `fa2b0bc2…`:
CT single 40.73/43.30→36.53/37.71 s, CT default 29.77/30.99→27.66/28.39 s,
batch single 150.70/151.00→135.96/138.71 s, batch default
104.27/106.35→101.02/101.36 s, echo 3.26/3.63→1.80/2.01 s (single) and
3.04/3.23→1.80/2.01 s (default); RSS −9 to −11 MiB echo/CT/batch default,
−4.7 MiB CT single, batch single flat. 8 GB box unreachable (box A/B at
review); rejected/deferred: incremental compiled folding, hash-map row
dedup, cross-proof caches; slice 4 (parallelism/chunking + field math) DONE
2027-01-02 (below).

## Slice 4 — parallelism/chunking and field math (DONE 2027-01-02)

Branch `work/f58-slice4` off `origin/develop 46430c3` (F-58 slice 3 merged).
Evidence: `spec/notes/f58-slice4-2027-01-02.md`.

Re-profiled current develop with temporary `ZKS_F58_PROFILE` timers and a
`ZKS_F58_CHUNK` override (removed before commit; same probe built from slice 3
source and final source, same host session, `shp` 6 cores / 12 logical CPUs,
Ryzen 5 5600U; 8 GB box unreachable): CT single-thread Spartan probe fold
8.886 → 6.473 / 6.187 s, total 9.591 → 7.442 / 7.082 s (fold −27% to −30%,
total −22% to −26%; single-run noise ±5%). Relation split unchanged in shape:
rel 0 (`bin`: 12,769 round-0 GF(2) `BinSpec` pairs → 6,385→1 field pairs,
75,737→42,063 flat terms) 82–83% of fold (7.281→5.318 s), rel 1 (`fld`)
16% (1.395→1.030 s); the earlier ablation put the flat parity loop at ~74%
of fold. Probe thread scaling CT fold 1/2/4/8/12 threads =
6.473/3.879/2.450/1.966/1.842 s (3.51× at 12); default chunk geometry is
optimal vs 10 chunk overrides (12 threads default 342: fold 1.842 s vs 128:
1.977, 256: 2.275, 512: 2.165, 1024: 2.731, 2048: 3.935, 4096: 6.976; 4
threads default 1024: 2.450 vs 256: 2.690, 512: 2.663, 2048: 4.283), all
runs pinned `0e70358d…` including non-multiple-of-4 chunk starts.

Landed (prover-only, `engine/crates/zks-spartan/src/f58_prover.rs` +513/−42,
`tests/f58_specialized.rs` +4/−2; `spartan.rs` untouched since slice 2):
x86_64 runtime-detected fast path (`fast_x86`, `#[target_feature(enable =
"popcnt,pclmulqdq,sse2")]`; selected per proof with
`is_x86_feature_detected!`, guarded by a packed-row length check, generic
fallback otherwise; module and call site `#[cfg(target_arch = "x86_64")]`
so the wasm32 verifier build is unchanged): `_mm_clmulepi64_si128`
clmul/reduce with the same modulus, macro-inlined `eval_row_fast!`
(unchecked word loads, hardware popcnt, 4-way branchless flat parity XOR),
`accum_slot_fast`/`fold_packed_fast` for the 4-row `skip_c` and 6-row
`p0/p1/p2` paths with the `p == 1` `equ.clmul` shortcut; SoA `FieldArena`
flat arrays (`flat_wi`/`flat_mask`/`flat_coef`, 26 B/term vs 32 B AoS) with
shared `flat_xor4` and constant terms folded into `pubs` (`usize::MAX`).
Chunking kept static contiguous (`chunk = ceil(q/n_threads)`,
`n_chunks = ceil(q/chunk)`, persistent `partial_sums`, deterministic merge
order); no work-stealing/smaller-chunk win measured. `f58_specialized` adds
the q=16 checked/`use_c_sums` multi-chunk case (5/5 pass). Same-host
3-repeat `f56-thread-scale.mjs` wall p50/p95 baseline `fa2b0bc2…` →
branch `08833dcf…`: CT single 43.83/48.46→38.33/39.05 s, CT default
35.06/35.06→34.94/36.39 s, batch single 156.44/179.08→137.50/137.82 s,
batch default 111.36/134.37→109.39/111.60 s, echo 2.25/2.28→1.90/2.03 s
(single) / 3.04/3.25→2.24/2.42 s (default); RSS within ±4.5 MiB except CT
default −8.3 MiB p50. Pinned proofs byte-identical at 1/default threads
(echo `f02980aa…` 247,342 B, CT `0e70358d…fe9985` 467,670 B, batch
`6dab3860…38ea` 569,414 B), `zks verify OK`, `zks run --ram 1g` receipt
JSON byte-identical to baseline (495,312 / 935,968 / 1,139,456 chars),
vector 102/102, GC PASS, V-05 mandatory 11/11 (`F-08` deterministic
`verifier.wasm` sha256 `3e1f19c3…`; initial F-08 wasm build failure from
the ungated fast-path call site fixed by gating the call site; final source
rebuilds to `2cb1d6ff…`, re-verified by a second 3-repeat `PASS`), engine +
compiler `cargo test --offline` green, `verifier.wasm` `3e1f19c3…`
unchanged, 8 paged arms residual/pin verified separately (residuals −45.8
to −226.5 MiB, all under `ram`; `f48e3-paging-gate.mjs` known pre-existing
failures unchanged). 8 GB box unreachable (box A/B at review).
Rejected/parked: 4-instance batch fold (wrong proof at non-multiple-of-4
chunk starts; root cause not isolated, removed from the branch),
work-stealing/smaller chunks (measured slower), byte-LUT K/limb/SIMD beyond
`pclmulqdq` (small share, micro-baseline first). F-58 CLOSED with these
remaining levers parked.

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
