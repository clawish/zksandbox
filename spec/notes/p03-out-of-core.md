# P-03 — out-of-core proving feasibility (DONE 2026-12-23 — historical profile)

Report-only probe (`tasks/probe/P-03-tasks.md`). **Final status: DONE 2026-12-23**
(verdict below: no-go for the scoped ≥5× commit/PCS-open rule; the dense RAM
Twist tables were the peak). This page's early `in progress` phase profile and
`OM_TRACE`/`om` commands are historical; current production uses F-48e bounded
paging, and P-12 (2026-12-26, GO, feature-gated, not production) adds a sparse
address-round Twist candidate.

## Phase profile (OM_TRACE=1) — A=20 image, T=2^20

Command: `OM_TRACE=1 om prove --vk <v01 vk> --elf <v01 runtime.elf> --input <v01 region> --out /tmp/p.bin --max-cycles 1048576`
(V-01 fixture; host VPS, slow but usable). Verifier: `om verify` path unchanged.

| Phase | elapsed (s) | RSS peak (MiB) | heap peak (MiB) |
|---|---|---|---|
| execute | 1.2 | 444 | 407 |
| witness | 140.3 | 701 | 663 |
| component witnesses | 140.8 | 777 | 739 |
| build G | 141.0 | 777 | 619 |
| commit | 145.3 | 1,172 | 1,211 |
| spartan + register/ram twist + routers + shout + mosaic | 180–187 | 1,172 | (≤ 861 each) |
| **pcs open** | 191.9 | **1,818** | 1,610 |
| final process peak | 192 | **1,818** (~1.78 GiB) | |

So the resident-memory profile is dominated by three things:
1. **pcs open** — adds ~+646 MiB over the plateau (1818 vs 1172);
2. **commit** — takes 777 → 1,172 MiB (+395 MiB);
3. **witness** — builds ~660 MiB live heap early (140 s in this slow run).
`execute` is comparatively small (444 MiB).

For the production A=24 / T=2^22 image (F-12c), total peak is 6,954 MiB — the same
phase shape scaled by T (4×) and dense A (16× vs A=20), consistent with dense
witness dominating the fixed part.

## What this means for out-of-core (prover scratch)

The candidates for disk-backed storage are already phase-local:
- `commit` output/table materialisation (~+395 MiB) — written once, read later;
- `pcs open` tables (~+646 MiB) — the largest single transient, derived from the
  committed data;
- `witness` rows (~663 MiB) — needed again by later phases (FS openings).

A viable P-03 design must stream at least pcs-open and commit through an explicit
file-backed store (`prover scratch`, `spec/TERMS.md`), with bounded working set;
witness rows need either scratch read-back or deterministic re-execution.

## Open items

- Spilling experiment: replace the `commit`/`pcs open` tables with file-backed
  storage (mmap or explicit write/read) and measure peak RSS + wall.
- Measure the A-dependent dense term vs T-term inside `witness` at A=24 (P-05).
- Verdict against the 5× RSS / 2× wall rule; decide whether chunked proving
  (F-06b) is needed.

## Feasibility assessment (from phase profile + code reading)

- **The profile is phase-shaped, not uniform.** `execute` holds the trace vector
  (see P-05: ≈420 B/cycle). `witness` adds dense/component witness tables.
  `commit` adds its tables (+395 MiB at A=20/T=2^20); `pcs open` adds the largest
  transient (+646 MiB). The peaks stack because each phase's data stays live in
  the process while later phases run.
- **What can move to prover scratch with no circuit change:** anything the
  prover computes as a table and consumes later (commit table, PCS-opening
  tables, and — with a write/read pass — the witness rows). Because the trace/
  RAM data are indexed arrays (address for dense witness; row index for trace),
  an explicit write-then-read-back (or mmap) replacement of those `Vec`s is
  implementable in the prover alone. The FS challenges arrive only after the
  commitment, so opening values must be read back from scratch (or recomputed) —
  read-back is the cheaper option.
- **Expected shape of the win (A=20/T=2^20 baseline: 1,818 MiB peak):** keeping
  only one phase's working set resident would remove the *stacking* (commit and
  pcs-open contributions over witness) and could pull the peak toward the
  witness-phase level (~700 MiB) plus block working set. At A=24/T=2^22 the
  baseline is 6,954 MiB; the dense witness (≈1.7 GiB) and trace (≈1.7 GiB) are
  the two big items — both chunk/stream-able in principle.
- **Cost:** disk I/O is small relative to compute: the spilled tables are
  O(1–4 GiB) over a 290 s proof; sequential NVMe write+read at a few GB/s is
  seconds, while keeping the bookkeeping cache-friendly matters more.
