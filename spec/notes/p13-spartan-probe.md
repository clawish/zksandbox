# P-13 (2026-12-28) — Spartan prover timing / relation-profile probe

**Status:** DONE 2026-12-28. **Type:** probe/benchmark (temporary instrumentation
+ report only; no production behaviour, proof, receipt, `T`, image or wire
change). Brief: [`../../tasks/probe/P-13-tasks.md`](../../tasks/probe/P-13-tasks.md).
Feature: F-58 (Spartan prover optimization), now unblocked.

Measured on the 8 GB Simular box (`main`, 4 cores, 7.9 GiB RAM) at
`origin/develop b21b851` (F-48e.4 slice-3d merged) with
`engine/target/release/zks` built `--features test-policy-switch` (so
`ZKS_W_ROW_STATS=1` counters are compiled in) and temporary `ZKS_P13=1`
timers in `zks-spartan/src/spartan.rs` (uncommitted probe patch, removed
after measurement; not part of this commit).

**Image note:** the box build is a custom image (`image_id 00272503…`, the
`images/js-v1` official manifest/record is stale after the F-16 GC commits);
proof bytes on the box are the box-local hashes (CT
`60e56afc1bc2a494…`, batch `0cfd2a06e3ceed63…`) and are identical across
thread counts and configs here. Numbers below are relative/timing results,
not the WSL/repo-pinned proof hashes.

Environment: `--ram 512m --scratch 2g`, `ZKS_TRACE=1`, `ZKS_P13=1`,
`ZKS_W_ROW_STATS=1`, `/usr/bin/time -f 'WALL=%e RSSKB=%M'`, default
4 rayon threads unless stated.

## 1. Overall phase times on the box (seconds)

| Case | wall | spartan phase | row rounds | instance rounds | inner | orel+eq | gf2 init | cross |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| echo (q=128, s=7) | 12.32 | 1.15 | 0.634 | 0.481 | 0.019 | 0.007 | 0.001 | 0.001 |
| CT (q=4096, s=12) | 33.20 | 4.84 | 4.074 | 0.686 | 0.040 | 0.007 | 0.001 | 0.020 |
| batch (q=16384, s=14) | 93.64 | 15.95 | 14.593 | 1.153 | 0.079 | 0.007 | 0.001 | 0.069 |

Spartan is now 15% of CT wall and 17% of batch wall on the box; the
remaining wall is Twist/Shout/PCS/inner wiring (outside this probe's
scope). `spartan` phase = mark delta commit→spartan; p13 sub-timers sum to
the phase (CT 4.83 s, batch 15.90 s, echo 1.14 s).

## 2. Per-round split (seconds, 4 threads)

| round | echo | CT | batch |
| --- | ---: | ---: | ---: |
| 0 | 0.058 | 0.613 | 2.255 |
| 1 | 0.036 | 0.376 | 1.436 |
| 2 | 0.025 | 0.280 | 1.059 |
| 3 | 0.022 | 0.333 | 1.275 |
| 4 | 0.019 | 0.319 | 1.271 |
| 5 | 0.021 | 0.301 | 1.206 |
| 6 | 0.016 | 0.284 | 1.147 |
| 7 | 0.018 | 0.245 | 0.987 |
| 8 | 0.017 | 0.214 | 0.741 |
| 9 | 0.021 | 0.186 | 0.553 |
| 10 | 0.022 | 0.140 | 0.490 |
| 11 | 0.036 | 0.143 | 0.512 |
| 12 | 0.053 | 0.157 | 0.484 |
| 13 | 0.090 | 0.183 | 0.566 |
| 14 | 0.145 | 0.256 | 0.575 |
| **total** | **0.634** | **4.074** | **14.593** |

Row rounds dominate: 84% of Spartan on CT, 91% on batch. Round 0 alone is
15% of row rounds on CT, 15% on batch; the tail rounds (11–14) rise again
because per-row work gets denser relative to instance count.

## 3. Relation profile

All three cases share the same two relations (`t=2`, `rho=15`, `nu=18`):

