# F-25 — host memory manager (productionization of P-03)

**Status:** DONE 2026-12-23 (0.2.0 host feature). **Type:** host-side only; no
protocol, receipt, proof-format, verifier, circuit, image, manifest, or wire change.
Clients allocate and free ordinary `Vec` memory and never observe placement.

## Implementation

### F-25a — manager allocator/pool (`engine/crates/zks-prover/src/hostmem.rs`)

- `CountingAlloc` (the global allocator installed by the `zks` CLI, live/peak heap
  accounting unchanged) now delegates through `hostmem`:
  - **Default off:** when `ZKS_HOST_MEMORY_MANAGER` is unset/0, every operation
    forwards to `System` exactly as before; no scratch files, no extra output.
  - **On:** allocations `>= ZKS_HOST_MEMORY_THRESHOLD_BYTES` (default **1 MiB**) are
    backed by a fresh file in `ZKS_HOST_MEMORY_DIR` (default
    `<temp>/zksandbox-host-memory`) via `open(O_CREAT|O_TRUNC|O_CLOEXEC)` →
    `ftruncate` → `mmap(PROT_READ|PROT_WRITE, MAP_SHARED)`; the file is `close`d and
    `unlink`ed immediately after `mmap`. Smaller allocations stay on the system heap.
  - `dealloc` unmaps the recorded mapping (page-rounded `map_len`) and releases its
    live accounting; files never remain on disk after free or process exit.
  - `realloc` handles small↔small (`System::realloc`), small↔big (alloc/copy/free),
    big↔big in-place growth/shrink when it fits the existing mapping, and growing
    big↔big by a new mapping + copy + unmap. Big allocations carry a `BigHeader`
    (magic, requested size, mapping length, **mapping base pointer**) immediately
    before the returned pointer (64-byte reserve, any alignment supported by
    overmapping); the aligned base-pointer fix means an aligned allocation's
    deallocation always unmaps the true mapping base, never the aligned user pointer.
  - `alloc_zeroed` big mappings are fresh zero-filled files; small uses
    `System::alloc_zeroed`.
- Environment configuration (documented in `docs/cli.md`):

  | variable | meaning |
  |---|---|
  | `ZKS_HOST_MEMORY_MANAGER=1` | enable manager (default off) |
  | `ZKS_HOST_MEMORY_DIR=<path>` | scratch directory (default `<temp>/zksandbox-host-memory`) |
  | `ZKS_HOST_MEMORY_THRESHOLD_BYTES=<n>` | file-backed threshold (default 1 MiB) |
  | `ZKS_HOST_MEMORY_CAP_BYTES=<n>` | optional pool cap (admission capacity and live managed-byte limit) |
  | `ZKS_HOST_MEMORY_STATS=1` | print one `[host-memory]` accounting line at CLI exit |

  The exit stats line records `enabled`, `dir`, `threshold_bytes`, `cap`,
  `free_bytes`, `file_allocs`, `file_bytes` (cumulative requested managed bytes),
  `live_bytes`, `peak_live_bytes`, `failures`, `cap_refusals`, and
  `system_fallbacks`. Live/peak heap accounting (`ZKS_TRACE`) still counts all
  allocations as before.

### F-25b — admission, pool capacity, failure semantics, doctor

- `hostmem::pool_info(ram_budget)` reports manager configuration, scratch directory
  free space (`statvfs`), optional cap, effective pool capacity
  `min(scratch_free + ram_budget, cap)`, and live/peak accounting.
- Admission (`zks_sdk::preflight_memory_budget`, used by
  `prove_with_budget`/`prove_with_limits` and CLI preflight) keeps the existing
  out-of-model pattern:
  - manager **off**: unchanged `HostProverConfig::new(max_memory_bytes).admit(A,T)`
    estimate gate;
  - manager **on**: estimated footprint is admitted against the effective pool
    capacity (`scratch_free + prover.max_memory_bytes`, bounded by the optional
    `ZKS_HOST_MEMORY_CAP_BYTES`). A missing/unwritable scratch directory, invalid
    manager config, or exhausted pool refuses before proving with a clear
    `out-of-model host failure: host memory pool … no proof and no receipt produced`
    error; no proof/instance/receipt file is written and no guest status is forged.
  - `zks prove` (public and raw) uses the default 5 GiB budget when the manager is
    active and no `--max-memory-bytes` is given; `zks run` uses the same
    manager-aware preflight and executes/traces once via `prove_with_limits` before
    admission/proving. With the manager off these paths keep the pre-F-25 behavior.
  - If an allocation still cannot be satisfied during proving, the CLI global
    allocator exits cleanly with a fixed `out-of-model host failure: host memory
    manager … no proof and no receipt produced` message (exit 1) instead of an
    OOM-abort signal; admission normally catches cap exhaustion first.
