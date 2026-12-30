# P-11 (2026-12-24) — explicit bounded paging / cache probe (Option C for host memory)

**Status:** DONE 2026-12-24. **Verdict: `GO_WITH_CONDITIONS`** for F-48e.
**Type:** probe (feasibility/measurement → report/gate). No production
behavior, proof, receipt, image, wire, or verifier change; the default `zks`
binary is unchanged and the new `p06-paging` cargo feature is off by default.
Brief: [`../../tasks/probe/P-11-tasks.md`](../../tasks/probe/P-11-tasks.md)
(the historical c=6 multiply-fit probe remains DONE in
[`p06-c6-mul-fit.md`](./p06-c6-mul-fit.md)).
Probe code & raw results: [`../../probes/p11-explicit-paging/`](../../probes/p11-explicit-paging/) (probe-only crate/feature identifiers keep their draft `p06-*` names until F-48e.1 promotes the crate).

> **Post-F-55 note (2026-12-30):** P-12's sparse address-round Twist
> (`spec/notes/p12-sparse-twist.md`) landed in the production A>=24 RAM Twist
> with a density guard and bounded paged `hist`/`vtab` fallback. The 768 MiB
> `hist`/`vtab` tables are no longer created on the sparse default path;
> small profiles (register Twist a=6) and density-guard fallbacks still use
> the dense/paged tables described below. The F-48e hard `ram` cap, admission,
> doctor and memory partition are unchanged.

## 0. Summary

Option C (explicit managed paging over ordinary files with a bounded CLOCK
cache) is **feasible and fast** for the dominant dense A=24 twist address-round
tables: on credit-transfer `T=262,144`, paging 768 MiB of dense `hist`/`vtab`
tables through a bounded 256 MiB cache costs **1.02–1.09× local in-memory wall**
and **0.85–0.90× the 8 GB-box mmap+cgroup reference**, with **byte-identical
proofs** (`9d0871ad…0a41ba1c`) and `zks verify OK` across all 10 cache/block/
policy configurations. On batch `T=2^20`, a paired A/B at 256/512 MiB cache
costs **1.005–1.008× local in-memory wall** and **0.85× the 8 GB-box cgroup
reference**, with byte-identical proofs (`8cc3689c…4ff64d9`). Peak RSS is
deterministically bounded by `non-paged live + cache budget + small fixed
overhead`; no cgroup is needed to bound the cache buffers.

The condition: our probe pages the **streaming** dense tables only. Access
characterisation shows the remaining **random-access** dense `m0_list`
(128 MiB at A=24) thrashes below a 128 MiB cache (34.4 GB read, 50.3% hit
rate, 7.53 s in the isolated model vs 134 MiB / 99.9% / 0.06 s at 256 MiB).
F-48e must therefore **pin or chunk random-access tables** rather than put
every table through one small global cache, and must migrate the remaining
~650 MiB non-paged floor to reach a true `[memory] ram` = 256–512 MiB total
budget.

## 1. Measurement host and toolchain

| item | value |
|---|---|
| host | WSL2 on Windows 11 (`6.6.87.2-microsoft-standard-WSL2`), local 12 GiB box |
| CPU | AMD Ryzen 5 5600U, 12 vCPU (6 cores / 12 threads) |
| RAM / swap | 11,961 MiB total, ~9,000 MiB available; 8 GiB swap; `/dev/sdd` ext4 |
| toolchain | `rustc 1.100.1 (20ddd0171 2026-11-25)`, `cargo 1.100.1`; no `clang` on this host |
| bundles (reused, exact F-48 hashes) | `ct.zks` 16,096,507 B `28257980…9f01`; `batch.zks` 20,139,175 B `4765f61c…5566`; `echo.zks` 138,661 B `c7f4210f…ecbd` |
| env | `RAYON_NUM_THREADS=1 MALLOC_ARENA_MAX=1`, fixed seed `00010203…1e1f`, `--scratch 0` (pure anonymous RAM for non-paged allocations) |
| cgroup v2 | `cgroup2` mounted with `memory` controller, **not delegated** to user manager: `systemd-run --user --scope -p MemoryMax=64M` did **not** enforce (200 MiB `bytearray` succeeded). Hence the 8 GB-box mmap+cgroup numbers below are the owner-supplied historical reference, not re-measured here. |

**OS page-cache caveat:** `pread`/`pwrite` still pass through the kernel page
cache (the host had ~9 GiB free RAM). What Option C bounds is the process's
own resident buffers (`VmHWM`); the kernel may retain file pages independently
and reclaim them under pressure. Deterministic RSS without an external cgroup
is the objective; disk I/O numbers are our store's `pread`/`pwrite` byte counts
(including prefetch reads and dirty writebacks), not block-device counters.

## 2. Prototype architecture (isolated / feature-gated)

- `probes/p11-explicit-paging/blockstore/` — standalone `p06-blockstore` crate:
  - `Config { ram_budget, block_bytes, prefetch, policy: Clock|Lru, dir }`.
  - Preallocates `floor(ram_budget / block_bytes)` 64-byte-aligned zeroed
    buffers (deterministic RSS = budget on first use); `(table_id, block)`
    hash index; CLOCK (with prefetched-block second chance) or LRU eviction;
    dirty writeback via `pwrite` before reuse.
  - `PagedTable<T: Copy>`: `get`, `set`, `load_range`, `store_range`,
    `fold_in_place_with` (streaming sequential halving); backing files are
    created in `scratch_dir`, `ftruncate`d sparsely, and **unlinked at open**
    (fd owns storage, zero leftover files on exit).
  - Sequential prefetch (depth 2 default) triggered after two consecutive
    sequential misses; uses only free/disposable prefetch slots so it never
    evicts demand blocks.
  - Unit tests: random/sequential roundtrip vs `Vec`, 16-round fold vs
    in-place `Vec`, bounded-cache/stat assertions (3/3 pass).
- `engine/crates/zks-memcheck/src/p06_paging.rs` — feature-gated
  (`p06-paging`) replacement for the address rounds of `rw_sumcheck_sparse`:
  the three dense `Vec<K>` tables (`hist[0..np]`, `vtab`, 768 MiB at A=24) are
  replaced by `PagedTable<K>`; transcript, field arithmetic and proof bytes are
  unchanged. A `#[cfg(feature = "p06-paging")]` early return in
  `twist_prover.rs` selects it; default `zks` builds compile the original path.
  Configuration via probe-only env vars `ZKS_P06_RAM`, `ZKS_P06_BLOCK`,
  `ZKS_P06_PREFETCH`, `ZKS_P06_POLICY`, `ZKS_P06_DIR`, `ZKS_P06_STATS`.
- `probes/p11-explicit-paging/bench.py` + `show.py` + `extract_vk.py` +
  `blockstore/src/bin/access_model.rs` — benchmark driver, log inspector and
  synthetic access-pattern replay; raw logs + `results/matrix.tsv` committed.

## 3. Reference / baseline numbers

| workload (A=24) | source | wall | peak RSS | proof sha256 | verify |
|---|---|---:|---:|---|---|
| credit-transfer T=262,144 | 8 GB box in-memory (P-03/F-40 reference, owner-supplied) | 41.17 s | 2,374 MiB | `9d0871ad…0a41ba1c` | OK |
| credit-transfer T=262,144 | 8 GB box mmap+cgroup 450 MiB (owner-supplied) | 64.41 s | 448 MiB | same | OK |
| credit-transfer T=262,144 | **this host, in-memory** (`--ram 1536m --scratch 0`) | **53.07 s** | **1,401.8 MiB** | `9d0871ad…0a41ba1c` | OK |
| batch T=2^20 | 8 GB box in-memory (F-44 reference, owner-supplied) | 141.17 s | 2,002 MiB | `8cc3689c…4ff64d9` | OK |
| batch T=2^20 | 8 GB box mmap+cgroup 512 MiB (owner-supplied) | 228.13 s | 512 MiB | same | OK |
| batch T=2^20 | **this host, in-memory** (`--ram 2560m --scratch 0`) | **183.12 s** | **2,010.8 MiB** | `8cc3689c…4ff64d9` | OK |

Local in-memory `ram_peak_live_bytes`: credit-transfer 1,324,816,964 B and
batch 1,785,702,711 B — exact matches to F-40/F-44, confirming the workload
and prover state are identical to the declared-host evidence.

## 4. Paged prototype measurements — credit-transfer (T=262,144)

All rows: `p06-paging` binary, proof 471,270 B sha256
`9d0871ad5263aef7c1ce6d5b709a48e55521419d78cd84c8685b7ea90a41ba1c`,
`zks verify OK`. `cache` is the bounded `p06-blockstore` RAM budget; `RSS` is
`VmHWM` (includes the non-paged F-48 anonymous heap, ~1,040–1,047 MiB here).
`read` / `write` are paged-table `pread` / `pwrite` bytes (two twisted
instances: register twist + RAM twist).

| cache | block | prefetch | policy | wall (s) | VmHWM (MiB) | read (MB) | written (MB) | hit rate | proof / verify |
|---:|---:|---:|---|---:|---:|---:|---:|---:|---|
| in-mem | — | — | — | 53.07 | 1,401.8 | 0 | 0 | — | `9d0871ad…` / OK |
| 16 MiB | 256 KiB | 2 | CLOCK | 54.96 | 1,111.2 | 4,096.0 | 1,054.6 | 34.4% | identical / OK |
| 64 MiB | 256 KiB | 2 | CLOCK | 56.91 | 1,111.2 | 3,672.9 | 978.8 | 41.6% | identical / OK |
| 256 MiB | 256 KiB | 2 | CLOCK | 57.69 | 1,303.2 | 2,522.1 | 676.6 | 61.7% | identical / OK |
| 448 MiB | 256 KiB | 2 | CLOCK | 64.03* | 1,495.2 | 2,099.2 | 408.9 | 76.6% | identical / OK |
| 512 MiB | 256 KiB | 2 | CLOCK | 53.99 | 1,559.5 | 1,919.4 | 439.6 | 78.4% | identical / OK |
| 256 MiB | 64 KiB | 2 | CLOCK | 54.56 | 1,280.4 | 2,518.1 | 672.5 | 55.7% | identical / OK |
| 256 MiB | 1 MiB | 2 | CLOCK | 57.21 | 1,368.4 | 2,629.8 | 766.5 | 79.3% | identical / OK |
| 256 MiB | 256 KiB | 0 | CLOCK | 57.11 | 1,303.0 | 2,553.5 | 676.6 | 59.0% | identical / OK |
| 256 MiB | 256 KiB | 2 | LRU | 56.90 | 1,302.7 | 2,753.8 | 810.3 | 57.9% | identical / OK |

\* 448 MiB wall 64.03 s is a host-noise outlier; the earlier identical config
measured 54.72 s. The stable band for all configs is **54–58 s**, i.e.
**1.02–1.09× local in-memory** and **0.84–0.90× the 8 GB-box cgroup reference
(64.41 s)**. RSS scales exactly as `fixed non-paged floor (~1,047 MiB) +
cache budget + ~1.5 * block_bytes` scratch buffers, confirming bounded buffers.

**Prefetch effect** (256 MiB / 256 KiB): depth 2 vs 0 reduces read I/O
2,553.5 → 2,522.1 MB, raises hit rate 59.0% → 61.7%, wall 57.11 → 57.69 s
(within noise; earlier paired run 58.17 → 55.61 s). Prefetch is a small
positive for sequential streams, not a dominant factor.

**Policy / block size:** CLOCK beats LRU on I/O (2,522 vs 2,754 MB read).
64 KiB and 256 KiB blocks give nearly identical I/O; 1 MiB blocks raise hit
rate (79.3%) but also fixed scratch-buffer overhead and wall. **256 KiB is the
sweet spot** (1024 slots at 256 MiB; 4 KiB page multiple; syscalls amortized).

## 5. Paged prototype measurements — batch (T=2^20)

Paired A/B (three runs back-to-back, no concurrent jobs on the host), all with
`--ram 2560m --scratch 0`, `p06-paging` binary for the two paged rows:

