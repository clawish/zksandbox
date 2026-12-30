# P-12 (2026-12-26) — sparse address-round Twist sumcheck probe

**Status:** DONE 2026-12-26. **Verdict: `GO`** → landed in production by
**F-55 on 2026-12-30** (see §9 below); the probe-only `p12-sparse-twist`
Cargo feature, `ZKS_P12_SPARSE` env and `[p12-sparse]`/`ZKS_P12_STATS`
telemetry names have been retired. Sections 0–8 below are the historical
P-12 probe report at `ff44121`; active production naming is `ZKS_SPARSE_STATS`
/ `[f55-twist]` and the test-only `ZKS_FORCE_DENSE_ADDRESS_ROUNDS` switch.
**Type:** probe / benchmark (report only). No production default behaviour,
proof, receipt, `T`, image, or wire-format change. Default builds compile none
of the probe code.
Brief: [`../../tasks/probe/P-12-tasks.md`](../../tasks/probe/P-12-tasks.md).
Probe commit: `ff44121` (`probe(twist): P-12 feature-gated sparse address-round
sumcheck + bench harness`). Raw evidence JSON + drivers:
[`../../probes/p12-sparse-twist/`](../../probes/p12-sparse-twist/)
(`bench.mjs`, `sparse_detail.mjs`, `results.json`, `sparse-detail.json`).

## 0. Summary

Skipping all-zero `hist` pairs in the BinaryTwist address-round sum-check is
**algebraically exact** and reproduces the dense and paged proofs **byte for
byte** across every tested configuration. No algebraic obstacle exists (in
particular, the sibling `vtab` concern does not arise when folded `vtab` is
kept as a global sparse map of nonzero values).

Measured on this 12 GiB WSL2 host (`A=24`, `RAYON_NUM_THREADS=1`):

- **Active pairs collapse to near-nothing.** After the cycle rounds, the
  nonzero `hist` support per access table is only **123** (echo), **748**
  (credit-transfer `T=2^18`), and **1,270** (batch `T=2^20`) entries out of
  `2^24 = 16,777,216`. Round 0 visits **65 / 424 / 722** active pairs out of
  `2^23 = 8,388,608` dense pairs (**0.00077% / 0.00505% / 0.00861%**). Summed
  over all 24 address rounds, sparse visits **257 / 1,096 / 1,910** pairs in
  total, versus **16,777,215** for the dense/paged scan (**65,300× / 15,300× /
  8,780× fewer pairs**).
- **Address rounds drop from seconds to ~0.2 s total.** Including all initial
  setup (streaming `M_0` once to build sparse `vtab` and sparse `hist`), sparse
  address rounds take **0.174–0.182 s (echo)**, **0.181–0.273 s (CT)** and
  **0.208–0.295 s (batch)** end to end. Round 0 evaluation+fold is
  **0.0001 s / 0.004–0.009 s / 0.005–0.007 s**. By comparison the prior
  `ZKS_TWIST_TIMING` probe measured ~9.30–9.35 s scan/eval plus ~0.51 s fold in
  `twist_prove_m0`.
- **`ram twist` phase time drops sharply:** echo **15.85 → 0.53 s** (paged) and
  **12.07 → 0.52 s** (in-memory A/B); CT **18.00 → 3.22 s** (paged),
  **17.94 → 3.28 s** (AddressSorted 128m) and **14.17 → 2.57 s** (in-memory A/B);
  batch **24.71 → 10.02 s** (paged) and **22.36 → 9.98 s** (in-memory A/B). What
  remains inside `ram twist` is non-address-round work (`WriteLog` build, `n`
  cycle rounds, Val/fin sum-checks, `virt`, `onehot`).
- **The 768 MiB twist tables are never created.** In sparse mode the three
  dense `hist`/`vtab` tables (two `hist` + one `vtab`, 256 MiB each at A=24)
  are neither allocated in RAM nor created as `PagedTable`s in the shared
  block store. Store telemetry confirms `tables_created` drops from **34 →
  31** (Pinned) and **35 → 32** (AddressSorted) — the 3 twist tables disappear
  and only the 31 Shout columns (and `m0_list` in AddressSorted) remain.
- **RSS in production paged modes is unchanged** (CT peak 840.9 → 841.3 MiB,
  batch 2181.1 → 2181.0 MiB): the paged baseline already streamed `hist`/`vtab`
  through a bounded cache from disk, and process peak RSS is set by non-twist
  phases and the shared cache. Sparse removes the **768 MiB backing tables and
  their I/O**, not the shared block-store cache itself (still needed by Shout).
- **Proofs are byte-identical everywhere.** CT `467,670 B` sha256
  `0e70358d43a15e77786b6b6a8e209e89bd5de8c46c8ac616922ed134fcbe9985` and batch
  `569,414 B` sha256
  `6dab38600420dd16766d9eb59fce3f5ccd91aacd24b81f0da3fbb998844f38ea` both match
  the required target hashes in every sparse and baseline run. Echo is
  `247,342 B` sha256
  `f02980aaca0952f51a87820eacd479b5face24e34040b136a921a2fc532d3a54`.
  `zks verify` returns `OK` on every proof and sparse `zks run` reports
  `verify: OK` with matching receipt `seal`.

