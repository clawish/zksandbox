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