| cache | block | prefetch | policy | wall (s) | VmHWM (MiB) | read (MB) | written (MB) | hit rate | proof / verify |
|---:|---:|---:|---|---:|---:|---:|---:|---:|---|
| in-mem | — | — | — | 193.11 | 2,011.1 | 0 | 0 | — | `8cc3689c…` / OK |
| 256 MiB | 256 KiB | 2 | CLOCK | 194.02 | 2,011.4 | 2,522.1 | 676.6 | 65.5% | identical / OK |
| 512 MiB | 256 KiB | 2 | CLOCK | 194.57 | 2,265.6 | 1,919.4 | 439.6 | 80.5% | identical / OK |

The two paged rows are **1.005× / 1.008× local in-memory wall** and **0.85× the
8 GB-box mmap+cgroup reference (228.13 s)**; I/O and hit rates are identical to
the credit-transfer RAM twist (same 768 MiB dense address tables, two
invocations per proof). `ram_peak_live_bytes = 1,785,702,711` for all three rows
(exact F-44 match). Note that VmHWM at 256 MiB cache does not rise above the
in-memory peak (the cache buffers fall within the non-paged peak RSS envelope);
at 512 MiB it rises by ~254 MiB, consistent with the bound `non-paged floor +
cache budget`.

**Host-noise disclosure:** additional unpaired runs of the *same* batch configs
gave 178.09 / 172.39 / 245.71 s (in-mem / 256 / 512) and 327.94 s for a second
512 MiB run, with byte-identical `pread`/`pwrite` counters and proof hashes.
This is shared-WSL2 host jitter, not cache-size sensitivity; the paired A/B
above is the defensible comparison. No configuration approaches 2× the cgroup
reference.

## 6. Proof identity evidence

- credit-transfer (`T=262,144`): 10/10 paged configurations + local baseline
  produce 471,270 B proof sha256
  `9d0871ad5263aef7c1ce6d5b709a48e55521419d78cd84c8685b7ea90a41ba1c`,
  byte-identical to the 8 GB-box P-03/F-40/F-48 baseline; `zks verify OK`.
- credit-transfer-batch (`T=2^20`): local baseline + 256 MiB and 512 MiB paged
  runs all produce 569,142 B proof sha256
  `8cc3689cc1609f34dbbd47fa669a223be2473f1144dd624665f85c8e04ff64d9`,
  byte-identical to the 8 GB-box F-44/F-48 baseline; `zks verify OK` on every
  run.
- Backing files are unlinked immediately at creation; `~/.zksandbox/tmp/p06`
  is empty after each run; `[host-memory] live_bytes=0`, `failures=0` on all
  runs. Feature-gated code does not alter any transcript message, challenge,
  commitment or proof field; the sequential pair scan uses exact `K` field
  arithmetic (order-independent), matching the parallel in-memory fold.

## 7. Access-pattern characterisation

### 7.1 Real paged-table statistics (credit-transfer, 256 MiB / 256 KiB)

Two `rw_sumcheck_address_rounds` invocations per proof:
- register twist (`a=6`, nk=64, 4 small tables): 4 blocks, ~1,048,576 B read,
  hit rate 99.1%, zero evictions — too small to page in production (skip).
- RAM twist (`a=24`, nk=2^24, `hist[0..1]` + `vtab`, 768 MiB): ~2.52 GB read,
  ~0.68 GB written, 9,111 misses / 14,650 hits, 510 prefetch hits, 2,581
  dirty writebacks. Access is **strictly sequential** in the pair scan
  (`2i, 2i+1`) and in the 24 streaming `bind_low_in_place` folds; sparse
  initialization writes are ascending-key order (counting sort / `WriteLog`
  active list), so even the "random address" phase is sequential in memory.

### 7.2 Synthetic replay of the other large tables (A=24, T=262,144)

`access_model` replays exact loop shapes from `prove.rs`/`twist_prover.rs`
with `p06-blockstore` (u64 elements, same byte volumes). Raw TSVs in
`probes/p11-explicit-paging/results/access_model_{64,256,512}_256.tsv`.

| loop shape (byte volume) | cache | read (MB) | written (MB) | hit rate | wall (s) | verdict |
|---|---:|---:|---:|---:|---:|---|
| trace 2-pass sequential (16 MiB) | 64/256/512 | 16.8 | 0 | 97.9% | ~0.00 | pure stream; tiny cache suffices |
| `m0_list` seq build + T random reads (128 MiB) | 64 | **34,450** | 134 | **50.3%** | **7.53** | **thrashes — pin or chunk** |
| `m0_list` (128 MiB) | 256 / 512 | 134 | 0 | 99.9% | 0.06 | needs ≥128 MiB pinned window |
| component witness `bind_low` 18 rounds (64 MiB) | 64/256/512 | 67 | 0 | 93.8% | 0.02 | pure stream |
| 3 × 128 MiB twist address rounds, 24 rounds | 64 | 1,904 | 723 | 98.7% | 1.26 | sequential; works at 64 MiB |
| same | 256 | 872 | 470 | 99.4% | 1.06 | fewer writebacks |
| same | 512 | 403 | 0 | 99.8% | 0.69 | full working set fits |

### 7.3 Per-table classification and ideal block size

| table / phase | footprint (A=24) | access | ideal block | paging risk |
|---|---:|---|---|---|
| execution trace `Vec<TraceRecord>` | 64 B × T = 16 MiB @2^18, 64 MiB @2^20 | sequential write, 2–3 sequential reads | 64–256 KiB | low |
| dense `m0_list` / `state` | 128 MiB + 8 B × T | sequential build, T pseudo-random reads, sequential `vtab` build | 256 KiB, **pinned ≥128 MiB** | **high if cache <128 MiB** |
| twist `hist` / `vtab` (F-40 compacted) | 3 × 256 MiB = 768 MiB | ascending-key sparse init, sequential pair scan + 24 streaming folds | **256 KiB** | low (measured) |
| `w` component witness + `g` commit | ~64 MiB @2^18; `g` = 2 MiB (`ell=24`) | sequential / halving sumcheck folds | 64–256 KiB | low |
| Shout plan columns | ~496 MiB @2^20 | sequential build & read; dropped after shout | 256 KiB | low (needs exact capacity reservation) |
| PCS open tables | 64 MiB transient | strided / queried-column reads | 64–256 KiB | low–medium |

**No table in the paged path exceeds 2× the cgroup reference**; the only
algorithmic-chunking requirement is `m0_list` random access when the cache is
below 128 MiB (either pin the 128 MiB window or pre-sort/reorder accesses by
address as in `WriteLog`, which makes them sequential).

## 8. Risks and limitations

1. **OS page cache:** `pread`/`pwrite` still fill kernel page cache; our bounded
   buffers control process RSS, not total host memory. On a real constrained
   box, file-backed pages are reclaimable (unlike `MAP_SHARED` dirty anon-like
   spill), but writeback latency under memory pressure is unmeasured here.
2. **No cgroup enforcement on this host:** user cgroup delegation is absent, so
   the mmap+cgroup reference numbers are the owner-supplied 8 GB-box values;
   direct Option-C vs cgroup A/B on the same box remains to be done in F-48e.
3. **Partial migration:** only the dense twist address tables are paged
   (768 MiB); ~1,047 MiB non-paged floor remains on the F-48 anonymous RAM
   budget. Thus `VmHWM` here is ~1,111–1,560 MiB, **not** ≤256/448/512 MiB
   total. Achieving a true `[memory] ram` = 256–512 MiB total requires
   migrating the remaining tables in F-48e.
4. **Single-thread probe:** `RAYON_NUM_THREADS=1`; the paged path replaces the
   parallel fold with a sequential scan (exact field arithmetic, so proofs are
   identical). Multi-threaded block-store contention/prefetch interaction is
   untested.
5. **Random-access thrashing:** shown quantitatively for `m0_list` below a
   128 MiB cache; naive global paging of all tables at small budgets would
   violate the 2× wall rule.
6. **Portability:** `p06-blockstore` uses `std::os::unix::fs::FileExt`;
   Windows (F-42) needs `std::os::windows::fs::FileExt` or equivalent.
7. **Crash / concurrency semantics:** unlinked backing files are process-local
   and ephemeral; no persistence/restart or multi-process sharing is claimed.

## 9. Recommendation and F-48e migration plan

**Recommendation:** adopt Option C with a **256 MiB baseline bounded cache**
(448–512 MiB for T=2^20 / headroom), **256 KiB blocks**, **CLOCK with
prefetch depth 2**. Partition the budget by access class rather than one global
LRU: **128 MiB pinned random window** (`m0_list` at A=24), **64–96 MiB
streaming twist**, **32–48 MiB witness/commit/PCS streams**, plus ~16 MiB
fixed scratch overhead. Skip paging small twist instances (`a=6`); share one
bounded store across tables/phases so peaks do not stack.

| slice | work | effort |
|---|---|---:|
| F-48e.1 | Promote `p06-blockstore` to a maintained crate (`zks-paged`): typed `PagedTable<T>`, error handling, Windows `FileExt`, stats/telemetry, unit + crash tests | 2–3 d |
| F-48e.2 | Wire `[memory] ram` to cache capacity; replace F-48 `MAP_SHARED` scratch spill with explicit paged tables; recalibrate `prover_budget` admission + `doctor` stats | 2 d |
| F-48e.3 | Migrate dense twist `hist`/`vtab` (probe code already proven, ~150 LOC) and `m0_list` with pinned window / address-sorted access | 2–3 d |
| F-48e.4 | Migrate trace, component witness `w`, `g` commit, Shout plan columns, PCS open tables; phase-aware budget partition | 2–3 d |
| F-48e.5 | A/B on 8 GB box under `MemoryMax` (256/448/512 MiB), proof identity + `zks verify`, docs/spec/changelog | 2 d |
| **total** | | **10–13 engineer-days (~2.5–3 weeks)** |

A minimal F-48e (only twist address tables + config wiring, leaving the
~1 GiB floor on anonymous RAM) is ~5–6 days and already delivers byte-identical
proofs with deterministic cache bounds; full `[memory] ram` enforcement needs
the complete migration.

## 10. Housekeeping

- **Box:** no external 8 GB box was reachable or woken in this session; all
  measurements ran on the local WSL2 12 GiB host. If the 8 GB box is awake,
  suspend it on the owner side (`sleep box`); no box was left running by this
  probe.
- **Commits:** `a85f542c09a8145f1bd66e729c7763aaa916560e0034008cfd8465e3100f6f16`
  on `develop` (probe-only; default `zks` build verified clean, `cargo build
  --release -p zks --offline` PASS; `p06-blockstore` 3/3 unit tests PASS).

## 11. F-48e.1 — promoted maintained crate `zks-paged` (2026-12-25)

The P-11 probe blockstore is promoted into the engine workspace as
`engine/crates/zks-paged` (no production wiring; default `zks` build/proofs/
receipts/images unchanged). Probe files in `probes/p11-explicit-paging/` remain
intact with their draft `p06-*` crate/feature/log names so historical logs and
`run_bench.sh` stay reproducible; `engine/crates/zks-memcheck/Cargo.toml`'s
optional `p06-blockstore` dependency path was updated to the renamed probe
directory (`probes/p11-explicit-paging/blockstore`) so default and feature-gated
workspace builds resolve.

### API

- `Config { cache_bytes, block_bytes, prefetch, policy, scratch_dir, tag }` with
  defaults `cache_bytes = 256 MiB`, `block_bytes = 256 KiB`, `prefetch = 2`,
  `policy = Policy::Clock`, `scratch_dir = <temp>/zks-paged`. `cache_bytes` is
  the cache-only resident-buffer budget (`[zks-paged] ... cache_bytes=...` in
  stats), not total `[memory] ram`; the retained `p06-blockstore` probe still
  uses its draft `ram_budget`/`cache_budget_bytes` names for reproducibility.
- `Policy::{Clock, Lru}`; CLOCK hand and LRU `stamp` tick are deterministic
  functions of access order and slot layout (no wall clock, address-dependent
  policy, or HashMap iteration order).
- `BlockStore::new(cfg) -> Result<BlockStore, PagedError>` (shared bounded
  cache, cheap `Clone`); `table::<T>(len_elems, tag) -> Result<PagedTable<T>>`;
  `config`, `stats`, `capacity_blocks`, `cached_blocks`, `try_stats_line`
  (`[zks-paged]` telemetry).