## 1. Host, base commits and environment

| item | value |
|---|---|
| host | WSL2 on Windows 11, local 12 GiB machine (`MemTotal` 11,961 MiB, 8 GiB swap, 12 vCPU); **not** the 8 GB box |
| toolchain | `rustc 1.100.1 (20ddd0171 2026-11-25)`, `cargo 1.100.1`; `images/check-toolchain.sh` OK (`clang 20.1.2`, `LLD 20.1.2`) |
| base | brief base `origin/develop` `ca7e4df`; before execution `origin/develop` had advanced to `7295b30a` (`fix(paged): release drops once via forget; sparse m0 fills`, value-identical zero-init + sparse `m0` writes). Probe work built on `7295b30a` (= `origin/develop` at start of work) |
| env | `RAYON_NUM_THREADS=1`, `MALLOC_ARENA_MAX=1`, `--scratch 2g`, default deterministic `zks prove` seed (same flags that yield F-48e.3 hashes `0e70358d…` / `6dab3860…`) |
| timing source | wall & process peak RSS (`VmHWM`) from `/usr/bin/time -f 'WALL=%e RSSKB=%M'`; `ram twist` time and RSS from `ZKS_TRACE=1` phase marks (`ram twist` minus `register twist`); address-round setup/round0/rest/fold from feature-gated `[p12-sparse]` timers |

The `ZKS_TWIST_TIMING` figures from the brief (commit `e5ec55a`: echo
`twist_prove_m0` 10.72 s, address scan/eval 9.35 s, round 0 5.39 s, fold 0.51 s,
vtab init 0.54 s; CT `twist_prove_m0` 10.81 s, scan/eval 9.30 s, round 0 5.22 s,
fold 0.51 s, vtab init 0.18 s) are quoted as historical reference only; all A/B
tables below are measured on this host with the same binary and flags.

## 2. Prototype architecture and why it is exact

### Feature gating / isolation

- New cargo feature **`p12-sparse-twist`** in `zks-memcheck` (implies `prover`)
  and forwarded non-default through `zks-prover` → `zks-sdk` → `zks`. It is
  **off by default**; a default `cargo build --release -p zks` compiles none of
  it (all hooks are `#[cfg(feature = "p12-sparse-twist")]`).
- Even when compiled in, `twist_sparse::requested()` requires
  `ZKS_P12_SPARSE=1` (or the test-only thread-local override). When unset,
  execution falls through to the untouched paged/dense branches. Our bench
  therefore A/B tests **within one binary** (`p12-sparse-twist,test-policy-switch`
  build).
- New module `engine/crates/zks-memcheck/src/twist_sparse.rs`. The single hook
  in `twist_prover.rs` sits **after the cycle rounds** and **before** both
  `paged::plan(a)` address rounds and the in-memory dense `hist`/`vtab`
  allocation. Everything upstream (`WriteLog`, cycle rounds, `RwView`) is
  unchanged, as are `Val`, `fin`, `virt`, `onehot`, and the verifier.

### Data structures and per-round algorithm

`SparseTab` is a canonical sparse vector over `0..2^a`: two parallel `Vec`s
(`keys: Vec<u32>` strictly ascending, `vals: Vec<K>` nonzero only; missing keys
are implicitly `K::ZERO`). Binary-search `get`, linear fold.

1. **Initial `hist`:** from `view.entries(0, x)` (sorted keys), summing
   duplicates and dropping zero sums (`from_sorted_pairs`).
2. **Initial `vtab` (global sparse, not pair-restricted):** stream `m0` in
   16,384-word `load_range` chunks, evaluate `ie.eval(w)`, keep only nonzero
   values; then two-pointer merge with `log.active` (already ascending) using
   **override** semantics: at active written cell `k`, `vtab[k]` **replaces**
   `M_0~[k]` with `log.v_group_active(ai, 0)` (and drops if zero). After
   building `vtab`, `WriteLog` and `view` are never consulted again by the
   sparse evaluator.
3. **Per round `round = 0..a`:**
   - `active_pairs` = sorted, deduplicated `k >> 1` over all keys in all
     `hist[x]` tables.
   - For each pair `i` in `active_pairs` (parallel via rayon when ≥ 2,048
     pairs, else sequential): read `hlo[x] = tables[x].get(2i)`,
     `hhi[x] = tables[x].get(2i + 1)`, `v0 = vtab.get(2i)`,
     `v1 = vtab.get(2i + 1)`, evaluate `phi` with the identical `PhiEval`
     construction and `phi_const`/`phi_coefs` shift as dense/paged, and
     accumulate the identical four `vals[t]` into `ev[0..4]`.
   - `assert_eq!(ev[0] + ev[1], cur)` (passed in all rounds of all runs),
     `msg = [ev[0], ev[2], ev[3]]`, `absorb_ks(msg_label, msg)`,
     `chal = challenge_k(chal_label)`, `cur = interpolate_eval(&ev, chal)` —
     verbatim from `rw_sumcheck_sparse`.
   - Fold each `hist[x]` and `vtab` by grouping sorted keys by `parent = k >> 1`
     and computing the exact `bind_low` expression `lo + chal*(lo + hi)` (one
     missing child = 0), dropping parent entries whose result is zero. This
     yields the next canonical sorted `SparseTab` (keys in strictly ascending
     order, so no sort is needed between rounds for tables).
   - After `a` rounds: `vtab_mle = vtab.get(0)` and `hist_mles[x] = tables[x].get(0)`;
     `mles = [eq0, vtab_mle, inc0, hist_mles…]`.