| rel | name | SparseRows rows (a+b+c) | nonempty rows | entries |
| --- | --- | ---: | ---: | ---: |
| 0 | `bin` | 98,304 | 71,876 | 158,470 |
| 1 | `fld` | 98,304 | 5,127 | 252,673 |

`bin` (GF(2) relation) has many non-empty rows but is pre-evaluated via the
GF(2) cache (`gf2 init` = 0.001 s; `gf2_caches` active for rel 0). `fld`
(field relation) has only 5,127 non-empty rows but 252,673 entries. The row
loop touches `q` instances per relation per round; because `w` is paged,
`packed_words()` is the hot path (below).

## 4. Paged `w` row cache behaviour

`ZKS_W_ROW_STATS=1` (existing `ZKS_W_ROW_STATS` counters in
`zks-prover/src/witness_rows.rs`):

| case | q (rows) | row-cache hits | misses | hit rate |
| --- | ---: | ---: | ---: | ---: |
| echo | 128 | 129 | 3,072 | 4.03% |
| CT | 4,096 | 4,096 | 98,305 | 4.00% |
| batch | 16,384 | 16,384 | 393,217 | 4.00% |

Each row is 16 KiB (`wpr = 2048` u64). A miss is a `load_range` of one row,
so the row-round scan reads ≈ **1.51 GiB (CT) / 6.02 GiB (batch)** from the
paged store per proof for the 4% hit path (≈24 row loads per instance per
proof). The last-row cache only hits once per instance per relation pass —
exactly the 4% observed. **This is the concrete floor under F-58 slice 1
(fused/slab row scan).**

## 5. Thread scaling (CT, same CT bundle/proof)

| threads | row rounds | instance rounds | wall | CT proof sha256 |
| ---: | ---: | ---: | ---: | --- |
| 1 | 12.906 | 1.086 | 44.69 | `60e56afc…` |
| 2 | 6.881 | 0.759 | 34.81 | `60e56afc…` |
| 4 | 4.074 | 0.686 | 33.20 | `60e56afc…` |

Row rounds scale 1.88× (1→2) and 3.17× (1→4) — sublinear but useful;
wall scales far less (44.7→33.2 s) because non-Spartan phases and serial
setup dominate. Proof bytes identical across thread counts.

## 6. Ranked findings / F-58 recommendation

1. **Row rounds are the whole game** (84%/91% of Spartan; 15%/17% of wall).
   The dominant work is scanning `q` instances × 2 relations × 15 rounds,
   with paged `w` rows at 4% hit rate → ~24 row loads/instance.
2. **F-58 slice 1 (fused row-slab scan) has the best measured basis:**
   load each row slab once per round, evaluate all relations and their
   contributions for that instance before advancing (removes the 38×/43×
   over-read implied by 4% hits). Expected to recover the paged-`w` wall
   regression and cut the 1.5 GiB CT / 6 GiB batch row-read traffic;
   prototype timing was not implemented in this probe pass.
3. **Round 0 + tail rounds** (0.6 s CT / 2.3 s batch, plus 0.5–1.0 lates
   rounds) are worth a second look after fused scan: round 0 does the GF(2)
   init / `p2` path and is 2–3× round 1; tail rounds are dense because
   folded matrices shrink rows but entries stay.
4. **Instance rounds** (~0.7 s CT / 1.2 s batch) and **inner sumcheck**
   (0.04/0.08 s) are small; GF(2) cache init is negligible (0.001 s).
5. Thread scaling is sublinear beyond 2 threads; fused/slab work should be
   rayon-parallel over row slabs, not over relations.

## 7. Not done / honest limits

- No row-slab/last-row prototype timing was implemented — only the existing
  last-row cache counters (4% hit, 98k/393k misses) were measured. The
  fused-scan wall gain is therefore a recommendation with an estimated
  traffic ceiling, not a measured prototype number.
- Box image is custom (stale official manifest after F-16 GC); proof hashes
  are box-local. Relative/phase timings are valid.
- Temporary `ZKS_P13` timers live only on the box worktree, not committed;
  no production code path changed by this probe.