- `PagedTable<T: Copy + Send + Sync + 'static>` with `len`, `is_empty`,
  `get`, `set`, `load_range`, `store_range`, `fold_in_place_with` (all fallible,
  returning `Result`). Requires `align_of::<T>() <= 64`, `block_bytes %
  size_of::<T>() == 0`, and an all-zero-bit valid representation for `T`.
- `PagedError::{Budget, Io, Space, Refusal}` with `from_io` classifying
  `ENOSPC`/`EDQUOT` as `Space`, `Display`/`Error` impls; no panics on
  configuration, range, I/O or space failures.
- Unlinked-at-open backing files (`create_new` + sanitized crash-safe
  `zks-paged-<pid>-<tid>-<tag>-<seq>.bin` naming + immediate `remove_file`),
  so no leftover files exist after drop or after a crash past open.
- File-ext abstraction: `read_at`/`write_at` use `std::os::unix::fs::FileExt`
  on Unix; `#[cfg(windows)]` hooks return `PagedError::Refusal` with an F-42
  TODO for `std::os::windows::fs::FileExt::{seek_read, seek_write}`. **No
  Windows support is claimed.**

### Verification (12 GiB WSL2 host)

- `cargo test --offline -p zks-paged` — **14 passed** after F-48e.1b (2 unit +
  12 integration; was 13 = 2 + 11 at F-48e.1):
  random/sequential roundtrip vs `Vec`, CLOCK+LRU fold equivalence (16 rounds),
  bounded-cache/stat assertions, budget/alignment/range refusals, unlinked
  files/no leftovers after drop, reopen/cleanup, crash-safe temp naming,
  deterministic repeated stats, and scaled `m0_list` random-access thrash test
  (4-block cache reads >4× table vs full-window cache 0 random-phase reads,
  proving the pinned-window requirement for F-48e.2/.3).
- `cargo build --offline --release -p zks` — default binary unchanged.
- `cargo run --offline --release -q -p zks-paged --bin access_model -- 64 256 2`
  reproduced the P-11 access shape: `m0_random_T_reads` 34.45 GB read /
  50.3% hit / 7.70 s, `twist_3x128m_24r` 1.90 GB read / 98.7% hit,
  `trace_seq_2pass` 16.8 MB read / 97.9% hit.

### Concerns before F-48e.2 (config/budget wiring)

1. **OS page cache:** `pread`/`pwrite` bound process buffers (`VmHWM`), not
   kernel file-page cache; reclaim under host RAM pressure is unmeasured.
2. **Pinned random window:** `m0_list` at A=24 (128 MiB) must get a pinned
   window ≥128 MiB or address-sorted access; F-48e.2 must partition `[memory]
   ram` accordingly.
3. **Non-paged floor / small allocations:** F-48's mmap manager and <1 MiB
   allocations remain interim until F-48e.4; no hard total-RSS claim yet.
4. **Windows:** F-42 hook only; no Windows support claimed.
5. **Concurrency:** one `Arc<Mutex<Inner>>` serializes all `BlockStore` and
   `PagedTable` operations; parallel folds contend on the global lock. Accepted
   until F-48e.3 measures the effect and decides on partitioned stores.


## F-48e.1b — review cleanups / contract clarifications (2026-12-25)

- `zks-paged` `Config.ram_budget` → `cache_bytes` (stats key
  `cache_budget_bytes` → `cache_bytes`) so the cache portion is never confused
  with total `[memory] ram` = cache + non-paged live + pinned window + fixed
  overhead. OS page cache for `pread`/`pwrite` is kernel-managed, reclaimable,
  outside `ram`; F-48e.5 measures with/without cgroup. Defaults unchanged (256 MiB
  cache, 256 KiB blocks, prefetch 2, CLOCK). Probe `p06-*` names/logs retained.
- `// SAFETY:` comments added on every `unsafe` block (`AlignedBuf` alloc/slice/
  dealloc and `Send`/`Sync`, unaligned `read_unaligned`/`write_unaligned`,
  range byte-view casts, `zero_vec` `set_len`); `PagedTable<T>` bounds
  (`Copy + Send + Sync + 'static`, `align_of::<T>() <= 64`, all-zero-bit valid,
  `block_bytes` a multiple of `size_of::<T>()`) documented in crate and type
  docs; `Arc<Mutex<Inner>>` serialization and expected parallel-fold contention
  documented as accepted pending F-48e.3 measurement.
- Verification: `cargo test --offline -p zks-paged` 14 passed (new
  `config_and_stats_name_cache_bytes_not_total_ram` coverage);
  `cargo build --offline --release -p zks` unchanged; `vector-runner` 102/102;
  V-05 mandatory 10/10 (F-05b/P-02 gated/not counted). No production wiring,
  behavior change, or proof/receipt/image/wire change.

## F-48e.2 — `[memory] ram` partition constants, admission and doctor (2026-12-25)

Target partition published as code constants in
`compiler/crates/zkvm-receipt/src/prover_budget.rs` (`RamBudgetPartition`,
`RandomAccessMode`, `recommended_ram_bytes`) and used by both
`zks_sdk::preflight_memory_pool` and `zks doctor`; `zks-paged` itself is still
not wired into the production prover (F-48e.3/.4).

```text
X = [memory] ram = fixed_floor + pinned_random_window + cache_streams
fixed_floor          = 16 MiB (also covers m0_list for A<=20)
pinned_random_window = 8 * 2^A bytes for A in 21..=28 under raw random access
                       (m0_list: Vec<u64> of 2^A entries):
                       A=22 32 MiB, A=23 64 MiB, A=24 128 MiB,
                       A=25 256 MiB, A=28 2 GiB; 0 for A<=20 or planned
                       address-sorted/chunked access (F-48e.3, not yet available);
                       A>28 is refused as outside the model
cache_streams        = X - fixed_floor - pinned_random_window >= 112 MiB
                     = zks-paged::Config.cache_bytes (cache portion only)
twist_streams        = clamp(2/3 * cache_streams, 64 MiB, cache_streams - 48 MiB)
other_streams        = cache_streams - twist_streams >= 48 MiB
minimum ram          = 128 MiB + 8 * 2^A (256 MiB at A=24, 2176 MiB at A=28)
recommended ram(T)   = 128 MiB + 8 * 2^A + 48 MiB * max(0, log2(T) - 16)
                       -> A=24: 256 MiB at T=2^16, 448 MiB at T=2^20
                          A=28: 2176 MiB at T=2^16, 2368 MiB at T=2^20
```

At the A=24 256 MiB baseline: 16 + 128 + 64 twist + 48 other. OS page cache for
`pread`/`pwrite` is kernel-managed/reclaimable and outside `ram`; `scratch` is
disk backing and cannot host the pinned window or streaming caches.

- **Admission:** the legacy calibrated `ram + scratch` logical footprint gate
  stays in force; additionally pre-proof admission refuses cleanly when `ram`
  cannot hold `fixed_floor + pinned_window + 112 MiB` (out-of-model failure,
  "ram partition too small", hint "increase [memory] ram or reduce RAM needs",
  no proof/receipt). Example: `ram=128m,
  scratch=2g` passes the old 2.12 GiB pool check for small scripts but is
  refused by the new RAM-partition gate. (At F-48e.2 address-sorted/chunked
  access was only a future option; F-48e.3 implements it — see the next
  section.) Invalid padded `T` and A>28 are reported as input-validation
  errors, not budget refusals.
- **`zks doctor`:** prints `budget partition: PASS` (or `WARN`) with the concrete
  split and minimum/recommended `ram`, plus an explicit non-fatal
  `hard resident cap: WARN (interim F-48 manager ...)`; the F-51
  `memory fit` minimum-pool WARN is retained. Do not advertise `ram` as a hard
  total RSS cap until F-48e.4/.5.
- **Verification:** `cargo test --offline -p zkvm-receipt` (partition formulas +
  refusal), `cargo test --offline -p zks-sdk` (pool admission),
  `cargo test --offline -p zks --test cli` (doctor partition/precedence/refusal,
  proof identity), `cargo test --offline -p zks-paged` 14/14; vector-runner
  102/102, f16-gc-gate PASS, V-05 mandatory 11/11; `verifier.wasm` sha256
  `3e1f19c3…` unchanged. No proof/receipt/image/wire or guest
  `run_memory_limit` change.

## F-48e.3 — migrate dense twist tables + `m0_list` (2026-12-25)

Production bounded paging for A>=24 (A in 24..=28) in `zks-prover` /
`zks-memcheck` using the maintained `zks-paged` crate (`engine/crates/zks-paged`)
— no probe dependency, default build always on; A<=23 stays in memory.

### Wiring and policy

- `zkvm-receipt`/`zks-paged` are optional dependencies of `zks-memcheck`,
  enabled only by its `prover` feature; the verifier build (no `prover`)
  keeps its dependency graph and `verifier.wasm` byte-identical
  (`3e1f19c3…`).
- `zks_paged::configure_prover` receives the resolved `[memory] ram` +
  `scratch_dir` from `hostmem::init`. At A>=24 the twist paging store is
  created with `cache_bytes = cache_streams` from the F-48e.2 partition
  (`ram - fixed_floor - pinned_window`; 112 MiB at ram=256 MiB, 304 MiB at
  448 MiB, 368 MiB at 512 MiB; 880 MiB at default 1 GiB), 256 KiB blocks,
  CLOCK, prefetch 2, backing files under `<scratch_dir>/zks-paged` (unlinked).
  Allocation is tied to the partition/config, never a hard-coded 256 MiB.
- **`m0_list` policy (measured choice):** `m0_list` is `2^A` `u64` words
  (`8 * 2^A` bytes; 128 MiB at A=24). If `ram >= fixed_floor + 8*2^A + 112 MiB`
  (A=24: **256 MiB**), mode=`Pinned`: `m0_list` remains the resident dense
  `Vec<u64>` (the F-48e.2 pinned random window) and twist uses
  `cache_streams`. Below that threshold (down to 128 MiB at A=24), mode=
  `AddressSorted`: no pinned window; `m0_list` is a `PagedTable<u64>` with a
  16 MiB streaming cache (`min(16 MiB, cache_streams/4)`) and twist gets the
  rest (96 MiB at ram=128 MiB). `WriteLog`, the witness `Inc` replay, and
  `M_0~` evaluation all read `m0_list` in ascending key order with bounded
  sequential `load_range` chunks, so there is no 34 GB random-read thrash
  (P-11 access model). Admission (`preflight_memory_pool`) uses `Pinned` if
  it fits, else `AddressSorted`; below 128 MiB at A=24 it refuses cleanly.
- Dense twist address tables `hist[0..p+1]` and `vtab` (`3 * 2^A K` = 768 MiB
  at A=24) are `PagedTable<K>` using the same `rw_sumcheck_sparse` address-round
  arithmetic/transcript; the rest of `twist_prove` (cycle rounds, Val, Inc,
  final memory) is unchanged and operates on the same sparse data.
- `[zks-paged]` stats lines (from the single shared store, tag `twist`) are
  printed with `ZKS_PAGED_STATS=1`; sorted `m0_list` and (F-48e.4 partial)
  Shout plan columns live in that same store, so there is no separate
  `m0-sorted` store/telemetry line. The in-memory A/B switch is
  `ZKS_PAGED_TEST_DISABLE=1`, honored **only** in binaries built with the
  non-default `test-policy-switch` Cargo feature (on `zks-memcheck`, passed
  through `zks-prover`/`zks-sdk`/`zks`); default release builds compile the
  check to `false`, so no environment variable can silently disable paging in
  a release path. `f48e3-paging-gate.mjs` builds its own switch-enabled
  release binary and asserts the baseline emits no `[zks-paged] mode=` line.
- `zks_paged::configure_prover` is process-global and **first-call-wins** (the
  `hostmem::init` call at startup installs the resolved `ram`/`scratch_dir`);
  later calls are ignored, so a long-lived process needing different memory
  config must start fresh. `paged::plan(a)` caches a **single active plan**
  (`Arc<PagingPlan>`; F-48e.4 review): A<24 returns `None` without poisoning a
  later A>=24 proof, and switching A evicts/drops the old plan and its
  `BlockStore` cache so only the active plan's store/cache is live (regression
  test `f48e3_plan_cache_is_single_active_and_not_poisoned_by_small_a`).
  Callers hold the returned `Arc` for their proof lifetime.
