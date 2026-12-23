# P-03 small probe — host memory manager (RAM+disk pool) with a plain-`Vec` client

Throwaway experiment (not production). Question: can a host memory manager provide
"virtual memory" backed by RAM + disk so a client that uses ordinary `Vec` — and
knows nothing about placement — can hold buffers larger than its RAM allowance?

## Design

- `probe.rs` installs a tenant-side `GlobalAlloc`: allocations `>= 1 MiB` go to a
  host-owned file under `/tmp/zksandbox-memprobe/` via `ftruncate` + file-backed
  `mmap(MAP_SHARED)`; small allocations use the system allocator. `dealloc`
  unmaps, closes and unlinks the file.
- Client code is just `vec![0u8; n]` + write + read-back checksum, twice
  (1024 MiB then 512 MiB after the first `Vec` is dropped). No manager type,
  no placement knowledge, no `SpillVec`.
- Run under a cgroup v2 memory cap (`MemoryMax=256M`) so the kernel must
  reclaim dirty file pages to disk while the client keeps touching a buffer
  ~4× larger than the cap.

## Run

```bash
./run.sh 256M
```

(Uses `rustc -O` and `systemd-run --user --scope -p MemoryMax=<limit>`; cgroup v2
memory controller required on the host.)

## Measured 2026-12-23 (this VPS, 7.6 GiB RAM, no swap, `/tmp` on ext4)

| | phase 1 | phase 2 |
|---|---:|---:|
| client `Vec` | 1024 MiB | 512 MiB |
| checksum (matches pattern `i % 251`) | 134217724496 ✅ | 67108862120 ✅ |
| `VmHWM` (process peak RSS) | 253.0 MiB | 255.2 MiB |
| cgroup `memory.peak` | — | **256.0 MiB** (== limit) |
| live manager bytes after phase | 0.0 MiB (leased) | 0.0 MiB (leased) |
| file-backed allocs / cumulative | 1 / 1024 MiB | 2 / 1536 MiB |
| wall clock | | **11.71 s** total (uncapped all-resident baseline: 7.06 s, `VmHWM` 1025.9 MiB) |

- Control (same 256 MiB cap, 600 MiB anonymous `mmap`): **OOM-killed** (exit 137).
  Anonymous Vec cannot exceed the cap; the managed, file-backed Vec can.
- After each phase `live=0.0 MiB` and `/tmp/zksandbox-memprobe/` is empty —
  release returns the space (disk file unlinked).
- cgroup peak pinned at exactly the cap while 1.25 GiB of client data was
  written and read: placement (RAM→disk writeback/reclaim) was transparent.
- Wall-clock cost: ~4.7 s more than the uncapped all-resident run (11.71 s vs 7.06 s) for 1.5 GiB of client traffic — that's the price of the warehouse, as expected.

## Prover run — LD_PRELOAD host manager (2026-12-23, 8 GB box)

`spill_malloc.c` builds into `spill.so` and interposes `malloc`/`free`/`realloc`/
`calloc`; allocations ≥1 MiB are file-backed via `mmap(MAP_SHARED)` in
`$ZKS_SPILL_DIR`, smaller ones stay on the C heap. The `zks` binary is
**unmodified** — the client never knows placement. Run:

```bash
gcc -shared -fPIC -O2 spill_malloc.c -o spill.so
cd ../.. && cargo build --locked --release -p zks    # inside engine/
systemd-run --user --scope -q -p MemoryMax=450M -- \
  bash probes/p03-mem-manager/run-prover-spill.sh ct /tmp/p03/ct.zks examples/credit-transfer/input.json
```

(`run-prover-spill.sh` uses `RAYON_NUM_THREADS=1 MALLOC_ARENA_MAX=1`, the fixed
seed, and reads the cgroup's `memory.peak` afterwards.)

| workload (A=24, RV64IM/c6) | in-memory baseline | spilled run | RAM reduction | wall ratio |
|---|---:|---:|---:|---:|
| echo, T=8,192 | 14.84 s, 1,996 MiB | **@475 MiB cap**: 28.33 s, peak RSS 470 MiB | 4.2× | 1.91× |
| echo, T=8,192 | — | @1 GiB cap: 24.22 s, peak RSS 1,018 MiB | 2.0× | 1.63× |
| credit-transfer, T=262,144 | 41.17 s, 2,374 MiB | **@450 MiB cap**: 64.41 s, peak RSS 448 MiB | **5.30×** | **1.56×** |
| credit-transfer, T=262,144 | — | @1.5 GiB cap: 55.14 s, peak RSS 1,516 MiB | 1.57× | 1.34× |

- **Proofs are byte-identical** to the in-memory baseline: echo sha256
  `4fb1f9c9…`, ct sha256 `c5bcc3db…`; both `zks verify` → `OK`.
- cgroup `memory.peak` pinned at exactly the cap in every spilled run (the
  limit was enforced, not merely estimated). `[spill]` counters: echo 75 big
  allocations, 3.5 GiB cumulative, peak live mapped 1.89 GiB; ct 429 big
  allocations, 5.92 GiB cumulative, peak live mapped 2.17 GiB. `map_live=0`
  at exit and `$ZKS_SPILL_DIR` empty afterwards (files unlinked at mmap time).
- At A=24 / T=262,144 the spill run meets the P-03 rule: **≥5× RAM reduction
  (2,374 → 448 MiB) for <2× wall (1.56×)**.
- P-03 is a probe: the allocator is a throwaway LD_PRELOAD shim (now also
  reachable via `plain.rs` for a plain `Vec` check). Productionizing the
  manager (in-prover pool / limit accounting / scratch location) is a separate
  follow-up task.
