# F-48 — host memory config, always-on manager, admission reconciliation (0.2.0)

**Status:** DONE 2026-12-23. **Type:** host-interface only; no wire, receipt,
proof-format, circuit, layout, manifest-schema, image-byte or verifier change.
The pinned verifier wasm remains `3e1f19c39e9ac46a062717cf55c58edb242bca53670e86077a32f18b0ebb54a3`
(756,004 B).

## F-48a — config parsing + CLI surface

- New `engine/crates/zks/src/config.rs` parses a dependency-free TOML subset
  for `[memory]` (`ram`, `scratch`, `scratch_dir`; `#` comments, quoted values;
  unknown sections/keys/duplicates/malformed values reject).
- Size parser accepts decimal bytes or an integer with `k`/`m`/`g` (and `kb`/
  `mb`/`gb`) binary suffix; `ram` must be > 0, `scratch = 0` is pure RAM.
  `scratch_dir` expands `~`/`~/...`; defaults are `ram=1g`, `scratch=2g`,
  `scratch_dir=~/.zksandbox/tmp`.
- Resolution precedence: `--config <path>` > nearest project
  `.zksandbox/config.toml` ancestor > `~/.zksandbox/config.toml` > defaults;
  per-run `--ram <size>` / `--scratch <size>` override. Zero config works
  silently.
- `zks init` writes a commented template to `./.zksandbox/config.toml`;
  `zks init --global` writes `~/.zksandbox/config.toml`. It never auto-runs and
  refuses to overwrite an existing file.
- Flags `--config`, `--ram`, `--scratch`, `--memory-stats` are accepted by
  `run`, `prove`, `prerun` and `doctor`. `--max-memory-bytes` is removed with
  the old host interface.
- `zks doctor` prints effective `ram`/`scratch`/`scratch_dir` with source
  (`default`, `flag --ram`, `flag --scratch`, or `file <path>`), scratch free
  space, effective pool capacity and live/peak accounting.
- Tests: config parser/size unit tests plus CLI integration coverage for
  precedence, malformed files, sizes, init/refuse-overwrite, zero-config and
  doctor output.

## F-48b — manager always-on + budget accounting

- `engine/crates/zks-prover/src/hostmem.rs` initializes unconditionally from
  the resolved `MemoryConfig { ram_bytes, scratch_bytes, scratch_dir }`; all
  legacy manager environment variables are removed from code, docs and tests.
  `CountAlloc`/`CountingAlloc` small allocations stay on the system heap;
  managed allocations (>= 1 MiB internal threshold) are served from the RAM
  budget first (anonymous mapping), then spill to file-backed `MAP_SHARED`
  scratch up to the scratch budget and available disk space. Scratch files are
  unlinked at `mmap`, and freed/released on exit.
- `scratch = 0` creates no scratch dir/files and is pure RAM. A scratch dir on
  tmpfs/ramfs, uncreatable, or with no free space is rejected clearly before
  work starts and in `doctor` (FAIL). Effective capacity is
  `ram + min(scratch, scratch_free)` (or `ram` for pure RAM).
- `zks doctor` reports `ram_bytes`, `scratch_bytes`, `scratch_dir`,
  `scratch_free_bytes`, `pool_capacity_bytes`, `ram_live_bytes`,
  `ram_peak_live_bytes`, `scratch_live_bytes`, `scratch_peak_live_bytes`,
  `live_bytes`, `peak_live_bytes`, `file_allocs`, `failures`; `--memory-stats`
  prints the `[host-memory]` exit accounting line without env flags.
- Updated docs (`docs/cli.md`, `README.md`, `docs/overview.md`,
  `packages/cli/README.md`, `engine/README.md`) and spec §1.2/§4.4/§9.3 from
  the env table to `[memory]` config and flags.

## F-48c — admission reconciliation + evidence

### Model and gate

- `compiler/crates/zkvm-receipt/src/prover_budget.rs` footprint model is
  recalibrated to the post-F-40 tenant-housekeeping measurements:
  `base = 256 MiB`, `bytes_per_ram_word = 64`, `bytes_per_trace_cycle = 768`.
  At A=24 the dense term is 1 GiB; estimates are:
  - echo T=8,192: 1,286 MiB (1,348,468,736 B);
  - credit-transfer T=262,144: 1,472 MiB (1,543,503,872 B);
  - credit-transfer-batch T=1,048,576: 2,048 MiB (2,147,483,648 B).
- `zks_sdk::preflight_memory_pool(A,T)` admits against the configured pool
  capacity (`ram + min(scratch, scratch_free)`); `prove_with_pool[_limits]`
  execute/trace once, enforce optional `--max-t`, admit, then prove. A refusal
  is a clean out-of-model host failure (no proof, instance or receipt; no
  guest status). `zks prove` and `zks run` use this gate; `scratch=0` is pure
  RAM via the same accounting.