- `zks doctor` now shows the effective access mode (`raw-random` vs
  `address-sorted`) and partition split (m0 sorted stream 16 MiB when sorted),
  keeps the interim `hard resident cap: WARN`, and warns below 128 MiB
  (address-sorted minimum) or below the F-51 pool minimum.

### Measurements (12 GiB WSL2 host; same binary, `--scratch 2g`)

`node compiler/tools/f48e3-paging-gate.mjs` runs compile + prove for
credit-transfer (`T=262,144`, bundle `image_id 13472f0c…`, proof 467,670 B
sha256 `0e70358d43a15e77786b6b6a8e209e89bd5de8c46c8ac616922ed134fcbe9985`)
and credit-transfer-batch (`T=1,048,576`, bundle `image_id 57998dfb…`, proof
569,414 B sha256 `6dab38600420dd16766d9eb59fce3f5ccd91aacd24b81f0da3fbb998844f38ea`),
comparing each paged run's proof sha256 against the same-binary in-memory
proof (`ZKS_PAGED_TEST_DISABLE=1` test-feature build, `--ram 1g`); all rows are byte-identical
(credit-transfer and batch base proofs were also confirmed identical to
commit 8d9ccae before this slice).

| workload | ram | m0 mode | twist cache | peak RSS | wall | proof |
|---|---:|---|---:|---:|---:|---|
| credit-transfer T=262,144 | in-memory (1g, no paging) | - | - | 1,424.0 MiB | 21.40 s | `0e70358d…` |
| credit-transfer | 256 MiB | Pinned | 112 MiB | 1,244.5 MiB | 31.25 s | `0e70358d…` |
| credit-transfer | 448 MiB | Pinned | 304 MiB | 1,439.2 MiB | 29.38 s | `0e70358d…` |
| credit-transfer | 512 MiB | Pinned | 368 MiB | 1,497.4 MiB | 30.65 s | `0e70358d…` |
| credit-transfer | 128 MiB | AddressSorted | 96 MiB (+16 MiB m0) | 1,258.9 MiB | 32.99 s | `0e70358d…` |
| batch T=1,048,576 | in-memory (1g, no paging) | - | - | 2,047.8 MiB | 56.85 s | `6dab3860…` |
| batch | 256 MiB | Pinned | 112 MiB | 2,204.1 MiB | 69.92 s | `6dab3860…` |
| batch | 448 MiB | Pinned | 304 MiB | 2,392.1 MiB | 72.85 s | `6dab3860…` |
| batch | 512 MiB | Pinned | 368 MiB | 2,456.8 MiB | 68.80 s | `6dab3860…` |

(Twist stats e.g. credit-transfer @256 MiB: `block_reads=12834
dirty_writebacks=3538 evictions=12386 bytes_read=3,364,356,096`; @512 MiB:
`evictions=6651 bytes_read=2,129,395,712`; address-sorted 128 MiB m0-sorted
`bytes_read=268,959,744 block_reads=1026 dirty_writebacks=512` — no thrash.
(This F-48e.3 table predates the F-48e.4 partial single shared store; the
m0-sorted separate-store telemetry was superseded below.)
RSS is still well above `ram`: measured residual above `ram` is
**~985–993 MiB** for credit-transfer pinned (1,244.5−256, 1,439.2−448,
1,497.4−512; second accepted gate run 988.0/992.7/987.3), **~1,131–1,135 MiB**
for credit-transfer at 128 MiB address-sorted (second run 1,134.4), and
**~1,914–1,948 MiB** for batch (2,204.1−256, 2,392.1−448, 2,456.8−512; second
run 1,948.4/1,926.5/1,914.4).
The residual is the non-paged trace/w/g commit/Shout/PCS tables plus the
legacy F-48 mmap spill (not yet migrated, as P-11 predicted). Batch paged
peak (2,204.1 MiB) is slightly **above** its in-memory baseline (2,047.8 MiB)
because the non-paged tables spill through the F-48 mmap manager with a
smaller RAM tier while the paging cache holds its bounded buffers; retiring
that overlap and tightening the residual is F-48e.4/.5 work. `ram` is
therefore **not** a total hard RSS cap yet; that claim remains blocked on
F-48e.4/.5.)

### Gate and verification

- `node compiler/tools/f48e3-paging-gate.mjs`: **F48E3 PAGING PASS** (7 paged
  prove runs + 2 in-memory prove baselines + 1 full `zks run` prove+verify on
  the address-sorted 128 MiB path; proof identity, `[zks-paged]` stats/eviction
  tokens, mode/cache thresholds, m0 read bound (after F-48e.4 partial: shared
  store `bytes_read < 6 GiB` + post-Shout `tables_created` check), peak RSS
  <= `ram` + measured-residual allowance with 64 MiB margin (F-48e.3 values
  CT pinned 1,056 / sorted 1,195 / batch 2,012 MiB; F-48e.4 partial tightened
  to 674 / 812 / 2,014 MiB); plus a per-row regression guard against the
  previous accepted peak RSS + 128 MiB). The gate builds a
  `test-policy-switch` release binary for its A/B baseline and asserts no
  `[zks-paged] mode=` line on the in-memory baseline. Second accepted gate run
  (tightened thresholds, post-review): `ct-p256 1244.0 MiB (residual 988.0)/
  33.44 s; ct-p448 1440.7 (992.7)/31.02 s; ct-p512 1499.3 (987.3)/29.60 s;
  ct-sorted128 1262.4 (1134.4)/32.20 s; batch-p256 2204.4 (1948.4)/66.00 s;
  batch-p448 2374.5 (1926.5)/69.91 s; batch-p512 2426.4 (1914.4)/70.45 s` —
  all proof hashes identical, verify OK.
- `cargo test --offline -p zks-memcheck --features prover`: 52 passed (adds the
  single-active plan-cache regression `f48e3_plan_cache_is_single_active_and_not_poisoned_by_small_a`,
  `f48e3_m0_policy_matches_f48e2_partition_thresholds`,
  `f48e3_sorted_key_loader_handles_sparse_gaps`); `zks-paged` 14 passed;
  `zkvm-receipt` 3+8+1; `zks-sdk` 9; `zks` CLI 13; `zks-prover` unchanged
  proof bytes.
- **Known residual (F-48e.4/.5):** `paged::checked` still panics on a
  `PagedError` (disk-full/I/O mid-prove) with an `out-of-model host failure`
  message and no proof/receipt written; returning a structured host error
  requires threading `Result` through `twist_prove`, deferred to F-48e.4/.5.
- `vector-runner` 102/102; `f16-gc-gate` PASS; V-05 release gate PASS
  mandatory 11/11 (only P-02 pending); `verifier.wasm` sha256
  `3e1f19c39e9ac46a062717cf55c58edb242bca53670e86077a32f18b0ebb54a3`
  unchanged; pinned `images/js-v1` ELF/vk/image_id and `images/js-v1-gc`
  unchanged (no lowering/runtime change).
- Not in this slice: trace/w/g/commit/Shout/PCS migration and retiring the
  F-48 mmap spill (F-48e.4), same-box 8 GB A/B and hard-cap claim (F-48e.5).

## F-48e.4 — partial progress (2026-12-25; closed by F-48e.5 2026-12-30)

The remaining resident working set is large and spread across several
subsystems; work is landing in reviewed stages. **Stage 1 (this commit):**

- **One shared bounded store.** `PagingPlan` now has a single `BlockStore`
  (`store`, tag `twist`) shared across phases: twist `hist`/`vtab`, the
  AddressSorted `m0_list` (previously a separate 16 MiB store/cache), and the
  Shout plan columns. The real cache capacity is
  `store.config().cache_bytes = cache_streams` (112 MiB at ram=256 MiB, 304 /
  368 MiB at ram=448/512 MiB, 880 MiB at 1 GiB; 112 MiB at sorted ram=128 MiB).
  The `twist_cache_bytes` / `m0_cache_bytes` fields (and the `budget partition`
  line in `zks doctor`) are **virtual telemetry partitions of that one shared
  cache**, never separate caches; caches never stack.
- **Table release (stage-1 review fix, no leak).** `PagedShoutTable` owns
  `Vec<PagedTable<K>>` (no `Box::leak`). `zks-paged` adds
  `PagedTable::release` / `Drop` and `BlockStore::drop_table(tid)` +
  `active_tables()`: release closes the backing file, invalidates and frees
  cache slots for that `tid`, removes the table entry and reuses the slot for
  later tables (table array does not grow across proofs). Twist tables are
  released when the twist address-round function returns, the sorted
  `m0_list` table when the RAM-twist phase ends (`build_sorted_m0` returns an
  owned table), and Shout columns when `drop(plan)` runs after Shout.
  `f48e4_repeated_paged_builds_release_tables_and_fds` loops three in-process
  build/drop rounds asserting `active_tables()` and `/proc/self/fd` backing-fd
  counts return to baseline each round; `drop_table_releases_file_cache_and_reuses_tid`
  covers the store API directly.
- **`release()` double-drop race fix (same slice):** `PagedTable::release(self)`
  clones the store + tid, calls `drop_table` once, then `std::mem::forget(self)`
  so `Drop` cannot release the same tid a second time after another thread has
  reused it for a new live table. Deterministic regression test
  `release_does_not_drop_twice_or_disturb_reused_tid_table` (test hook allocates
  a replacement table with the reused tid between release's drop and the old
  Drop point) asserts the replacement stays live.
- **Sparse `m0` fill:** pinned `M0Storage` and sorted `build_sorted_m0` now
  zero-initialize and write only the sparse `m0` map entries instead of 2^A
  BTreeMap lookups (16.7M at A=24); CT proof hashes unchanged on both pinned
  256 MiB and sorted 128 MiB runs (`0e70358d…`, 467,670 B).
- **Shout plan columns paged.** `build_shout_plan` writes the 31 ROM columns
  (`31 * 2^rom_a * 16 B = 496 MiB` at rom_a=20, constant across T) sequentially
  into `PagedShoutTable` columns in the shared store instead of dense
  `Vec<Vec<K>>`; `shout_prove` is generic over a new `ShoutTable` trait and
  `phi_table` streams columns in 16K-element chunks (the dense slice impl is
  unchanged for A<24 / no paging / test-disable). Proof arithmetic and order
  are identical. Store telemetry is emitted after the RAM twist and after
  Shout (e.g. `tables_created=3` then `34` pinned; `4` then `35` sorted).
- **Removed the 128 MiB dense `m0` clone.** `build_witness_lean_paged` now uses
  the sparse ascending-key map for the Pinned `Slice` source too (no
  `m0.to_vec()` state copy).
- **Measured (12 GiB host, same-binary proof-identical `0e70358d…` CT /
  `6dab3860…` batch, `zks run` verify OK):**

| workload | ram | peak RSS before (F-48e.3) | peak RSS now | wall (gate) |
|---|---:|---:|---:|---:|
| credit-transfer | 256 MiB | 1,244.0–1,244.5 | **860.6–865.7** | 32.31 s |
| credit-transfer | 448 MiB | 1,439.2–1,440.7 | **1,055.1–1,056.0** | 30.96 s |
| credit-transfer | 512 MiB | 1,497.4–1,499.3 | **1,118.8–1,125.6** | 29.66 s |
| credit-transfer | 128 MiB AddressSorted | 1,258.9–1,262.4 | **875.9–882.9** | 31.35 s |
| batch | 256 MiB | 2,204.1–2,204.4 | **2,195.1–2,209.7** | 70.18 s |
| batch | 448 MiB | 2,374.5–2,392.1 | **2,361.9–2,401.9** | 74.11 s |
| batch | 512 MiB | 2,426.4–2,456.8 | **2,452.4–2,464.8** | 75.57 s |

  CT heap Shout phase peak fell 1,135.8 -> 639.8 MiB; batch Shout 1,456.2 ->
  960.2 MiB. Batch overall peak is unchanged in substance because the PCS
  open/commit vectors dominate it.
- **Gate thresholds tightened** to the measured residuals + ~64 MiB margin:
  CT pinned **674 MiB** (measured residual ~605–614 MiB), CT AddressSorted
  **812 MiB** (~748–755 MiB), batch **2,014 MiB** (~1,914–1,954 MiB; still
  includes the non-paged PCS/witness tables + mmap-spill overlap),
  plus the previous-RSS + 128 MiB regression guard; the sorted-mode thrash
  guard is now the shared-store `bytes_read < 6 GiB` / `tables_created` check.