- `zks doctor` (existing PASS/FAIL semantics kept) now prints:
  - `host memory manager: OFF (...)` when disabled, or
    `host memory manager: ON dir=… threshold_bytes=… cap_bytes=… scratch_free_bytes=… pool_capacity_bytes=… file_allocs=… live_bytes=… peak_live_bytes=… failures=…`
  - `memory fit`: with the manager **off**, the original RAM/cgroup-availability
    check is unchanged; with the manager **on**, fit is checked against effective
    pool capacity (`min(scratch_free + prover budget, cap)`) instead of RAM-only
    availability, so a constrained host with sufficient scratch pool PASSes.
  - `memory manager: PASS (...)` with the pool capacity breakdown (or `FAIL` on a
    directory/config error, `WARN` if free space cannot be read).
  - Unit tests cover off/default forwarding, big alloc/free/realloc round-trips,
    alignment base-pointer deallocation, file unlink, zeroing, cap refusal/recovery,
    and small-allocation system-heap placement. A CLI integration test checks
    manager-off/on proof byte identity, `zks verify` OK, stats line, doctor output,
    empty scratch directory, and cap refusal with no proof file.

### F-25c — A=24 measurements (this host, 12 GiB RAM, glibc Linux, `/tmp` ext4)

Built bundles with current `images/js-v1`:
- echo: `examples/echo/script.js` → `/tmp/f25/echo.zks` 138,661 B sha256
  `c7f4210f5ba7d9803b944013a4af58f443aed7c8930ed1cbb805fc3ae8e6ecbd`
- credit-transfer: `examples/credit-transfer/script.js` → `/tmp/f25/ct.zks`
  16,096,507 B sha256
  `28257980fe1f24aa9ca0eca26f0a100a5595460ddff7d9e4428e6d66f3c99f01`

All runs used the fixed seed
`000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f`,
`RAYON_NUM_THREADS=1`, `MALLOC_ARENA_MAX=1`.

| workload (A=24) | manager | cap / enforcement | wall | peak RSS (VmHWM) | cgroup memory.peak | proof sha256 | verify |
|---|---|---:|---:|---:|---:|---|---|
| echo T=8,192 | off (baseline) | none | 14.96 s | 1,995.5 MiB | n/a | 246,686 B `ebf66424f0e81b00043205f40ae4592c10c9b1bf7b434d807c020b44e1538549` | OK |
| echo T=8,192 | on | 475 MiB cgroup | 44.02 s | **470.8 MiB** | 498,073,600 B (= 475 MiB max) | same 246,686 B `ebf66424…1538549` | OK |
| credit-transfer T=262,144 | off (baseline) | none | 52.53 s | 2,374.2 MiB | n/a | 471,270 B `9d0871ad5263aef7c1ce6d5b709a48e55521419d78cd84c8685b7ea90a41ba1c` | OK |
| credit-transfer T=262,144 | on | 450 MiB cgroup | 94.85 s | **449.1 MiB** | 471,863,296 B (nominal max 471,859,200 B + 4 KiB page accounting) | same 471,270 B `9d0871ad…0a41ba1c` | OK |

- Scratch accounting: echo `file_allocs=81 file_bytes=3,775,343,080 live_bytes=0
  peak_live_bytes=2,031,333,512 failures=0`; credit-transfer `file_allocs=446
  file_bytes=6,540,013,716 live_bytes=0 peak_live_bytes=2,331,449,928 failures=0`.
  `/tmp/f25/spill` was empty after each run (files unlinked at mmap); `zks verify`
  returned `OK` for both proofs.
- RSS reduction: echo 1995.5 → 470.8 MiB (4.24×), credit-transfer 2374.2 → 449.1
  MiB (5.29×). Baseline vs P-03 probe reference: echo 14.96 s/1995.5 MiB (probe
  14.84/1996), ct 52.53 s/2374.2 MiB (probe 41.17/2374) — same baseline shape;
  production manager P-03 comparison: echo 44.02 s/470.8 vs probe 28.33/470,
  ct 94.85 s/449.1 vs probe 64.41/448 (wall slower on this host's disk/writeback;
  cap and byte-identical proofs respected). Credit-transfer under the ≤475 MiB cap
  meets the P-03 rule at 5.29× RAM reduction in 1.81× wall.