### Algebraic identity argument

1. In round `round` with `remaining = a - round` address variables left, pair
   `i`'s `hist` interpolation in the low variable is
   `ht_x(t) = hlo[x] + t·(hlo[x] + hhi[x])`. This affine function is identically
   zero iff `hlo[x] = 0` **and** `hhi[x] = 0` (already forced by `t = 0` and
   `t = 1` being distinct in `K`).
2. If that holds for every `x ∈ 0..np`, the pair summand is
   `eq0 · (Σ_x β_x · 0 · (vt + ph_x) + β_p · 0 · inc0) = 0` at every `t`.
   Dropping it removes only exact `K::ZERO` addends.
3. Field addition in `K` is exact and associative/commutative (no floating-point
   rounding), so summing `ev[0..4]` over active pairs in any order gives the
   **same field element** as summing over all `2^(remaining-1)` pairs. Dense
   `hist` values that happen to sum to zero are also absent from our canonical
   map and likewise contribute zero.
4. The fold is a linear map over the full Boolean cube. Applying linear fold
   `x + chal(x + y)` to sparse maps with implicit zeros and dropping zero
   outputs commutes with zero-dropping, so after every round the sparse map's
   entries equal the dense folded table **pointwise** (with zeros omitted).
   This applies equally to `vtab` and every `hist[x]`, and hence to the final
   MLEs at `0` after `a` folds.
5. **Sibling `vtab` handling is exact by construction:** because `vtab` is a
   single global sparse map over all keys (not only active-pair keys), looking
   up `2i` and `2i + 1` for an active pair always returns the exact folded
   `vtab` values — there is no sibling value that the algorithm skipped
   computing and later needed.

## 3. Proof identity and verification evidence

One binary built with `--features p12-sparse-twist,test-policy-switch`. Each
proof was checked for byte hash/size equality with the in-memory baseline and
verified standalone with `zks verify --vk <bundle vk> --instance <inst> --proof
<proof>` (`OK` on every one). Additionally `zks run <bundle> --input-file ...
--out receipt.json` was run with `ZKS_P12_SPARSE=1` and reported `verify: OK`,
and `sha256(receipt.seal decoded from hex)` matched the proof sha256.

| case | modes compared (all byte-identical) | proof size | sha256 | target match | `zks verify` | sparse `zks run` |
|---|---|---:|---|---|---|---|
| echo (`T=8,192`) | in-mem base, in-mem sparse, p256 base, p256 sparse (plus detail runs) | 247,342 B | `f02980aaca0952f51a87820eacd479b5face24e34040b136a921a2fc532d3a54` | n/a (matches baseline) | OK (all) | `verify: OK`, seal match |
| credit-transfer (`T=262,144`) | in-mem base, in-mem sparse, p256 base, p256 sparse, s128 base, s128 sparse (AddressSorted paged `m0` + detail runs) | 467,670 B | `0e70358d43a15e77786b6b6a8e209e89bd5de8c46c8ac616922ed134fcbe9985` | **yes** (`0e70358d…fe9985`) | OK (all) | `verify: OK`, seal match |
| credit-transfer-batch (`T=1,048,576`) | in-mem base, in-mem sparse, p256 base, p256 sparse (+ detail runs) | 569,414 B | `6dab38600420dd16766d9eb59fce3f5ccd91aacd24b81f0da3fbb998844f38ea` | **yes** (`6dab3860…38ea`) | OK (all) | `verify: OK`, seal match |

Unit/integration tests (run inside WSL):
- `cargo test --offline -p zks-memcheck --features p12-sparse-twist --lib` →
  **6/6 pass**, including `twist_sparse::tests::sparse_tab_fold_matches_dense_bind_low`
  and `end_to_end_sparse_matches_dense_twist_proofs` (four `(a,d,p,n)` profiles
  up to `a=16`, hot-cluster + sparse `M_0` workloads, forced dense vs forced
  sparse `TwistProof` equality, `twist_verify` pass and `TwistOutput` equality).
- `cargo test --offline -p zks-memcheck --features p12-sparse-twist --test twist` →
  **22/22 pass**.
- Default feature-off `cargo build --offline --release -p zks` builds cleanly;
  `Cargo.lock` unchanged; verifier wasm unchanged.

## 4. Active support and active pairs per round (RAM Twist `a=24`)