- The old conservative model estimated 6,509,559,808 B for A=24/T=2^20 and
  refused the default `ram=1g+scratch=2g` (3 GiB) pool even though actual
  post-F-40 peak live is 1,785,702,711 B. The recalibrated estimate fits the
  default pool with headroom and still refuses a genuinely too-small pool.

### Verification (current declared 12 GiB WSL2 host, 12 CPUs, ext4; pinned
`clang/lld 20.1.2`, `rustc/cargo 1.100.1`; no 8 GB host was reachable in this
session)

Bundles compiled from current `images/js-v1` with `zks compile` (fixed seed
`000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f`;
`RAYON_NUM_THREADS=1 MALLOC_ARENA_MAX=1`):

| bundle | bytes | sha256 |
|---|---:|---|
| `echo.zks` | 138,661 | `c7f4210f5ba7d9803b944013a4af58f443aed7c8930ed1cbb805fc3ae8e6ecbd` |
| `credit-transfer.zks` | 16,096,507 | `28257980fe1f24aa9ca0eca26f0a100a5595460ddff7d9e4428e6d66f3c99f01` |
| `credit-transfer-batch.zks` | 20,139,175 | `4765f61c521c6ed038203138439a2b19da0bf7d003db75e00a5034eb10553566` |

All runs used **default config** (no config file; `ram=1g`, `scratch=2g`,
`scratch_dir=~/.zksandbox/tmp`), `zks prove --memory-stats`, then
`zks verify`:

| workload (A=24) | T | wall | peak RSS | proof bytes / sha256 | verify | scratch files after |
|---|---:|---:|---:|---|---|---:|
| echo | 8,192 | 14.59 s | 1,043,752 KiB | 246,686 B `ebf66424f0e81b00043205f40ae4592c10c9b1bf7b434d807c020b44e1538549` | OK | 0 |
| credit-transfer | 262,144 | 51.83 s | 1,435,400 KiB | 471,270 B `9d0871ad5263aef7c1ce6d5b709a48e55521419d78cd84c8685b7ea90a41ba1c` | OK | 0 |
| credit-transfer-batch | 1,048,576 | 2:39.55 | 2,059,356 KiB | 569,142 B `8cc3689cc1609f34dbbd47fa669a223be2473f1144dd624665f85c8e04ff64d9` | OK | 0 |

Proof hashes/sizes are **byte-identical** to the declared-host F-40/F-44
baselines above. Manager accounting at exit:

- echo: `ram_allocs=67 ram_bytes_total=1412135268 ram_peak_live_bytes=1024700548`
  `file_allocs=0 file_bytes=0 scratch_peak_live_bytes=0 peak_live_bytes=1024700548`
  (fits the 1g RAM budget; no spill).
- credit-transfer: `ram_allocs=389 ram_bytes_total=3540954840 ram_peak_live_bytes=1056381508`
  `file_allocs=1 file_bytes=268435456 scratch_peak_live_bytes=268435456 peak_live_bytes=1324816964`
  (peak live 1,324,816,964 B matches F-40 exactly; one 256 MiB spill).
- credit-transfer-batch: `ram_allocs=468 ram_bytes_total=4716384518 ram_peak_live_bytes=1065855287`
  `file_allocs=46 file_bytes=2659188736 scratch_peak_live_bytes=805306368 peak_live_bytes=1785702711`
  (peak live 1,785,702,711 B matches F-44 exactly).
- All three left `~/.zksandbox/tmp` empty (`live_bytes=0`, `failures=0`,
  `cap_refusals=0`); `zks verify` printed `OK` for every proof.

Clean refusal below capacity: the same batch bundle with
`--ram 512m --scratch 1g` (1.5 GiB < 2 GiB estimate) printed
`out-of-model host failure: host memory pool too small before proving: image A=24,
padded T=1048576, estimated footprint 2147483648 bytes > pool capacity
1610612736 bytes (ram 536870912 + scratch 1073741824 bytes, ...); no proof and
no receipt produced` and wrote no proof file. Raw `zks prove` on the A=4 test
fibonacci guest with `--ram 32m --scratch 0` likewise refused the A=4/T=64
estimate (~256 MiB) pre-proof with no proof file.

### Verification commands and results

- `cargo test --release --offline -p zks-prover`: 6 hostmem unit tests pass
  (pure RAM, spill/unlink, realloc/alignment, pool exhaustion, small heap,
  tmpfs rejection) + 18 protocol + 1 vector (25 tests).
- `cargo test --release --offline -p zks-sdk --test sdk`: 8 passed (including
  configured 1g+2g pool admission for A=24/T=2^20 and refusal for T=2^22).
- `cargo test --release --offline -p zks --test cli`: 7 passed (config
  precedence/init/malformed/zero-config, tmpfs refusal, defaults/pure-RAM proof
  identity + stats/doctor, too-small-pool pre-proof refusal, public flow).
- `cargo test --offline -p zkvm-receipt --test prover_budget` (compiler
  workspace): 2 passed with recalibrated model and A=24/T=2^20 default fit.