- **Verdict:** out-of-core is **feasible in principle and worth a real
  implementation spike**, but it is a prover-level change (not a flag), and the
  probe cannot settle the exact peak/wall numbers without it. Recommend a
  follow-up feature (stream/spill commit + pcs-open first, witness second) with
  the 8 GB box for measurement. Chunked proving (F-06b) is not required for the
  short term if spilling works.

## Status

Probe report: phase profile + feasibility assessment done; the actual spill
experiment (file-backed commit/pcs-open) is **not implemented** in this report-only
probe and remains the open item / follow-up task.

---

## 2026-12-22 — current-code phase profile (superseded verdict; see below)

The profile above was captured before F-23/F-24/F-26.6 and on the old A=20
fixture. Re-measured on the current production `js-v1` image (A=24, RV64IM/c6,
receipt v2) at commit `0a635a6` (`zks 0.1.1`), on the 8 GB / 4-vCPU box (its
old clang-18-as-`clang-20` alias gives box-local proof sizes 247,406/473,766 B;
F-45 later pinned the toolchain and aligned declared-host F-25/F-40/F-44
evidence to clang/lld 20.1.2, see `spec/notes/f45-build-determinism.md`):

```sh
RAYON_NUM_THREADS=1 MALLOC_ARENA_MAX=1 ZKS_TRACE=1 \
  zks prove <bundle.zks> --input-file <input> \
  --seed-hex 000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f \
  --out /tmp/p.proof --instance /tmp/p.instance
```

**echo** (`A=24`, `T=8,192`, 15.6 s total, proof 247,406 B):

| phase | elapsed | RSS peak (MiB) | phase heap peak (MiB) |
|---|---:|---:|---:|
| execute | 0.21 s | 63.3 | 58.2 |
| witness | 0.37 s | 63.3 | 18.9 |
| component witnesses | 0.99 s | 311.5 | 275.2 |
| build G | 1.00 s | 311.5 | 148.8 |
| commit | 1.10 s | 311.5 | 154.2 |
| spartan | 2.42 s | 311.5 | 201.8 |
| register twist | 2.45 s | 311.5 | 151.5 |
| **ram twist** | **15.47 s** | **1,999.8** | **1,941.9** |
| routers | 15.49 s | 1,999.8 | 24.4 |
| shout | 15.52 s | 1,999.8 | 34.2 |
| mosaic batch | 15.54 s | 1,999.8 | 33.2 |
| pcs open | 15.61 s | 1,999.8 | 40.9 |

**credit-transfer** (`A=24`, `T=262,144`, 44.1 s total, proof 473,766 B):

| phase | elapsed | RSS peak (MiB) | phase heap peak (MiB) |
|---|---:|---:|---:|
| execute | 0.60 s | 263.9 | 258.7 |
| witness | 6.71 s | 263.9 | 259.0 |
| component witnesses | 7.10 s | 529.1 | 526.0 |
| build G | 7.15 s | 529.1 | 451.4 |
| commit | 9.87 s | 621.3 | 623.5 |
| spartan | 23.41 s | 621.3 | 593.7 |
| register twist | 24.27 s | 621.3 | 534.7 |
| **ram twist** | **38.64 s** | **2,374.1** | **2,275.4** |
| routers | 38.92 s | 2,374.1 | 347.4 |
| shout | 40.84 s | 2,374.1 | 1,023.4 |
| mosaic batch | 41.03 s | 2,374.1 | 847.1 |
| pcs open | 44.06 s | 2,374.1 | 1,138.6 |

### Measured answers

1. **Which phase blocks disk-backed operation / where is the peak?**
   The current peak is **ram twist** — the dense A=24 RAM witness/table phase
   (`+~1.7–1.9 GiB` over the prior plateau): 1,999.8 MiB at T=8,192 and
   2,374.1 MiB at T=262,144. Commit state is now the stripped level-0 Merkle
   tree (623.5 MiB phase heap at T=262,144); `open_packed` re-packs and
   re-encodes only queried columns, so pcs open is a 1,138.6 MiB transient but
   is already **below** the ram-twist peak (2,374.1 MiB). Commit (`+~92 MiB`
   over 529 plateau) and pcs open (`+~640 MiB` over 621 plateau) are no longer
   the global peak.
2. **Peak RSS vs T.** A=24: **1,999.8 MiB at T=8,192** and **2,374.1 MiB at
   T=262,144** (32× T → 1.19× peak); the A-dependent dense term dominates the
   fixed floor and the T-dependent trace/witness term adds less.
3. **Wall clock.** 15.61 s (echo) and 44.06 s (credit-transfer) on the 8 GB
   box, single-threaded; proof sizes 247,406 B / 473,766 B.