`init_hist` below is the count of nonzero `hist[x]` entries **after the `n`
cycle rounds, before address round 0**, not the number of
accessed cycles (`T`); most bound `ra` mass concentrates on a tiny set of
addresses and zero entries are omitted. `init_vtab` is the count of nonzero
initial `vtab` values (mostly nonzero `M_0~` words plus active write overrides).

| case (`np=2`) | initial nonzero `hist` `[x0, x1]` | initial nonzero `vtab` | round 0 active pairs | dense round-0 pairs `2^23` | round-0 share | total active pairs (24 rounds) | dense total `2^24-1` | reduction |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| echo | `[123, 123]` (246) | 1,877 | 65 | 8,388,608 | 0.00077% | 257 | 16,777,215 | 65,299× |
| CT | `[748, 748]` (1,496) | 186,083 | 424 | 8,388,608 | 0.00505% | 1,096 | 16,777,215 | 15,307× |
| batch | `[1,270, 1,270]` (2,540) | 232,585 | 722 | 8,388,608 | 0.00861% | 1,910 | 16,777,215 | 8,781× |

`vtab` support collapses rapidly with folding because missing/zero entries
stay implicit zeros: initial nonzero `vtab` is 186,083 (CT) / 232,585 (batch),
dropping to 93,128 / 116,415 after the round-0 fold and 6–8 after 16 folds. Peak
live sparse entries across the entire address-round phase are bounded by the
initial `vtab` nonzero count (~186k–233k entries ≈ a few MiB of `u32`/`K` data)
plus `hist` keys (~1.5k–2.5k entries) — a few MiB instead of 768 MiB of tables.

Per-round active pairs and support evolution (`-p256` runs; all policies and
in-memory runs give identical support counts, full per-round timings in
`probes/p12-sparse-twist/sparse-detail.json`). `hist` before is the total count
of nonzero `hist` entries across both access tables at the start of round `r`;
`vtab` after is the nonzero `vtab` entry count after the round-`r` fold:

| round `r` | echo pairs | CT pairs | batch pairs | echo `hist` before | CT `hist` before | batch `hist` before | echo `vtab` after | CT `vtab` after | batch `vtab` after |
|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 0 | 65 | 424 | 722 | 246 | 1,496 | 2,540 | 953 | 93,128 | 116,415 |
| 1 | 37 | 242 | 415 | 130 | 848 | 1,444 | 483 | 46,594 | 58,263 |
| 2 | 24 | 138 | 256 | 74 | 484 | 830 | 247 | 23,315 | 29,182 |
| 3 | 16 | 80 | 162 | 48 | 276 | 512 | 126 | 11,666 | 14,622 |
| 4 | 12 | 45 | 109 | 32 | 160 | 324 | 66 | 5,836 | 7,337 |
| 5 | 11 | 30 | 71 | 24 | 90 | 218 | 36 | 2,923 | 3,683 |
| 6 | 9 | 21 | 41 | 22 | 60 | 142 | 20 | 1,466 | 1,845 |
| 7 | 7 | 14 | 25 | 18 | 42 | 82 | 12 | 736 | 926 |
| 8 | 7 | 12 | 16 | 14 | 28 | 50 | 9 | 371 | 465 |
| 9 | 7 | 10 | 12 | 14 | 24 | 32 | 7 | 188 | 235 |
| 10 | 6 | 8 | 9 | 14 | 20 | 24 | 6 | 96 | 120 |
| 11 | 6 | 8 | 8 | 12 | 16 | 18 | 6 | 51 | 63 |
| 16 | 6 | 8 | 8 | 12 | 16 | 16 | 6 | 8 | 8 |
| 23 | 1 | 1 | 1 | 4 | 4 | 4 | 1 | 1 | 1 |

Full verbatim `active_pairs` arrays for `r = 0..23` (identical across memory
policies):

```
echo  active_pairs: [65, 37, 24, 16, 12, 11, 9, 7, 7, 7, 6, 6, 6, 6, 6, 6, 6, 6, 4, 3, 2, 2, 2, 1]
CT    active_pairs: [424, 242, 138, 80, 45, 30, 21, 14, 12, 10, 8, 8, 8, 8, 8, 8, 8, 7, 5, 4, 3, 2, 2, 1]
batch active_pairs: [722, 415, 256, 162, 109, 71, 41, 25, 16, 12, 9, 8, 8, 8, 8, 8, 8, 7, 5, 4, 3, 2, 2, 1]
```

## 5. Timings and peak RSS

### 5a. Same-binary A/B pairs (`results.json`, back-to-back runs)

All baseline and sparse numbers in one row pair were produced by the same
`zks` binary (`p12-sparse-twist,test-policy-switch`) differing only in
`ZKS_P12_SPARSE=1` (and `ZKS_PAGED_TEST_DISABLE=1` for both sides of `inmem`).
`ram twist` is the `ZKS_TRACE` phase delta. RSS is whole-process peak `VmHWM`.