### F-48e.4 PCS paging slice (2026-12-26)

- `zks-pcs` gains a non-default `paged` feature (optional `zks-paged`
  dependency, enabled only by `zks-prover`; `zks-verifier` and the wasm build
  graph are unchanged, `verifier.wasm` sha256 `3e1f19c3…`).
  `zks-paged` exposes a **replaceable** process-wide shared store:
  `register_shared_store` replaces the previous store and returns it (the
  caller explicitly handles/drops it), `shared_store` clones the current
  handle, and `clear_shared_store` removes the static handle. `PagingPlan`
  publishes its one `BlockStore` through this API; a later plan (different A
  or config) replaces the shared store, so PCS and all phases share the new
  store instead of PCS staying on the first store with a second cache/budget.
  `clear_shared_store` must run before scratch-dir cleanup so the static
  handle never retains stale store/tables/fds; backing files are unlinked at
  open and dropping a store closes its handles. The `paged::plan` cache is
  **single-active** (`Arc<PagingPlan>`): switching A drops the previous plan
  and its `BlockStore`/cache (verified by `Weak` upgrade check in
  `f48e3_plan_cache_is_single_active_and_not_poisoned_by_small_a`), and
  `replace_shared_store` explicitly drops the returned old store handle.
- **Concurrency model (explicit store ownership in the proof path).**
  `prove_execution` resolves `paging = paged::plan(derived.ram_a)` **once** at
  the start and holds that `Arc<PagingPlan>` for the whole proof. The proof
  passes the same plan/store explicitly to `make_m0_storage`, Twist
  (`twist_prove_with_plan` / `twist_prove_m0_with_plan`; only paged when
  `plan.partition.a == params.a`), Shout (`build_shout_plan(..., paging)` /
  `log_stats`), and PCS commit
  (`BitPCS::commit_packed_with_store(paging.as_deref().map(|p| &p.store), …)`;
  open uses the store already carried by `BitStatePacked::Paged`). No proof
  phase re-fetches `paged::plan()` and no proof phase reads
  `zks_paged::shared_store()`; the legacy global registration/`commit_packed`
  wrapper exists only for compatibility/tests. If another thread starts a
  different A, the single-active cache slot may evict this plan, but the
  in-flight proof's `Arc` keeps its plan/store/cache alive and all its tables
  are accounted to its own store (no split across two stores/budgets).
  Evidence: `zks-pcs/tests/paged.rs` explicit-store scenario while the legacy
  global store is a different store (global `tables_created` unchanged,
  explicit store released); new `zks-pcs/tests/paged_concurrent.rs` runs two
  explicit-store PCS commit/open proofs concurrently with a third store
  registered globally (that global store stays untouched, both proof stores
  release all tables, proofs byte-identical to dense); and
  `f48e4_inflight_plan_store_survives_other_a_eviction` in zks-memcheck proves
  an in-flight A=24 plan Arc stays usable/accounted in its own store while an
  A=25 plan replaces the cache/legacy global, and is dropped afterwards.
- With a registered store (`A>=24` paging active), `BitPCS::commit_packed`
  streams `pack_packed`, the level-0 coset NTT (`encode_coset_col_major`
  equivalent stage-by-stage over paged blocks), leaf hashing and every Merkle
  layer into paged tables (`PagedTree`/`PagedLevel0`). `BitPCS::open_packed`
  streams the ring-switch `p`/`a` tables and sumcheck binds, the level-0
  `f`/`eq(r)` sumcheck/folds and `columns_consuming`, then drops every table.
  Levels >= 1 remain dense (small); no shared store means the unchanged dense
  path (A<24, test-disable, verifier).
- `PagedTree::open` produces the identical deduplicated multi-path; all
  transcript absorbs/challenges and proof fields are unchanged. New
  `zks-pcs/tests/paged.rs` checks paged vs dense root, ring-switch and
  Ligerito proof byte equality (multi-level small + `r_hi >= 14` branch),
  releases all tables (`active_tables()==0`), registers store A then replaces
  it with store B and proves PCS uses B (A `tables_created==0`, both
  `active_tables==0`) before clearing the shared handle; the separate
  `zks-pcs/tests/paged_dense_fallback.rs` binary has `paged` enabled but no
  shared store and asserts the dense fallback bytes/verify.
- **Paged I/O failure policy (documented residual).** `zks-pcs/src/paged.rs`
  uses `ok()` on every `PagedError` from the store, turning I/O/space/cache/
  lock failures into an immediate abort with `"out-of-model host failure:
  zks-paged PCS operation failed: …; no proof and no receipt produced"`. This
  is deliberate: the `BitPCS`/`Pcs` methods and the sumcheck/mosaic call chain
  are infallible today, and a paged file/disk failure is an out-of-model host
  condition (never a guest status); the CLI writes a proof/receipt only after
  `prove` returns, so no partial proof can be emitted. It matches the
  `zks-memcheck::paged::checked` policy. Threading `Result` through the PCS
  trait to `ProverError` remains a tracked follow-up; until then, paged I/O
  failure terminates the prover process rather than returning a recoverable
  error.
- Store telemetry now includes `active_tables` (live tables) so the gate can
  distinguish cumulative `tables_created` from live paged state. The gate
  expects Shout to create 31 tables in the same store (`created` delta 31),
  the 3 twist (or 4 twist+sorted-m0) tables to be released before the
  post-Shout line, and at least the PCS level-0 tree layers to still be live
  there (`active_tables >= 2`).
- Proof identity and updated-gate measurements (`f48e3-paging-gate.mjs`
  **PASS**, same-binary in-memory baselines + `zks run` verify OK; all proof
  hashes CT `0e70358d…fe9985` 467,670 B / batch `6dab3860…38ea` 569,414 B):

| workload | ram | peak RSS (was stage-1) | residual | wall |
|---|---:|---:|---:|---:|
| credit-transfer | 256 MiB | **673.8** (860.6–865.7) | 417.8 | 36.69 s |
| credit-transfer | 448 MiB | **839.4** (1,055.1–1,056.0) | 391.4 | 34.49 s |
| credit-transfer | 512 MiB | **910.2** (1,118.8–1,125.6) | 398.2 | 33.84 s |
| credit-transfer | 128 MiB AddressSorted | **668.9** (875.9–882.9) | 540.9 | 36.68 s |
| batch | 256 MiB | **1,270.4** (2,195.1–2,209.7) | 1,014.4 | 103.01 s |
| batch | 448 MiB | **1,377.4** (2,361.9–2,401.9) | 929.4 | 86.04 s |
| batch | 512 MiB | **1,443.1** (2,452.4–2,464.8) | 931.1 | 83.34 s |

  Gate residual allowances tightened to CT pinned 464 MiB, CT sorted 600 MiB,
  batch 1,084 MiB (measured maximum + ~64 MiB), with the same prior-RSS +
  128 MiB regression guard and updated shared-store table-liveness checks.
- **Gate vs cap (explicit):** this gate **PASS is a regression gate only**
  (same-binary A/B proof identity, telemetry, bounded-cache regression
  allowance), **not** the F-48e hard-cap acceptance. The hard-cap target is
  **NOT met**: at `ram=512 MiB` batch still peaks at **1,443.1 MiB** (931.1 MiB
  residual) and CT at ~910.2 MiB (398.2 MiB residual), because witness
  `w`/spartan, `g`, `Derived`/ROM, component witnesses, dense twist/mosaic
  temporaries and the legacy F-48 `MAP_SHARED` spill are not yet migrated.
  F-48e stays OPEN; do not claim `ram` is a hard resident cap from this gate.
- **Single-`f`-table reuse wall check (review follow-up):** commit and
  `columns_consuming` now allocate one paged `f` table and refill it per coset
  (fewer table/fd creates). Re-running `f48e3-paging-gate.mjs` still PASSes
  with the same proof hashes; CT walls 39.60/37.13/33.75/37.79 s and batch
  102.17/86.01/85.20 s vs 36.69/34.49/33.84/36.68 s and
  103.01/86.04/83.34 s before — no material regression (run-to-run host
  variance ~±3 s). Latest batch @512 MiB peaked 1,419.8 MiB (907.8 MiB
  residual); still far above the hard-cap target (previous run 1,443.1 MiB /
  931.1 MiB residual).

**Still open for F-48e.4 completion (not done here):**

1. ~~PCS `commit_stripped` / `open_inner_repack` / `ring_switch` big `Vec<K>`
   tables and the 192 MiB Merkle tree state.~~ (done in the PCS paging slice
   above; level 0 is paged/streamed, levels >= 1 are small and dense).
2. ~~Circuit witness `w` (`Vec<PackedBits>`, 530 MiB at batch) and `g`
   (`PackedBits`, 256 MiB batch).~~ (both done: `g` streaming above, `w`
   streaming below)
3. Remaining dense temporaries in twist/twist_prover (reg-ram `WriteLog`,
   sumcheck copies) and component-witness vectors; compact `Derived`/ROM
   (~124 MiB fixed).
4. Retire the `MAP_SHARED` spill in `hostmem.rs` once all large tables are
   paged; account the <1 MiB allowance; update admission/doctor to the new
   model; only then claim the hard cap in F-48e.5.

### Streaming the packed witness `g` — implemented 2026-12-26 (F-48e.4)

**What stays fixed.** `g` is the committed packed witness: the trace-derived
segments (CPU/SIMD witness, register Twist `ra0`/`ra1`/`wa`/`inc`, RAM Twist
`ra0`/`inc`, Shout bytecode read-address components) placed at layout offsets
in a `2^ell`-bit vector. Its contents, layout, bit order, transcript order,
keygen/vk, proof format and verifier are **unchanged** (proof hashes below);
Mosaic's point `r_G` is still squeezed after the root commitment.

**Implementation.** `prove_execution` resolves `paging` once and passes
`&paging.store` to the new `gbits::build_paged_g`; no flat `PackedBits` `g`
(256 MiB batch) or per-segment temporary `PackedBits` is allocated. The builder
collects the placed segments, sorts them by layout offset, and streams each
compact source into a `PagedTable<u64>` in the proof's own `BlockStore` through
a 128-bit carry buffer (`Writer`): explicit zero-fill for gaps/padding (new or
reused tables), direct segments read row slices from `w` without building a
segment table, Twist address components are streamed from their compact
`AddrComps` addrs (or bit tables), and Inc bits are streamed from the words.
Fixed-size block chunks (`block_bytes`/8 words) bound scratch memory.

A prover-only `zks_sumcheck::BitSource` trait (`prover` feature off in the
verifier build) abstracts dense `PackedBits` and the paged `gbits::PagedBits`
(`bit_len`, `bit`, `read_words`). Every `g` consumer now streams bounded chunks:
PCS commit (`BitPCS::commit_packed_source_with_store` → paged
`commit_packed_paged`, feeding `pack_packed` once and reusing the `f` table
across cosets), PCS open/ring-switch (`partial_evals_source` +
`open_packed_source`; open uses the store carried by `BitStatePacked::Paged`),
Mosaic (`batch_prove_packed_source` with bounded
`region_sums_source`/`bind_bits_source`), and transparent/layout diagnostic
reads. Dense fallback (A<24 / no plan / test-disable) builds dense `g` exactly
as before.

**What remains materialized.** The compact source witnesses (`w`, `reg_wit`,
`ram_wit`, `sh_comps`, plus router witnesses) stay live because later phases
consume them (Spartan uses `w`; Twist uses reg/ram witnesses; Shout uses
`sh_comps`); this slice removes the flat `g` + all packed per-segment temps and
their overlap. Next slice: page/recompute those compact witnesses, then twist
temporaries, `Derived`/ROM, and retire the legacy `MAP_SHARED` spill.

**Measured (`f48e3-paging-gate.mjs` PASS, same-binary proof identity + `zks run`
verify OK; 12 GiB host).**