4. **Peak prover-scratch size / ordinary-machine feasibility.** A spill of
   commit + PCS-open alone cannot lower the global peak: it would only remove
   transients that are already below `ram twist` (peak stays ≥2.0–2.37 GiB).
   Even removing every non-ram-twist phase's heap except component witnesses
   (529 MiB) leaves ~4.5× at best; the ≥5× target (≤475 MiB from 2,374 MiB)
   lies below the component-witness plateau and would require streaming the
   dense RAM witness itself inside the Twist prover — a different design.

### Verdict

**No-go for the P-03 rule “≥5× RAM reduction for <2× wall-clock” as scoped
to commit/PCS-open prover scratch.** The old A=20 phase profile was superseded
by F-23/F-24/F-26.6: commit is already stripped and commit/PCS-open are no
longer the peak — **ram twist / the dense A=24 RAM witness is**. F-25 as
written (out-of-core commit / PCS-open / witness storage) is not justified by
this probe and should stay parked/superseded unless re-scoped specifically to
the dense RAM witness (A-dependent sparse/streamed RAM table, a larger
Twist/memcheck design change). F-06b chunked proving is likewise not required
for this reason. **OQ 12 is closed with this no-go.**


---

## 2026-12-22 (scope correction — owner)

The verdict above answered the wrong question. P-03 is **not** asking whether
the current in-memory prover fits on today's hosts; it is asking whether an
explicit **disk-backed prover scratch** can let a **limited-memory machine**
(e.g. one that can only hold an A=20 working set) prove an **A=24 job** by
placing the dense witness/working tables on disk. Current peak numbers merely
identify what must be spilled: the A=24 `ram twist` dense tables
(`m0_list`, `WriteLog` `off`/`len`/`m0val`/`v_avg`/`v_after`, etc.) plus
trace/component tables.

**Status: IN PROGRESS again.** The no-go verdict is withdrawn pending the real
experiment: implement a prototype disk-backed store for the dense RAM-witness
tables (throwaway probe code), run an A=24 proof under a constrained memory
limit (cgroup/box), and report peak RSS, wall time, and scratch size versus
the in-memory A=24 baseline. OQ 12 remains open until that experiment runs.

---

## 2026-12-23 — small host-memory-manager ("landlord") probe

Throwaway probe `probes/p03-mem-manager/` (`probe.rs`, `run.sh`, results in README)
tests the two-layer model: host manager provides a RAM+disk pool as virtual
memory; client code is plain `Vec` and sees only the lease (`alloc`/`free`), never
placement. The probe's `GlobalAlloc` sends allocations >=1 MiB to a file-backed
`mmap(MAP_SHARED)` in `/tmp` and small ones to the system allocator; client logic
fills and checksums a 1024 MiB `Vec`, drops it, then a 512 MiB `Vec`.

Run under cgroup v2 `MemoryMax=256M` (VPS: 7.6 GiB RAM, no swap, `/tmp` ext4):

| | phase 1 | phase 2 |
|---|---:|---:|
| client Vec | 1024 MiB | 512 MiB |
| checksum (`i % 251`) | 134217724496 ✅ | 67108862120 ✅ |
| process `VmHWM` | 253.0 MiB | 255.2 MiB |
| cgroup `memory.peak` | — | **256.0 MiB** (= cap) |
| live manager bytes after phase | 0.0 MiB | 0.0 MiB |
| wall | | **11.71 s** total |

- Control: 600 MiB anonymous `mmap` under the same cap is OOM-killed (exit 137).
- Uncapped all-resident baseline: 7.06 s, `VmHWM` 1025.9 MiB.
- Files unlinked on `dealloc`; `/tmp/zksandbox-memprobe/` empty after the run.

**Result:** the landlord model works — a client holding buffers ~4× the memory
cap completes write + read-back with correct data, peak RSS capped at the limit,
and release returns the space. This validates the *manager* (placement/lease)
layer only; `shout`/`pcs open` timings and the dense twist working-set
optimization are separate prover-side tasks (not part of this probe).

---

## 2026-12-23 — prover run under a cgroup memory cap (P-03 scope met)

Host memory manager prototype: `probes/p03-mem-manager/spill_malloc.c`
(`LD_PRELOAD`; malloc/free/realloc/calloc interposed, allocations >=1 MiB
file-backed via `mmap(MAP_SHARED)` in `/tmp`, files unlinked at mmap time).
The `zks` binary is **unmodified** — the prover sees plain `Vec` and no
placement. Built at `a136f56` on the 8 GB/4-vCPU box; cgroup v2
`MemoryMax` enforced; single-thread prover (`RAYON_NUM_THREADS=1
MALLOC_ARENA_MAX=1`); fixed seed; echo and credit-transfer bundles compiled
with current `js-v1`.