| case | mode (`--ram`) | base wall (s) | sparse wall (s) | base `ram twist` (s) | sparse `ram twist` (s) | `ram twist` speedup | base peak RSS (MiB) | sparse peak RSS (MiB) |
|---|---|---:|---:|---:|---:|---:|---:|---:|
| echo | in-memory (`1g`, paging off both) | 14.86 | 4.34 | 12.07 | 0.52 | **23.2×** | 892.0 | 1,067.3* |
| echo | paged Pinned (`256m`) | 17.83 | 3.48 | 15.85 | 0.53 | **29.9×** | 299.5 | 299.5 |
| CT | in-memory (`1g`, paging off both) | 55.17 | 46.07 | 14.17 | 2.57 | **5.5×** | 1,275.8 | 1,609.4* |
| CT | paged Pinned (`256m`) | 61.20 | 45.93 | 18.00 | 3.22 | **5.6×** | 840.9 | 841.3 |
| CT | paged AddressSorted (`128m`) | 62.34 | 47.96 | 17.94 | 3.28 | **5.5×** | 855.7 | 855.5 |
| batch | in-memory (`1g`, paging off both) | 172.61 | 163.19 | 22.36 | 9.98 | **2.2×** | 2,011.6 | 2,891.8* |
| batch | paged Pinned (`256m`) | 182.55 | 161.15 | 24.71 | 10.02 | **2.5×** | 2,181.1 | 2,181.0 |

`*` See the honest RSS note below: in-memory sparse runs in this back-to-back
sequence exhibited higher run-to-run peak RSS variance; isolated sparse runs
below give lower RSS. We do **not** claim a deterministic whole-process RSS
reduction from the noisy in-memory single runs.

### 5b. Sparse address-round breakdown and store tables (`sparse-detail.json`)

Sparse-only runs executed sequentially on an otherwise idle host (no baseline
running concurrently). `setup` includes building sparse `hist` and streaming
`m0` once into sparse `vtab`; `round0` = round-0 eval + fold; `rest` = rounds
1–23 eval + fold.

| label | `setup` (s) | `round0` (s) | `rest` (s) | `fold` sum (s) | address-round total (s) | `ram twist` (s) | RSS at end of `ram twist` (MiB) | overall peak RSS (MiB) | store `tables_created` |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| echo Pinned `256m` | 0.173 | 0.0001 | 0.0002 | 0.0001 | 0.174 | 0.57 | 298.9 | 298.9 | 31 (base: 34) |
| echo in-mem | 0.181 | 0.0001 | 0.0002 | 0.0001 | 0.182 | 0.43 | 187.9 | 187.9 | none (paging off) |
| CT Pinned `256m` | 0.259 | 0.0092 | 0.0034 | 0.0119 | 0.272 | 3.12 | 752.5 | 841.0 | 31 (base: 34) |
| CT AddressSorted `128m` | 0.261 | 0.0087 | 0.0029 | 0.0110 | 0.273 | 3.16 | 708.8 | 855.7 | 32 (base: 35) |
| CT in-mem | 0.174 | 0.0044 | 0.0024 | 0.0061 | 0.181 | 2.59 | 583.5 | 1,111.2 | none (paging off) |
| batch Pinned `256m` | 0.283 | 0.0069 | 0.0047 | 0.0102 | 0.295 | 11.22 | 1,500.1 | 2,180.9 | 31 (base: 34) |
| batch in-mem | 0.199 | 0.0054 | 0.0031 | 0.0075 | 0.208 | 9.06 | 1,330.0 | 2,011.2 | none (paging off) |

Comparison notes:
- Address-round **setup (~0.17–0.28 s)** is now the largest part of sparse
  address-round time, and it is dominated by streaming all `2^24` `m0` words
  once through `WordEval`. Round 0 itself takes **4–9 ms** and rounds 1–23
  **2–5 ms** combined.
- Versus the prior `ZKS_TWIST_TIMING` reference (echo scan/eval 9.35 s, round 0
  5.39 s, fold 0.51 s, vtab init 0.54 s; CT scan/eval 9.30 s, round 0 5.22 s,
  fold 0.51 s, vtab init 0.18 s), sparse replaces ~10 s of dense address-round
  work with **~0.18–0.27 s** including all setup.
- Why total `ram twist` is still ~0.4–0.6 s (echo), ~2.6–3.2 s (CT) and
  ~9–11 s (batch): the remaining `twist_prove_m0` work outside the address
  rounds (`WriteLog` construction, `n` cycle sum-check rounds over CSR
  `RwView`s, Val/fin sum-checks, virtualization and one-hot proofs) is
  unchanged and now dominates the phase.

### Honest RSS interpretation

- **Paged production modes (`256m` Pinned, `128m` AddressSorted):** peak RSS is
  **unchanged within ~0.4 MiB** between baseline and sparse (CT 840.9 → 841.3 /
  841.0 MiB, 855.7 → 855.5 / 855.7 MiB; batch 2181.1 → 2181.0 / 2180.9 MiB).
  That is expected: the F-48e.3 paged baseline does **not** keep 768 MiB of
  twist tables resident — it keeps them in unlinked backing files streamed
  through the bounded shared `BlockStore` cache. What sparse removes is the
  **768 MiB of backing tables and their read/write traffic**, while the shared
  cache itself (allocated at `paged::plan` creation for Shout and AddressSorted
  `m0`) and non-twist phases (witness, PCS open, etc.) still set process peak
  RSS.