- `node compiler/tools/vector-runner.mjs`: PASS 102/102 (78 runtime / 24 gaps).
- `node compiler/tools/v05-release-gate.mjs`: PASS mandatory 10/10; F-05b
  remains explicitly GATED and P-02 sweep explicitly PENDING (not counted).

No wire/receipt/circuit/layout/manifest/image/verifier change; host settings
never enter the receipt.


## 2026-12-24 — scope clarifications (owner Q&A)

- The host pool is a **process-wide** budget for managed allocations
  (>=1 MiB internal threshold) across the whole host-side computation:
  execution/trace buffers, guest-runtime allocations on the host, witness and
  prover tables. It is **not** a prover-only budget; small allocations stay on
  the system heap.
- Phases (execute/trace -> witness -> commit -> ram twist -> pcs open) share the
  pool and **peaks stack**: `prove_with_pool_limits` keeps the execution `ex`
  alive into `prove_execution`; there is no phase reset. P-03 phase tables show
  this; no automated per-phase memory-percentage test exists yet.
- `run_memory_limit`/`max_image_memory_bytes` are separate attested semantic
  guest limits (address-space ceiling), not a host partition. A bigger host
  never enlarges them; a tiny host pool refuses before proving
  (`host memory pool too small before proving`, observed with `--ram 32m
  --scratch 0`: estimate 1,392,508,928 B > pool 33,554,432 B).
- `zks doctor` currently PASSes even when the pool is below the image's
  minimum admission footprint; F-51 adds a derived recommended minimum and a
  **non-fatal WARN** (owner: future smaller images may use smaller pools).
  Admission refusal remains the hard gate.

## F-51 — `zks doctor` recommended minimum pool warning (2026-12-24)

- `zks doctor` now derives the recommended minimum host pool for the
  active/default image profile (`[image] default` if configured, else bundled
  `js-v1`) from `zkvm-receipt::prover_budget` at the smallest baseline padded
  `T = 65,536` (F-23/F-48 baseline; no hardcoded byte count). For `js-v1`
  (`A=24`) the model gives `1,392,508,928` bytes ≈ `1.30 GiB`:
  `256 MiB base + 64 B × 2^24 RAM words + 768 B × 65,536 trace cycles`.
- `memory fit` prints the recommended minimum alongside the configured pool
  capacity. When `pool_capacity_bytes < recommended_min`, it prints a
  non-fatal `WARN` naming both sizes, the image/A/T and the hint to increase
  `[memory] ram/scratch`; doctor exits 0 (`result: PASS` with warnings) because
  future smaller images may legitimately use smaller pools. The pre-proof
  admission refusal (`host memory pool too small before proving`) remains the
  hard gate; no admission/proof/receipt/runtime/image change.
- Observations on the 12 GiB WSL host:
  - `zks doctor --ram 32m --scratch 0` → `memory fit: WARN (pool 32.00 MiB is
    below the recommended minimum ~1.30 GiB for image js-v1 (A=24, padded
    T=65536); ...)`, overall exit 0/PASS (1 warning).
  - `zks doctor` defaults `1g+2g` → `memory fit: PASS (host memory pool
    capacity 3.00 GiB ... recommended minimum ~1.30 GiB ...)`.
  - Clarification on the brief's `--ram 512m --scratch 1g`: that pool is
    `1.50 GiB` (`1,610,612,736 B`), which is **above** the derived
    `1.30 GiB` (`1,392,508,928 B`) minimum, so it prints `PASS` with the
    recommended minimum shown; `--ram 512m --scratch 0` (`512 MiB`) is the
    sub-minimum case and prints `WARN`. No rule change was made to force a
    warning for a pool above the derived minimum.


## 2026-12-25 — P-11 outcome and F-48e Option C plan

- Probe P-11 (`spec/notes/p11-explicit-paging.md`, `probes/p11-explicit-paging/`)
  verdict **GO_WITH_CONDITIONS**: explicit bounded blockstore over ordinary file
  I/O pages the dense A=24 twist `hist`/`vtab` (768 MiB) at 1.02–1.09× local
  in-memory wall (CT 53.07→54.7–57.7 s; batch paired 1.005–1.008×), faster than
  the 8 GB cgroup reference, byte-identical proofs (`9d0871ad…`, `8cc3689c…`),
  `zks verify OK`; RSS = non-paged floor (~1,047 MiB) + bounded cache.
- Conditions: only twist tables paged; ~1 GiB non-paged floor remains;
  `m0_list` (128 MiB) random access thrashes below a 128 MiB cache → pinned
  window or address-sorted/chunked access; final A/B on the 8 GB box pending.
- Owner chose **Option C** for F-48e: `ram` = hard resident-RAM cap enforced by
  explicit paged prover tables/bounded cache, scratch = disk capacity, cgroup
  optional. Slices F-48e.1–.5 in `tasks/feature/F-48e-tasks.md`; current mmap
  manager is interim and must not be documented as a total RSS cap until .5.