| workload | ram | peak RSS before | peak RSS after | residual after | wall before → after |
|---|---:|---:|---:|---:|---:|
| credit-transfer | 256 MiB | 672.2 | **623.0** | 367.0 | 39.60 → 37.09 s |
| credit-transfer | 448 MiB | 841.9 | **794.0** | 346.0 | 37.13 → 33.82 s |
| credit-transfer | 512 MiB | 908.4 | **861.3** | 349.3 | 33.75 → 35.00 s |
| credit-transfer | 128 MiB sorted | 668.4 | **604.1** | 476.1 | 37.79 → 36.67 s |
| batch | 256 MiB | 1270.5 | **1017.6** | 761.6 | 102.17 → 99.21 s |
| batch | 448 MiB | 1379.5 | **1118.3** | 670.3 | 86.01 → 83.36 s |
| batch | 512 MiB | 1419.8 | **1171.8** | 659.8 | 85.20 → 85.35 s |

`g` is now paged inside `cache_streams` and one extra `g-bits` table is released
when the proof ends. The ~250 MiB batch drop is the removed flat `g` plus its
overlap; CT drops ~48–64 MiB. This is **not** the hard cap (batch @512 MiB still
1,171.8 MiB / residual 659.8 MiB); F-48e remains OPEN.

### Verifier-wasm line-metadata rule (2026-12-26, post-17a7ace/9edae47 review)

`verifier/verifier.wasm` is built with debug line metadata (Rust paths/line
numbers survive `strip = true`); the pinned sha256
`3e1f19c39e9ac46a062717cf55c58edb242bca53670e86077a32f18b0ebb54a3` is
byte-sensitive. In verifier-shared crates (`zks-sumcheck`, `zks-pcs` non-`paged`
code, `zks-mosaic` default code), **new prover-only code / cfg items must be
appended after existing bodies or cfg-gated without shifting existing source
line numbers** (never insert lines above existing functions; edit comments
in-place if adding a note). `zks-pcs` `paged`-only modules under
`#[cfg(feature = "paged")]` are outside the verifier build but their feature
wiring must stay off there. After touching a shared crate, run
`cargo check -p zks-verifier` and compare
`sha256sum verifier/verifier.wasm` (or `verifier/check-deterministic.sh`);
the source-comment rule is repeated at the top of `zks-pcs/src/pcs.rs`,
`zks-mosaic/src/mosaic.rs`, and `zks-sumcheck/src/{lib,mle,sumcheck}.rs`.

### Streaming the CPU witness `w` — implemented 2026-12-26 (F-48e.4)

**What stays fixed.** `w` is the packed CPU/SIMD witness matrix (`q = T / 2^c`
rows of `NW` bits, ~530 MiB at batch `T=2^20`). Its bit values, layout,
transcript order, keygen/vk, proof format and proof bytes are unchanged;
`verifier.wasm` is untouched (no verifier-shared crate line shifts).

**Implementation.** `zks_circuit::circuit::witness_packed_row_words` is
**appended at EOF** of `circuit.rs` (verifier-shared source line numbers
unchanged) and builds one row's `u64` words from `trace[j*n..(j+1)*n]`
identically to `witness_packed`. New prover-only
`zks_prover::witness_rows`:
- `WitnessRows` bit-source trait (dense + paged impls) with `num_rows`,
  `row_bits`, `row_words_len`, `load_row_words`, `load_rows_words`, `row_bit`;
  consumers request one row or a bounded ~1 MiB row slab into a caller-owned
  buffer (no whole-`w` accessor). `gbits::append_direct_segment` uses the bulk
  slab path so `build_paged_g` issues one `load_range` per chunk instead of one
  per row.
- `PagedWitnessRows::build` streams `w` rows from the trace in bounded ~1 MiB
  chunks into one `PagedTable<u64>` (`w-bits`, `q * NW/64` u64 words) inside the
  proof's own `PagingPlan.store` (no global store/cache); trace is already live
  for compact witnesses, so its lifetime is not extended.
- `gbits::build_paged_g` direct segments read row slices through `WitnessRows`.
- `PagedWitnessRow` implements `zks_spartan::r1cs::BitRow` with a bounded
  per-thread `ROW_CACHE` last-row buffer (`table_id` + row id + `wpr` + words;
  `table_id` is a process-wide monotonic `AtomicU64` generation assigned in
  `PagedWitnessRows::build`, **never** `Arc::as_ptr`, so a dropped table's heap
  address reused by a later proof on the same thread cannot false-hit):
  `packed_words()` skips `PagedTable::load_range` when the same row is
  requested again, `bit()` reads cached words without a paged lookup, and
  `for_each_one` iterates set bits from those words, so `spartan::prove` runs
  **unchanged** on `&[PagedWitnessRow]` (`q` × 40 B handles sharing one
  `Arc<PagedTable<u64>>`). `ZKS_W_ROW_STATS=1` hit-rate diagnostic is
  **diagnostic-only and gated behind the non-default `test-policy-switch`
  Cargo feature** (`#[cfg(feature = "test-policy-switch")]` on `Drop` for
  `PagedWitnessRows`); default release builds compile it out and it is never
  a release optimization switch.
  **Single-slice-per-thread caller invariant (unchecked for direct calls):**
  `packed_words` returns a slice into thread-local `ROW_CACHE`; callers must
  not hold two slices at once or call `packed_words`/`for_each_one` while a
  direct slice is still live. Forbidden two-slice pattern (UB: mutating memory
  behind a live shared `&[u64]` reference, and **not** runtime-detected):

  ```rust,ignore
  // UB / unchecked (ReentryGuard does NOT catch this):
  // let a = row0.packed_words().unwrap();
  // let b = row1.packed_words().unwrap(); // overwrites a's thread-local words
  ```

  The debug-only `ReentryGuard` (`debug_assertions` only; renamed from
  `BusyGuard` so its name matches its scope) catches only (a) a nested
  `packed_words()`/`for_each_one()` call inside a `for_each_one` callback while
  its slice is live (`for_each_one` holds the guard across load + loop) and
  (b) re-entrancy during a cache-miss `load_range` (`packed_words` drops the
  guard on return, before the caller uses the returned slice). The panic test
  is renamed `reentry_guard_panics_on_for_each_one_nested_packed_words` and
  asserts only case (a); no test asserts a panic for two direct overlapping
  slices because none occurs. `last_row_cache_avoids_repeated_paged_loads`
  verifies zero extra `element_reads` on same-row calls, and
  `row_cache_table_id_prevents_stale_hits_after_drop` verifies drop/rebuild of
  a same-shape table with different trace data on the same thread (4 rounds):
  new words match `witness_packed`, bits match (checked before any
  `packed_words` call on the new handles), first `packed_words` is a cache miss
  (`element_reads` delta = `wpr`), and two separate `row_handles()` vectors
  sharing the same `PagedWitnessRows` still hit the cache (`element_reads`
  unchanged). Spartan hot loops already hoist `packed_words()` once per row
  (`pair_sums`, `segment_table_packed`, `eval_segment_with_eq`, `cross_prove`),
  so no verifier-shared crate line edits were needed or made.
- `w-bits` is dropped immediately after Spartan (`drop(w_source)`); dense
  fallback (A<24 / no plan / test-disable) keeps `cpu::witness_packed` exactly.
  Paged I/O errors keep the fatal out-of-model host-error policy.

**Equivalence test.** `paged_w_matches_dense_bit_for_bit_and_spartan_proof_bytes`
checks every row word and bit against `witness_packed`, `BitRow::packed_words`
and `for_each_one`, Spartan proof equality (`SpartanProof: PartialEq`) on dense
vs paged handles, and `store.active_tables() == 0` after release.

**Measured (`f48e3-paging-gate.mjs` PASS, tightened allowances, same-binary
proof identity + `zks run` verify OK; 12 GiB host).**

| workload | ram | peak RSS before (g-slice) | peak RSS after (w-slice) | residual after | wall before → after |
|---|---:|---:|---:|---:|---:|
| credit-transfer | 256 MiB | 623.0 | **568.7** | 312.7 | 37.09 → 56.31 s |
| credit-transfer | 448 MiB | 794.0 | **742.6** | 294.6 | 33.82 → 53.16 s |
| credit-transfer | 512 MiB | 861.3 | **804.1** | 292.1 | 35.00 → 52.73 s |
| credit-transfer | 128 MiB sorted | 604.1 | **545.6** | 417.6 | 36.67 → 52.98 s |
| batch | 256 MiB | 1017.6 | **763.7** | 507.7 | 99.21 → 172.68 s |
| batch | 448 MiB | 1118.3 | **877.4** | 429.4 | 83.36 → 162.81 s |
| batch | 512 MiB | 1171.8 | **933.3** | 421.3 | 85.35 → 161.18 s |

**Follow-up optimization (`7b0370b`: last-row cache + guard + bulk row slabs;
same proof hashes, no verifier-shared crate edits).** Final
`f48e3-paging-gate.mjs` PASS:

| workload | ram | peak RSS (MiB) | residual | wall (s) |
|---|---:|---:|---:|---:|
| credit-transfer | 256 MiB | 561.4 | 305.4 | 54.77 |
| credit-transfer | 448 MiB | 735.0 | 287.0 | 55.66 |
| credit-transfer | 512 MiB | 800.2 | 288.2 | 54.79 |
| credit-transfer | 128 MiB sorted | 539.2 | 411.2 | 54.69 |
| batch | 256 MiB | 765.4 | 509.4 | 169.64 |
| batch | 448 MiB | 867.3 | 419.3 | 163.51 |
| batch | 512 MiB | 943.4 | 431.4 | 161.17 |

`ZKS_W_ROW_STATS=1` on batch @512 MiB: `last_row_cache_hits=16384`,
`misses=393217`, `hit_rate=0.0400` — same-row reuse is only 4% of `packed_words`
calls (Spartan scans rows sequentially across ~24 passes, so the same row is
rarely consecutive). The bulk `load_rows_words` slab reduces `load_range` calls
in `build_paged_g` by ~32×. Overall wall improves slightly at batch-p256
(172.68 → 169.64 s) and is flat within ±3% host variance elsewhere; the
~1.5–1.9× wall regression vs the pre-w-slice baseline is inherent to repeatedly
reading the 256 MiB batch / 64 MiB CT `w-bits` table through the bounded paged store across all
Spartan/PCS phases (contract permits slower for a real resident cap). Reducing
it further requires algorithmic chunking of Spartan/PCS passes, out of scope
for this slice.

**Explicit hit-rate and wall honesty (review of `7b0370b`).** The measured
last-row cache hit rate is only **4%** (`hits=16384, misses=393217` on batch
@512 MiB). `7b0370b` (and the review-fix commit that only replaces pointer
identity with `table_id` and narrows guard/docs claims) **does NOT recover the
`9cb7621` wall regression**: walls remain **~55 s CT / ~161-170 s batch** vs
**~35 s CT / ~85 s batch** pre-w-slice (batch @256 was 99.21 s pre-w-slice vs
169.64 s in `7b0370b`). The last-row cache and bulk `load_rows_words` slab are
**small local wins only** (fewer `load_range` calls in `build_paged_g`, minor
wall differences within host noise); they do not reduce the ~24 sequential
Spartan scans over the 256 MiB batch / 64 MiB CT paged `w` table. The real wall fix is **P-13 /
F-58**: chunk/fuse Spartan passes across relations so each `w` slab is read
once per fused pass rather than once per pass (`tasks/probe/P-13-tasks.md`,
`tasks/feature/F-58-tasks.md`). That work is deliberately not started here.
Scratch telemetry (batch @512 MiB with `ZKS_PAGED_STATS=1`): `tables_created=28`,
`active_tables=26`, `bytes_read=5,341,970,432`, `bytes_written=2,117,337,088`
at RAM twist; `tables_created=59`, `active_tables=23`,
`bytes_read=6,219,366,400`, `bytes_written=2,509,242,368` after Shout (31
Shout columns created/released); CT @256 MiB `tables_created=27 → 58`,
`active_tables=25 → 22`, `bytes_read=4.06 → 5.10 GB`. `w-bits` (256 MiB batch / 64 MiB CT
logical at batch) is created before PCS commit and released after Spartan,
before the first telemetry line. Gate residual allowances tightened to CT
pinned 377 MiB, CT sorted 482 MiB, batch 572 MiB (+64 MiB margin each).