- **In-memory (`ZKS_PAGED_TEST_DISABLE=1`) RSS variance:** in the back-to-back
  A/B loop (`results.json`) sparse in-memory peak RSS came out higher than the
  in-memory baseline (marked `*` in Table 5a), while in the isolated runs
  (`sparse-detail.json`) sparse in-memory RSS came out lower (CT RAM-twist-end
  RSS 583.5 MiB and overall 1,111.2 MiB vs baseline 1,275.8 MiB; batch
  1,330.0 / 2,011.2 MiB vs 1,814.4 / 2,011.6 MiB; echo 187.9 MiB overall vs
  892.0 MiB). In-memory allocation routing interacts with the host memory
  manager's pool/scratch choices and run-history-dependent allocator
  retention. We therefore **do not** claim a fixed in-memory RSS multiplier;
  the robust, reproducible RSS statement is for production paged configs
  (no regression, shared cache still present), and the elimination of the
  768 MiB twist tables themselves is directly proven by `tables_created`.

## 6. Does sparse remove the 768 MiB tables? Interaction with F-48e

- **Twist `hist`/`vtab` tables: completely removed in sparse mode.** Two
  `hist` tables and one `vtab` (3 × 256 MiB = 768 MiB logical at A=24) are
  never created in RAM or in the `zks-paged` store. Post-Shout store telemetry
  (`tables_created=31` Pinned, `32` AddressSorted vs `34`/`35` in baseline)
  confirms zero twist tables exist in the store; sparse emits no twist
  `paged::log_stats` of its own.
- **What still exists around twist (outside `rw_sumcheck_sparse`):**
  1. The shared `PagingPlan` `BlockStore` and its bounded cache (`cache_streams`,
     e.g. 112 MiB at `ram=256m`) are still created by `paged::plan(a)` for the
     31 Shout plan columns (and `m0_list` in AddressSorted) and still appear
     in `paged::log_stats` after Shout. Sparse simply no longer puts `hist`/
     `vtab` into that store or uses its `twist_cache_bytes` stream partition.
  2. `m0_list` storage in `make_m0_storage` is unchanged by the probe:
     128 MiB pinned `Vec<u64>` window in `Pinned` mode, or a 128 MiB sparse
     paged table read sequentially once by sparse `vtab` init in
     `AddressSorted` mode.
  3. `WriteLog` (built before `rw_sumcheck_sparse` for the cycle rounds) has a
     dense `off: Vec<u32>` of length `2^a + 1` (**64 MiB** at A=24) plus
     per-write arrays. In the probe `view`/`log` remain borrowed in the caller
     until the sparse call returns (freed before `mark("ram twist")`).
- **F-48e impact if later adopted:** adopting sparse address rounds by default
  at A≥24 would make F-48e.3's `hist`/`vtab` `PagedTable` migration **obsolete
  for the twist tables** (they could be retired from the paged plan rather than
  tuned further), freeing the twist cache share and removing ~768 MiB of
  backing-file writes/reads and fold passes. It does **not** by itself finish
  F-48e's hard `ram` cap: Shout columns (496 MiB logical, already paged),
  trace/`w`/commit/PCS open (still the process RSS peak driver, especially
  batch ~2.18 GiB peak RSS at 256m RAM), the 128 MiB pinned `m0` window (or
  paged `m0`), and `WriteLog` still need F-48e.4 work. After `M_0` seeding is
  made sparse-map-based (below), the AddressSorted `m0` sequential full-table
  scan during `vtab` init also disappears.

## 7. Production gates (default feature-off build)

Run on this host with the pinned toolchain (`clang 20.1.2`, `LLD 20.1.2`,
`rustc 1.100.1`) and clean Linux `PATH`:

| gate | command | result |
|---|---|---|
| vector conformance | `node compiler/tools/vector-runner.mjs` | **`RESULT: PASS (102/102)`** (`pass=102 fail=0 gap=0`) |
| F-16 GC gate | `node compiler/tools/f16-gc-gate.mjs` | **`F16 GC PASS: conformance=5 ref_identity=4 pressure=1 reject=3 activation=ok runtime_gc=ok real_v1_closure=1 v1_corpus=unchanged`** |
| V-05 release gate | `OFFICIAL_IMAGE_BUILD=1 node compiler/tools/v05-release-gate.mjs` | **`RESULT: PASS (mandatory 11/11; gated/pending 1 not counted)`** — all 11 steps PASS incl. V-05b image reproducibility (`image_id=54594194588d…`), F-08 browser 20/20, deterministic verifier wasm sha256 `3e1f19c39e9ac46a062717cf55c58edb242bca53670e86077a32f18b0ebb54a3` |
| memcheck unit / twist tests | `cargo test --offline -p zks-memcheck --features p12-sparse-twist --lib` / `--test twist` | 6/6 and 22/22 PASS |
| F-48e.3 paging gate | (not re-run: production default untouched; sparse bypasses paged twist tables when enabled) | unchanged by default build |