**Declared build host (F-45c):** all hashes in this note are aligned on the
12 GiB WSL2 host with the pinned image toolchain in
`compiler/toolchain-versions.json` (Ubuntu clang/lld 20.1.2, rustc 1.100.1) and
the F-45 path-independent runtime-ABI build. `images/check-build-repro.sh`
reproduces the same bundle/vk/proof bytes from two clean checkout paths. The
earlier 8 GB box values (`4fb1f9c9…`, `c5bcc3db…`, 247,406/473,766 B) came from
clang-18 aliased as `clang-20` and are superseded; the toolchain preflight now
rejects that alias (`spec/notes/f45-build-determinism.md`).

## Follow-up notes

- F-40 (prover tenant housekeeping) is complete (`spec/notes/f40-tenant-housekeeping.md`,
  2026-12-23). On this host the same A=24 manager runs now use echo 73 allocs /
  1,426,532,836 cumulative bytes / 1,024,700,548 peak live (was 81 /
  3,775,343,080 / 2,031,333,512) and credit-transfer 407 allocs /
  3,988,862,752 / 1,324,816,964 (was 446 / 6,540,013,716 / 2,331,449,928);
  on-cap walls improve to echo 24.66 s and credit-transfer 80.85 s with proofs
  byte-identical and `zks verify` OK. No manager interface or proof bytes changed.
- F-44 large-example showcase (`spec/notes/f44-large-example.md`, 2026-12-23):
  `examples/credit-transfer-batch` T=1,048,576 (8 accounts/8 transfers, 576 B
  input, 225 B output) proves manager-off in 141.17 s / 2002.1 MiB peak RSS
  (under a 6 GiB protective cap; default 5 GiB budget refuses with estimate
  6,509,559,808 B) and manager-on under `MemoryMax=512M` in 228.13 s / 511.6 MiB
  peak RSS (cgroup peak 537,112,576 B), proof sha256 `8cc3689c…4ff64d9`
  byte-identical and `zks verify` OK; scratch empty, `file_allocs=531`,
  `file_bytes=7,572,906,798`, `peak_live_bytes=1,785,702,711`.
- The estimate gate is conservative (it can refuse a pool cap below the model's
  footprint estimate even when actual RSS would fit); the cap is host operational
  configuration, not a receipt/guest field.
- No A=28 proof was attempted on this host.

## Verification (2026-12-23, release builds)

- `cargo test --release --offline -p zks-prover`: 4 hostmem unit tests + 18
  protocol + 1 vector = 23 passed.
- `cargo test --release --offline -p zks-sdk --test sdk`: 7 passed.
- `cargo test --release --offline -p zks --test cli` (full binary, tests in
  parallel): 5 passed repeatedly (including
  `host_memory_manager_proof_identity_stats_doctor_and_pool_refusal`, checking
  manager-off/on proof byte identity, `zks verify` OK, stats line, doctor
  pool-aware memory fit + output, empty scratch dir, and cap refusal with no
  proof file). The doctor case passes an explicit budget larger than host RAM
  (`1 TiB`) with the manager enabled, so it depends on pool capacity rather than
  concurrent tests' RAM use; with the manager off the RAM-only fit contract is
  unchanged.
- F-45c evidence alignment: declared-host proof hashes/sizes are echo
  `ebf66424…1538549` (246,686 B) and credit-transfer `9d0871ad…0a41ba1c`
  (471,270 B), off and on identical, `zks verify` OK; the old box values are
  labeled in `spec/notes/f45-build-determinism.md`.
- `cargo check --offline -p zkvm-backend` (compiler workspace + lockfile
  dependency wiring) passed.
- `verifier/build.sh` canonical rebuild reproduces pinned `verifier.wasm`
  756,004 B sha256
  `3e1f19c39e9ac46a062717cf55c58edb242bca53670e86077a32f18b0ebb54a3` unchanged.
- `node compiler/tools/vector-runner.mjs`: PASS 102/102 (78 runtime / 24 gaps).
- `node compiler/tools/v05-release-gate.mjs`: PASS mandatory 10/10 (V-01 live
  evidence, V-02, V-03, V-04, V-05a/b, F-08 dep/scan/Node/browser/deterministic
  build); gated F-05b and pending P-02 sweep explicitly not counted.