Proof hashes unchanged: CT `0e70358d…fe9985` (467,670 B), batch
`6dab3860…38ea` (569,414 B), `zks run` verify OK; vector-runner 102/102;
V-05 mandatory 11/11; `verifier/check-deterministic.sh` PASS with
`verifier.wasm` `3e1f19c39e9ac46a062717cf55c58edb242bca53670e86077a32f18b0ebb54a3`.
**Still open:** compact reg/ram/Shout witnesses, `Derived`/ROM, twist/mosaic
temporaries, legacy `MAP_SHARED` spill, and F-48e.5 admission/doctor/hard-cap
claim. F-48e remains OPEN.

### F-48e.5 scratch/logical-footprint checklist (streamed `w` + `g` + PCS tables)

The streamed CPU witness `w` table (`w-bits`, 256 MiB logical at batch / 64 MiB
CT; raw pre-paging dense `w` was ~530 MiB, not a paged logical stream), the
streamed witness `g` table (`g-bits`, 256 MiB) and the level-0 PCS packed/`f`
table are all logical paged tables in the same `BlockStore` (256 MiB each at
batch `ell = 31`; plus PCS Merkle layers/other tables). The bounded cache is
shared and counts residency once, but the **logical scratch footprint** of a
proof must count **all three** logical streams plus Merkle layers/other paged
tables, not only one. The current coarse `prover_budget` footprint model
(256 MiB base + 64 B/RAM word + 768 B/padded cycle) does not model per-table
paged logical scratch, so F-48e.5 admission/doctor updates MUST add this
checklist item (and tests) before claiming the hard cap; the default
`ram=1g + scratch=2g` pool still accommodates all three streams. This is an
explicit F-48e.5 requirement, not a frozen scratch constant today.

### Derived/ROM sharing — implemented 2026-12-26 (F-48e.4 slice 1)

`zks-isa` adds a non-default `prover` feature (`RomRows` alias:
`Arc<Vec<Row>>` in prover builds, original `Vec<Row>` in the verifier build).
`Program.rom` and `Derived.rom` now share one ROM allocation instead of
`Derived::new` cloning `program.rom` (`38.3 MiB` batch / `31.1 MiB` CT saved);
`rom_fields` remains owned so verifier-shared `common.rs`/`ShoutPlan::new` are
untouched, and prover `shout_plan` keep their original `derived.rom`/`rom_fields`
reads through `Arc` deref. The verifier wasm build compiles the original `Vec`
path via same-line cfg in `bytecode.rs`/`keygen.rs`. A first version that also
skipped `rom_fields` broke the host verifier under Cargo feature unification
(`common.rs` saw an empty rom); fixed by Arc sharing only.

Clean single-run evidence at `--ram 512m --scratch 2g` (full gate deferred while
P-13 holds the box): CT proof `0e70358d…fe9985` (467,670 B), RSS **764.2 MiB**
(previous gate 800.2; expected ~-31) wall 44.82 s; batch `6dab3860…38ea`
(569,414 B), RSS **903.3 MiB** (previous gate 943.4; expected ~-38) wall
126.17 s. `cargo test -p zks-prover --lib` (13), `zks-protocol`, compiler
`zkvm-backend --test boundary` (4), `cargo check -p zks-verifier`, and
`verifier.wasm` `3e1f19c3…` unchanged. Hard cap still NOT met (batch residual
~391 MiB single-run); F-48e OPEN.

### Residual profiling + reference gate table (2026-12-27, fa34d66, WSL host)

Reference `f48e3-paging-gate.mjs` PASS on this 12 GiB WSL host (load avg 0.11;
allowances unchanged pending stable official-box baseline): CT @256/448/512
peak RSS **507.3/707.8/766.6 MiB** (residual 251.3/259.8/254.6), sorted @128
**508.1** (380.1); batch @256/448/512 **721.2/829.3/895.8 MiB** (residual
465.2/381.3/383.8); walls 47.92/44.09/48.41/43.96 s and
139.31/122.00/127.23 s; proofs byte-identical, `full_verify=OK`.

`ZKS_TRACE` + temporary smaps/owner instrumentation (reverted, not committed):
- CT peak phase **shout** (RSS 768.3 MiB; heap live 511.8, phase heap peak
  705.0 = +193 MiB dense Shout sum-check tables); earlier ram twist 738.6.
- Batch peak phase **register twist** (RSS 900.3 MiB; heap live 709.9, phase
  heap peak 950.1 = +240 MiB T-linear cycle/WriteLog temporaries); ram twist
  phase heap peak 939.3 (dense `2^a` WriteLog off/len plus same T temps).
- Live owners at component/build-G: `program.rom` 31.1/38.3 MiB,
  `rom_fields` 21.8/26.8, compact witnesses 17/68 MiB (reg 5/20, ram 4/16,
  sh_comps 1/4, sh_wit 2.5/10, st_wit 4.5/18), `w-bits` logical 64/256 MiB,
  `g-bits` logical 64/256 MiB, PCS `f` logical 256 MiB batch, paged cache
  budget 368 MiB (resident anonymous; cached blocks reached 908/1472), shared
  mappings ~2 MiB. Allocator retention caveat: heap live/phase-peak counters
  (CountingAlloc) include managed/spilled and freed-but-retained allocator
  arenas; phase RSS (`VmHWM`/smaps anon+shared) is the authoritative residency
  bound, so heap peaks are attribution hints, not merely live bytes.
- Ranked next: slice-3a active-cell CSR WriteLog + early view/log drop
  (ram-twist 2^a tables); slice-3b `shout_prove_paged_with` (~193/196 MiB
  shout); slice-3c register-twist T-linear temporaries (~240 MiB batch);
  slice-4 hostmem spill/double budget; compact witnesses/rom_fields last.

### Slice-3a active-cell WriteLog CSR + early RwView/WriteLog drop (2026-12-27)

`WriteLog` stores CSV offsets per active cell (`off/len/pos` length `T`, not
`2^a`; removes ~128 MiB dense `off/len` at ram twist A=24), uses a compact
sorted key/value `SortedEval` instead of `HashMap`, and `paged::rw_sumcheck_address_rounds`
drops the bound `RwView`/`WriteLog` after cycle rounds before address-round
tables. Unit test `active_indexed_csr_offsets_and_positions_match_dense_model`
mirrors CSR arithmetic; `cargo test -p zks-memcheck --features prover` passes
(6 lib incl. new test). Single runs @512 MiB: CT `0e70358d…fe9985`, RSS 763.1
MiB, 45.47 s; batch `6dab3860…38ea`, RSS 897.2 MiB, 129.71 s. Dense fallback
unchanged; overall peaks still shout/register-twist; full gate deferred.

### Slice-3b `shout_prove_paged_with` (2026-12-27)

`zks_memcheck::shout::shout_prove_paged_with` (prover-only, appended at EOF)
pages the `ra`/`phi` sum-check tables (`2^a` rows, two per claim group) into
`PagedTable<K>`s in the proof's own `BlockStore`, folds in place and releases
the tables before `virt_prove`/`onehot_prove`. This targets the measured
Shout-phase dense tables (~193 MiB CT / ~196 MiB batch at `rom_a=20`).
`prove.rs` selects it only when `paging` is active; dense fallback remains
byte-identical. Test `paged_shout_matches_dense_proof_and_claims_byte_for_byte`
checks proof+claims equality and `active_tables()==0`. Unit tests pass;
verifier.wasm `3e1f19c3…` unchanged; heavy CT/batch phase/gate numbers are
pending a quiet box window (P-13 timing priority).

### Slice-4 `hostmem` anonymous-mmap default (2026-12-27)

`hostmem::{alloc_global,dealloc_global,realloc_global}` now route allocations >=1 MiB to direct anonymous `MAP_PRIVATE|MAP_ANONYMOUS` mappings with a 64-byte header (`ANON_MAGIC`, size, map_len, base), `mremap(MREMAP_MAYMOVE)` on grow/shrink within the big allocation class, and `munmap` on release; small -> big and big -> small reallocs cross cleanly between `System` and anonymous mappings. The F-48 `Manager` pool (anonymous RAM + unlinked `MAP_SHARED` scratch spill) is retained only under explicit `ZKS_HOSTMEM_LEGACY_POOL=1` opt-in and for its unit tests; admission, `pool_info`, tmpfs refusal and `--memory-stats` legacy fields are unchanged (new `anon_allocs`/`anon_live_bytes`/`anon_peak_live_bytes`/`anon_failures` counters appended). This removes the double reservation of `ram` against the explicit `BlockStore` cache and file-backed spill RSS; `<1 MiB` allocations remain on glibc and are accounted by `memtrace::CountingAlloc` under the fixed floor.

Local WSL no-cgroup measurement (`--ram 256m/512m --scratch 2g`, Pinned, no cgroup, proof hashes `0e70358d…` / `6dab3860…` byte-identical):

| Case | ram | before (`fa34d66` gate) | after (slice 4) | wall (s) |
|---|---:|---:|---:|---:|
| CT | 256 MiB | 507.3 MiB | 424.3 MiB | 54.74 |
| CT | 512 MiB | 766.6 MiB | 689.5 MiB | 53.28 |
| batch | 256 MiB | 721.2 MiB | 645.2 MiB | 150.74 |
| batch | 512 MiB | 895.8 MiB | 893.1 MiB | 145.43 |

Phase peaks are now `spartan` (CT @256: 424.3 MiB RSS / 400.6 MiB live heap) and `register twist` (batch @256: 645.2 MiB RSS / 453.8 MiB live heap, +240 MiB T-linear cycle-round temporaries). The pinned 128 MiB `m0` window, compact witnesses, lean `Derived`/execution and Twist cycle-round buffers remain; hard cap NOT claimed, F-48e stays OPEN.

### Lean keygen/execution + AddressSorted budget model (2026-12-27)

`zks_prover::lean::derived_and_execute_lean` removes `expand`'s transient
`instrs`/`counts`/`code.clone()` maps and `VMResult.ram` clone from the CLI/SDK
prove path; exact ROM equivalence is enforced by a unit test
(including `jalr` and HALT `ecall` explicit `seq=0`) and verified with 0-row
diffs against `expand` on both CT and batch verifying keys.

`zkvm_receipt::prover_budget` now models the measured non-paged footprint:
`FIXED_FLOOR_BYTES = 192 MiB` (vk/code maps, `upc_of_pc`, ROM, `rom_fields`,
`rels`, `<1 MiB` glibc allocations), `MIN_STREAM_BYTES = 64 MiB` (32 twist +
32 other), pinned `m0_list` baseline 384 MiB, and
`PINNED_MODE_MIN_RAM_BYTES = 1 GiB`. `effective_random_access_mode` is the
single mode rule shared by admission, `paged::m0_policy`/`build_plan` and
`zks doctor`; 256/448/512 MiB all use `AddressSorted` with one bounded shared
cache = `ram - 192 MiB` (64/256/320 MiB, virtual m0 sorted stream 16 MiB).
`logical_paged_scratch_bytes(a, log2_t)` records the coexisting logical
paged scratch (`w-bits`, `g-bits`, PCS level-0 `f`, Merkle layers) for the
F-48e.5 checklist. Below 256 MiB admission refuses cleanly; since F-48e.5 closed (2026-12-30)
doctor prints `hard resident cap: PASS`.

Local WSL no-cgroup measurement (proof hashes `0e70358d…` / `6dab3860…`
byte-identical, distinct scratch dirs, no cgroup):

| Case | ram | before slice 5/6 | after | wall (s) | residual over ram |
|---|---:|---:|---:|---:|---:|
| CT | 256 MiB | 424.3 MiB | 373.2 MiB | 55.68 | 117.2 MiB |
| CT | 448 MiB | 707.8 MiB (`fa34d66` gate) | 568.4 MiB | 51.51 | 120.4 MiB |
| CT | 512 MiB | 689.5 MiB | 619.2 MiB | 51.27 | 107.2 MiB |
| batch | 256 MiB | 645.2 MiB | 574.5 MiB | 164.71 | 318.5 MiB |
| batch | 448 MiB | 771.3 MiB (slice 6 @256 574.5) | 771.3 MiB | 149.57 | 323.3 MiB |
| batch | 512 MiB | 893.1 MiB | 834.6 MiB | 148.29 | 322.6 MiB |