## 8. Verdict, risks, migration plan and effort

### Verdict: `GO` (follow-up migration recommended; production default unchanged here)

Sparse address-round evaluation reproduces the exact Twist sum-check
polynomial, transcript messages/challenges, final MLEs and proof bytes on every
tested input and mode (dense in-memory, paged Pinned, paged AddressSorted with
paged `m0`). It eliminates the 768 MiB twist tables outright and cuts address
rounds from ~10 s to ~0.2 s, giving a **5.5× `ram twist` speedup at CT** and a
**5.1–5.5× total proof wall speedup on echo at 256m RAM** (CT total wall
61.2 → 45.9–47.5 s, batch 182.6 → 161.2–173.0 s single-threaded on this host).

### Risks and limitations

1. **Support-dependent worst case (main risk).** Our real JS workloads touch
   only ~123–1,270 distinct nonzero-weight RAM cells after cycle binding. A
   guest whose RAM access pattern spans a large fraction of `2^A` addresses
   would have large `hist` support and `active_pairs` approaching `2^(a-r)`.
   Sparse per-pair lookup uses `binary_search` in sorted `keys` plus an
   O(S log S) `pair_keys` `sort_unstable`+`dedup` per round (and per-entry
   allocation/fold bookkeeping), which is cheaper than a sequential dense
   scan only when active pairs ≪ dense pairs. Without a density guard, a
   worst-case high-touch program could regress relative to the streaming
   dense/paged scan. **Mitigation:** only enable for `a >= 24` and keep an
   adaptive density threshold (e.g. if round `r` `active_pairs` exceeds a
   tuned fraction of `half`, switch to the existing dense/paged path or use
   linear-merge lookup over sorted arrays rather than binary search).
2. **Remaining `ram twist` bottleneck shifts to cycle rounds.** After sparse
   address rounds, CT still spends ~2.4–2.9 s and batch ~8.9–11 s inside
   `ram twist` on `WriteLog` and cycle rounds. Further large Twist gains
   require optimising cycle-round CSR merge/bind, not address rounds.
   Attribution should be profiled first in F-55: an independent box timing
   probe measured dense CT cycle rounds at only ~141 ms, so some of this
   remainder may be other non-address work (Val/fin/virt/onehot, WriteLog) or
   host/toolchain differences rather than cycle rounds alone.
3. **Setup still scans all of `M_0` once.** `build_initial_vtab` streams
   `2^24` words (~0.17–0.28 s, ~0.26 s in AddressSorted through the block
   cache). Correct and cache-friendly, but avoidable: `make_m0_storage`
   already has sparse `ex.m0: BTreeMap<usize, u64>` upstream — passing nonzero
   `m0` entries to seed `vtab` directly would cut setup to only the active
   written cells (~milliseconds).
4. **In-memory RSS variance.** Whole-process RSS in non-paged mode showed
   run-history variance on this host; do not use sparse on non-paged configs
   as a deterministic RSS-reduction argument without multi-repeat p50/p95
   measurements on the target box.
5. **Other Twist instances also use the same code path.** The hook lives in
   `twist_prove`/`twist_prove_m0`, so enabling `ZKS_P12_SPARSE=1` also ran
   sparse on the small register Twist (`a=6`, negligible cost and exact
   results). A production migration should decide policy per instance size
   (`a >= 24` only is simplest and keeps register Twist on the existing
   in-memory path).

### Migration plan (for a separate feature task, not in this probe)

1. **Promote and generalize (`~0.5–1 day`):** move `twist_sparse.rs` behind
   `#[cfg(feature = "prover")]` with a `should_use_sparse(a, ...)` policy
   (`a >= 24` + density guard). Seed initial `vtab` directly from sparse
   `m0` nonzero words (pass `&BTreeMap` or nonzero iterator from `prove.rs`,
   falling back to chunked scan for raw-ELF callers) and merge `log.active`
   overrides; drop `view` and `log` before entering the address loop; use
   linear merge lookup or cached pair indexing to avoid repeated binary
   searches. Keep `SparseTab` arithmetic verbatim.
2. **Edge-case tests and fallback (`~0.5 day`):** unit tests for uniform
   nonzero `M_0` (worst-case density → fallback path), all-zero `hist`,
   cancelling fold sums to zero, duplicate writes to same cell, `n=0`,
   `a=24` paged `M0Source::Paged`, and density-threshold boundary behaviour.