| workload (A=24) | baseline | spilled | RAM × | wall × |
|---|---:|---:|---:|---:|
| echo (T=8,192) | 14.84 s, 1,996 MiB | 475 MiB cap: 28.33 s, 470 MiB peak RSS | 4.2× | 1.91× |
| echo (T=8,192) | — | 1 GiB cap: 24.22 s, 1,018 MiB peak RSS | 2.0× | 1.63× |
| credit-transfer (T=262,144) | 41.17 s, 2,374 MiB | 450 MiB cap: 64.41 s, 448 MiB peak RSS | **5.30×** | **1.56×** |
| credit-transfer (T=262,144) | — | 1.5 GiB cap: 55.14 s, 1,516 MiB peak RSS | 1.57× | 1.34× |

- cgroup `memory.peak` equaled the cap exactly in each spilled run; process
  `VmHWM` stayed under it. Proofs are byte-identical to the baseline on that
  probe box (echo `4fb1f9c9…`, ct `c5bcc3db…`; box clang-18 alias superseded by
  F-45's pinned-toolchain declared host); `zks verify` → `OK`.
- Spill counters: echo 75 allocations / 3.5 GiB cumulative / 1.89 GiB peak
  live; ct 429 allocations / 5.92 GiB cumulative / 2.17 GiB peak live.
  `map_live=0` at exit; spill dir empty (unlinked mappings).
- Quality of the baseline: echo 14.84 s and ct 41.17 s single-thread on the
  box; echo/ct in-memory peaks 1,996 / 2,374 MiB match the earlier profile.

**Verdict:** out-of-core via a transparent host memory manager **meets the
P-03 rule** (>=5× RAM reduction for <2× wall-clock) at A=24/T=262,144 —
2,374 → 448 MiB at 1.56× wall. It does not require any prover/circuit change
and no client-side `SpillVec`; the dense `ram twist` tables remain the peak
live set but are spilled/reclaimed by the manager. **OQ 12 closed: GO for
disk-backed prover scratch; F-06b chunked proving is not required for 0.1.x.**
Productionizing the manager (real allocator/pool, budget accounting, scratch
location) is a separate follow-up task; this note is the probe report.


---

## 2026-12-23 — F-25 production manager follow-up (DONE)

P-03's transparent host memory manager was productionized as F-25 (historical
pre-F-48 opt-in interface; environment flags since removed pre-release and
replaced by the always-on `[memory] ram/scratch/scratch_dir` config; see
`spec/notes/f48-memory-config.md`). Same design as the probe: allocations
>= 1 MiB are file-backed `MAP_SHARED` mappings in a host-configured scratch
directory, unlinked at `mmap`/free; the prover and `Vec` clients are unchanged.

Measured on this host with current `images/js-v1` bundles (fixed seed,
`RAYON_NUM_THREADS=1 MALLOC_ARENA_MAX=1`; cgroup v2 `MemoryMax` enforced):

| workload (A=24) | baseline | manager on | RAM × | wall × |
|---|---:|---:|---:|---:|
| echo T=8,192 | 14.96 s, 1,995.5 MiB | 475 MiB cap: 44.02 s, 470.8 MiB peak RSS | 4.24× | 2.94× |
| credit-transfer T=262,144 | 52.53 s, 2,374.2 MiB | 450 MiB cap: 94.85 s, 449.1 MiB peak RSS | **5.29×** | **1.81×** |

- cgroup `memory.peak`: echo 498,073,600 B == 475 MiB max; ct 471,863,296 B
  (nominal max 471,859,200 B; +4 KiB accounting). `VmHWM` stayed within caps.
- Proofs byte-identical to manager-off baseline: echo sha256
  `ebf66424f0e81b00043205f40ae4592c10c9b1bf7b434d807c020b44e1538549`
  (246,686 B), ct sha256
  `9d0871ad5263aef7c1ce6d5b709a48e55521419d78cd84c8685b7ea90a41ba1c`
  (471,270 B); `zks verify` OK both (declared F-25/F-40/F-44 host; F-45).
- Manager stats: echo 81 file allocs / 3.78 GB cumulative / 2.03 GB peak live;
  ct 446 / 6.54 GB / 2.33 GB; `live_bytes=0` at exit, scratch dir empty.
- Full production details/tests: `spec/notes/f25-host-memory-manager.md`; TASKS/PLAN
  updated. F-40 tenant housekeeping remains the separate prover allocation-lifetime
  follow-up.