Remaining non-paged residual at 256 MiB: `Derived`/ROM (~140 MiB), compact
witnesses (~68 MiB batch), and Twist cycle-round temporaries (`aval0`/`inc_val`,
`crosses`, `rw_bind` CSR, `WriteLog`). Next levers: stream compact witnesses
through `plan.store` with phase-deferred materialization, page round-0
`aval0`/`inc_val`, drop `vk.code`/`upc_of_pc`/`rom`/`rom_fields` after their
last use, then re-run the no-cgroup hard-cap gate. F-48e stays OPEN.

**Allocator uninitialized-command guard (slice-6 fix):** `zks keygen` never calls
`hostmem::init`, so its >=1 MiB allocations come from glibc `mmap` with no
`BigHeader`; `dealloc_global`/`realloc_global` must gate every header read on
`anon_enabled()` (`global().is_some() && !legacy_pool_enabled()`), otherwise
`ptr - HEADER_RESERVE` lands on an unmapped page and segfaults. Regression test
`system_big_hooks_without_init_do_not_read_header` added.

**Regression gate thrash guard (F-48e.4):** with the 64 MiB shared cache at
`--ram 256m`, sequential paged Shout/Twist folds report ~38-41 GiB logical
`pread` bytes at batch (unlinked backing files served from OS page cache;
wall 164.71 s vs 148.29 s at 512 MiB / 320 MiB cache). The old 6 GiB guard
targeted random `m0` thrash and is raised to 64 GiB, with explicit wall
ceilings (CT 90 s, batch 240 s) and RSS residual allowances as the
authoritative bounds. Process RSS remains bounded by the explicit cache.

**Owner ruling (2026-12-29) — legacy path retired:** the new project does not
maintain legacy code. The F-40 `MAP_SHARED` / `ZKS_HOSTMEM_LEGACY_POOL`
manager path, the `mmap+cgroup` A/B reference, and the `zks-paged` process-global
shared store / `zks-pcs` `commit_packed` compat wrapper were removed from
`develop` (`1b3b578` base); all historical mmap+cgroup numbers above remain
as historical notes only. Modern coverage is the direct anonymous-mmap
allocator (`anon_alloc`/`anon_realloc`/`anon_dealloc`, `CountingAlloc`) and
explicit per-proof `PagingPlan.store` threading. Measured 8 GB box A/B
(Arche, pinned hashes `0e70358d…fe9985` CT / `6dab3860…38ea` batch
byte-identical, `zks verify OK`): Option C vs in-memory wall ratios
**1.91–2.50×**, peak RSS under `ram + 32 MiB` at all CT/batch points
(256/448/512 MiB); exact per-point wall/RSS/IO values are in Arche's box JSON.
`gc-pressure` now uses its own large reference pool (5g/10g) and
`gc-decision` defaults to `--ram 512m --scratch 10g` so the T=2^23 hard-cap
run is actually attempted and its outcome recorded for owner ruling.

**Owner ruling (2026-12-30, final) — no wall-time acceptance limit:** F-48e.5
acceptance is the **memory cap + proof identity only** (Option C peak RSS ≤
`ram` + documented fixed allowance, byte-identical proofs, `zks verify OK`,
pinned hashes unchanged, scratch empty). If Option C runs and finishes under
the cap with identical proofs it passes; wall time is recorded for information
only (the 1.91–2.50× band above is informational, not a gate), and
optimization is deferred to F-56/F-57. `f48e5-ab-gate.mjs` drops the
wall-ratio check/`--wall-ratio` option and the fixed 900 s/720 s proof
timeouts: proof runs are unbounded by default with an opt-in
`--run-timeout <seconds>` safety cap, so a slow Option C proof finishes
instead of being killed. F-48e/F-48e.4 remain OPEN pending Arche's
`gc-decision` rerun and final box summary (superseded by the F-48e.6 close
below).

## F-48e.5 final close — 8 GB box evidence (2026-12-30)

Owner rulings (2026-12-30, final): F-48e.5 acceptance = memory cap (Option C
peak RSS/VmHWM ≤ `ram` + documented fixed allowance, 32 MiB, no OOM) +
byte-identical proofs / `zks verify OK`; **no wall-time acceptance limit** (wall
time and ratios informational only); optimization deferred to F-56/F-57; the
F-40 mmap+cgroup reference is retired. `[memory] ram` is now the total process
resident-memory cap for A=24 CT/batch (OS page cache for paged I/O is outside
`ram`; `scratch` is disk capacity; no cgroup required); `zks doctor` prints
`hard resident cap: PASS` (interim WARN removed).

8 GB box A/B (Arche; develop `de3dcce` binaries; same proofs after gate/docs-only
changes; all proofs pinned `0e70358d…fe9985` CT / `6dab3860…38ea` batch,
`zks verify OK`, scratch empty):

| Case | T | Arm | ram | Wall (informational) | Peak RSS |
| --- | --- | --- | --- | --- | --- |
| credit-transfer | 2^18 | in-memory (`ZKS_PAGED_TEST_DISABLE=1`, switch build) | 1g | 16.20 s | 1015.3 MiB |
| credit-transfer | 2^18 | Option C | 256m | 32.28 s | 178.0 MiB |
| credit-transfer | 2^18 | Option C | 448m | 31.27 s | 374.2 MiB |
| credit-transfer | 2^18 | Option C | 512m | 30.93 s | 434.1 MiB |
| batch | 2^20 | in-memory (`ZKS_PAGED_TEST_DISABLE=1`, switch build) | 1g | 37.54 s | 1558.6 MiB |
| batch | 2^20 | Option C | 256m | 94.36 s | 241.3 MiB |
| batch | 2^20 | Option C | 448m | 85.15 s | 433.8 MiB |
| batch | 2^20 | Option C | 512m | 88.54 s | 494.8 MiB |

All Option C points stay under `ram` + 32 MiB allowance with no OOM. Wall
ratios Option C/in-memory (informational only): CT 1.99× / 1.93× / 1.91×,
batch 2.51× / 2.27× / 2.36× at 256 / 448 / 512 MiB.

- **gc-pressure (T=2^23):** in-memory reference (`--gc-pressure-ram 5g
  --gc-pressure-scratch 10g`) OOM after 64.22 s at 7159 MiB RSS; Option C at
  256/448/512 MiB with 2g scratch ends in `clean_refusal` (~2.5–2.7 s) because
  the pressure workload needs more than 2g scratch. Recorded honestly (scratch
  capacity limit, not a resident-cap pass claim).
- **gc-decision (default gc script, T=2^23) — superseded by F-48e.6:** the
  pre-enforcement F-48e.5 run at 512m/10g wrote a 748,926 B proof
  (`6e566991…be1665`) but peaked at 965.2 MiB (cap 544 MiB); at 1g/10g it
  peaked at 1252.9 MiB (cap 1056 MiB). That claim was invalid because dense
  prover temporaries escaped the custom Option C accounting. Under F-48e.6
  enforcement (below) both points end in `clean_refusal` with the explicit
  memory-cap error and no proof.

## F-48e.6 — runtime enforcement of `ram` (2026-12-30, closed at `b3e7af2`)

**What escaped the old accounting:** the pre-F-48e.6 budget only governed
`zks-paged` cache buffers and a subset of prover allocations. In the T=2^23
gc-decision path dense prover temporaries allocated through the global
allocator were outside that accounting: mosaic `split_batch_prove_source`
`gt`/`et` (`Vec<K>` of `1 << (ell - 10)` = 2^24 entries, ~256 MiB each),
`PagedWriteLog::new` dense `sorted_eval` (key/value vectors over unique
addresses, up to ~320 MiB) and `grp_scratch` (T*4 B = 32 MiB), compact-witness
`ram_state` HashMap/`keys` and `sorted_unique_addresses`, plus transient
compact-witness reloads. Allocations <1 MiB on glibc arenas, stack and
file-backed resident pages were never checked either.

**Enforcement (our own code, no cgroup/OS OOM dependency):**
- `engine/crates/zks-paged/src/budget.rs` — process-wide resident budget
  `ram + 32 MiB` (`FIXED_ALLOWANCE_BYTES`). `hostmem::init` configures it from
  the resolved `[memory] ram`. `charge`/`release`/`adjust` track live
  accounted bytes and abort on over-budget; `fatal_cap` writes the explicit
  error to stderr with raw `write` (allocation-free) and `_exit(1)`:
  `out-of-model host failure: [memory] ram memory cap exceeded (...): ram=...
  bytes, budget=... bytes (ram + 33554432 bytes fixed allowance), accounted=...
  bytes, requested=... bytes; no proof and no receipt produced`.
- `ACCOUNTED` accumulates from process start while inactive, so frees of
  pre-`configure` startup allocations balance exactly and `configure()` does
  not reset the counter (unit test `pre_init_allocation_freed_after_configure_does_not_underflow`
  and `engine/crates/zks-prover/tests/pre_init_free_budget.rs`).
- `memtrace.rs` `CountingAlloc` **reserves** every global-allocator request
  (`alloc`/`alloc_zeroed`) before calling `alloc_global` (releasing the
  reservation if the OS refuses) and reserves `realloc` growth before
  resizing, so an over-budget request aborts with the memory-cap error
  before any oversized allocation is attempted; `zks-paged::AlignedBuf`
  charges/releases only the Linux direct-mmap path (non-Linux goes through
  the global allocator, avoiding a double charge). Deterministic test
  `engine/crates/zks-prover/tests/over_budget_reservation.rs` asserts a
  single 128 TiB request ends with the memory-cap error before OS allocation.
- Actual resident memory is sampled with raw `/proc/self/statm` RSS and
  `getrusage` peak RSS at every `memtrace::mark` phase, at 8 MiB allocation
  checkpoints (`charge`), and once more via `hostmem::check_resident_budget()`
  before a proof is returned/encoded — bounding untracked resident pages
  (allocator arenas, stack, binary/file-backed mappings) too. Over-budget RSS
  aborts with the same error naming `ram`, budget, `resident_rss`, `peak_rss`.
- Outputs are written only after proving returns, so an abort leaves no
  proof/instance/receipt. A debug-only `ZKS_TEST_MEMORY_CAP_BYTES` override
  (not compiled into release) powers the deterministic CLI test
  `f48e6_over_budget_prove_aborts_with_memory_cap_error_and_no_proof`:
  non-zero exit, `[memory] ram memory cap exceeded` error naming `ram`/budget,
  no proof/instance, and `zks run` writes no receipt.

**Evidence (8 GB box, Arche at `b3e7af2`, no cgroup, release binary):**
- `f48e5-ab-gate.mjs --case gc-decision --arm option-c` at `--ram 512m
  --scratch 10g`: `clean_refusal`, status 1, wall 195.52 s (informational),
  RSS 521.2 MiB, `accounted=572072675` against `budget=570425344`
  (512 MiB + 32 MiB), `requested=33554432`; explicit memory-cap error, no
  proof/instance, scratch empty, gate 4/4.
- Same gate at `--ram 1g --scratch 10g`: `clean_refusal`, status 1, wall
  189.65 s (informational), RSS 935.1 MiB, `accounted=1107299578` against
  `budget=1107296256` (1 GiB + 32 MiB), `requested=262144`; explicit
  memory-cap error, no proof/instance, scratch empty, gate 4/4. The default
  gc script still exceeds the cap at both settings; the warning/refusal is
  accepted and the script's RAM decision remains separate (optimization out
  of scope).
- Under-budget CT/batch gate runs on the same binary: `proof`, pinned hashes
  byte-identical (`0e70358d…fe9985` CT 467,670 B; `6dab3860…38ea` batch
  569,414 B), `zks verify OK`, scratch empty, `verifier.wasm 3e1f19c3…`
  unchanged.
- **Honest residuals:** OS page cache for `pread`/`pwrite` is outside `ram`;
  every tracked allocation is reserved before allocating and every paged
  cache buffer is charged, and untracked resident pages (glibc arenas, stack,
  binary/file-backed mappings) are bounded by the RSS/peak-RSS sampling at
  phase marks and 8 MiB checkpoints (a
  transient overshoot between checkpoints still aborts the run at the next
  checkpoint/final check and writes no proof); performance overhead is
  informational (no wall-time bound; optimization deferred to F-56/F-57);
  Windows file-ext path left to F-42.
- **Status:** F-48e.4, F-48e.5, F-48e.6 and F-48e are **DONE** (2026-12-30).
  No proof/receipt/wire/image change; pinned hashes and `verifier.wasm
  3e1f19c3…` unchanged.