3. **Integrate with F-48e and re-gate (`~0.5–1 day`):** when sparse handles
   A≥24 Twist, skip creating `hist`/`vtab` paged tables (and adjust
   `twist_cache_bytes` telemetry / `f48e3-paging-gate` expectations or retire
   F-48e.3's twist-table paging once fallback threshold is settled); update
   `prover_budget` twist stream constants only if owner approves (no `ram`
   floor/contract change without explicit ruling). Run V-05, vectors, GC gate,
   F-48e gates and an 8 GB box A/B before making it the default.

**Estimated total migration effort:** **~1.5–2.5 engineer-days** for a
default-on, density-guarded production path with gates and docs (~0.5 day if
kept permanently opt-in via cargo feature).

### Probe-only and box constraints

- No sparse evaluation landed in the production default prover: default cargo
  features do not include `p12-sparse-twist`, and all new code/hooks are behind
  `#[cfg(feature = "p12-sparse-twist")]`.
- Proof, receipt, `T`, image and wire formats unchanged (`V-05b` official image
  reproducibility PASS, deterministic verifier wasm hash unchanged
  `3e1f19c3…`, vector `102/102`, GC gate and V-05 `11/11` PASS).
- Benchmarks ran on the local 12 GiB WSL2 host (the host whose hashes match
  `0e70358d…` / `6dab3860…`), not the remote 8 GB box; no 8 GB box was touched
  and none needed to be put to sleep. All benchmark temp dirs were removed on
  exit and scratch dirs remain clean (44 KiB, pre-existing `p06` model dirs
  only).

## 9. F-55 production migration (2026-12-30)

P-12's sparse address-round evaluator is now the production default for `a >= 24` (A=24 RAM Twist) in `engine/crates/zks-memcheck/src/twist_sparse.rs`, dispatched by `address_rounds_dispatch` in `twist_prover.rs`. Small profiles (register Twist a=6) stay dense/in-memory. Differences from the P-12 probe:

- **Density guard + bounded fallback:** round-0 `active_pairs * 8 <= half` and nonzero sparse `vtab` support `<= 1,048,576` entries; otherwise the existing bounded paged (`paged::rw_sumcheck_address_rounds`) or no-plan dense address-round path runs, byte-identically. Uniform dense `M_0` / high-touch guests take the fallback (the density worst case).
- **No release env switch / legacy cleanup:** the single dense A/B switch (`ZKS_FORCE_DENSE_ADDRESS_ROUNDS`) compiles only under the non-default `test-policy-switch` feature; the dead `p12-sparse-twist` Cargo feature and `ZKS_P12_SPARSE` alias are removed. Production telemetry was renamed to `ZKS_SPARSE_STATS` / `[f55-twist]` (with `ZKS_TWIST_PROFILE=1`). Proof/receipt/`T`/image/wire/verifier are unchanged (`verifier.wasm 3e1f19c3…`).
- **Sparse `M_0` seeding:** `zks-prover::prove` passes ascending nonzero `M_0` words via `twist_prove_m0_with_sparse_plan` (exact `log.v_group_active` override merge, `ie.eval(0)=0`); raw-ELF callers use the bounded chunked scan fallback. Sparse setup fell from 0.17–0.28 s to **0.0151 s CT / 0.0431 s batch**.
- **Optimized bookkeeping:** monotonic `PairCursor` linear merge, `PhiEval::reset`, double-buffered `SparseTab::fold_into_with`, reused buffers, deterministic chunked rayon sum (fixed chunk order).
- **Profiling (informational `ZKS_TWIST_PROFILE=1` / `ZKS_SPARSE_STATS=1` / `[f55-twist]`):** CT `address_rounds_s=0.0218` vs `paged_cycle_rounds_s=0.7343`; batch `0.0523` vs `3.2053` — cycle rounds / `WriteLog`, not address rounds, dominate the remaining `ram twist`.
- **F-48e decision from measurements:** the bounded paged `hist`/`vtab` fallback and pinned/sorted `m0_list` path are retained; admission/doctor/memory partition are unchanged (hard cap intact). Sparse default eliminates the 768 MiB `hist`/`vtab` backing tables and their I/O; shared bounded cache remains. Local 3-repeat p50/p95 at `--ram 256m`: echo 3.44/3.48 s & 100.4/100.4 MiB, CT 52.25/53.54 s & 164.6/164.7 MiB, batch 202.09/208.19 s & 190.4/190.4 MiB (driver `compiler/tools/f55-sparse-gate.mjs`).
- **8 GB box PASS (`11dc323`):** VPS-built bundles echo `d227ad18` / image `e7cfe70f`, CT `f5d93bb3` / image `13472f0c`, batch `d982b0eb` / image `57998dfb`; `repeat=3 --ram 256m --run-ram 1g --scratch 2g` → echo p50/p95 wall 1.99/2.01 s & RSS 100.5/100.6 MiB, CT 31.64/31.68 s & 165.3/165.3 MiB, batch 123.91/125.25 s & 190.5/190.5 MiB; all `policy=sparse`, pinned proofs verify OK, `zks run` 1g OK, `F55 SPARSE GATE PASS`, scratch clean, RSS <= `ram + 32 MiB`.
- **Honest limits:** density worst case falls back; in-memory RSS has run-history variance; on base `403e41b` `zks run` on CT at 256m/512m trips the F-48e.6 RSS cap by ~0.5–1.2 MiB from in-process verifier pages (pre-existing; `zks prove` ≤ 165 MiB, `zks run` at 1g OK).
