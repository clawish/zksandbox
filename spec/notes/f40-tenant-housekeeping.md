# F-40 — prover tenant housekeeping (0.2.0)

**Status:** DONE 2026-12-23. **Type:** prover-side optimization only; no wire,
receipt, proof-format, circuit, layout, verifier, manifest, or image change.
Proofs remain byte-identical for the tested workloads.

> **F-48 interface update:** host memory is now always on and configured by
> `[memory] ram/scratch/scratch_dir` (see `spec/notes/f48-memory-config.md`);
> the old manager env flags used in the audit notes below were removed
> pre-release. "manager off/on" below refers to the historical measurement
> modes; current default-config runs use the `ram` budget and scratch spill.

## F-40a — audit

Baseline F-25 production manager at A=24 (`RAYON_NUM_THREADS=1
MALLOC_ARENA_MAX=1`, fixed seed, `/tmp` scratch):

| workload | file allocs | cumulative file bytes | peak live |
|---|---:|---:|---:|
| echo T=8,192 | 81 | 3,775,343,080 (3.52 GiB) | 2,031,333,512 (1.89 GiB) |
| credit-transfer T=262,144 | 446 | 6,540,013,716 (6.09 GiB) | 2,331,449,928 (2.17 GiB) |

`--memory-stats` + `ZKS_TRACE=1` phase marks (the pre-F-48 env stats switch in the audit) and a temporary
per-allocation audit of the two runs identified these top sites (all host-only
prover temporaries; none changes the committed table or transcript):

| site | size per allocation | live span | finding |
|---|---:|---|---|
| `zks-memcheck/twist.rs` `WriteLog` (`off`, `len`, `pos`, `m0val`, `cur`) | `2^a` words each (`2^24` at A=24: 128 MiB u64/usize arrays, 256 MiB `K` arrays) | ram twist only | ~0.94 GiB cumulative per run; `off`/`len`/`pos` are `<= T <= 2^26`, `cur` is a full clone of dense `m0val`, and `len` duplicated `off` differences. |
| `twist.rs` `rw_sumcheck_sparse` address rounds | 7 dense `K` tables×256 MiB = 1.75 GiB live at A=24 | ram twist only | `eq0`/`inc0` are constants, `phis` are affine functions of address bits, and `vtab`/`hist` are the only genuinely data-dependent tables. |
| `twist.rs` `twist_prove` val/final-memory rows | 2 dense `eq_table` allocations×256 MiB | val + final-memory sum-checks | only random access at `writes_addr[j]`; a split square-root `eq` table gives the same value with ~1 MiB instead of 512 MiB. |
| `zks-protocol` shared `ShoutPlan::new` columns | 31 columns: grow `n_rom=407,945` (6.22 MiB) → resize `rows=1,048,576` (16 MiB) | plan lifetime across shout→mosaic→PCS | ~1.0 GiB cumulative in shout; each column copied on growth and the whole 496 MiB table stayed live after `shout_prove` returned. |
| startup/`Derived`/witness `Vec` growth, PCS-open 64 MiB tables | many `Vec` doublings | startup/PCS open | noted as remaining follow-up opportunities; not needed for this pass and left unchanged to keep the diff bounded. |

No audited lifetime requires a circuit/prover interface change: all are internal
allocation representations or prover-only plan construction.

## F-40b — lifetime discipline (implemented)

- **Prover-only twist implementation** (`engine/crates/zks-memcheck/src/twist_prover.rs`):
  the optimized module is selected by the `prover` feature (`zks-prover` enables
  it); the verifier dependency graph keeps compiling the original
  `twist.rs`, so the pinned `verifier.wasm` stays byte-identical (`3e1f19c3…`).
  - `WriteLog` now stores compact `u32` CSR offsets, an active-cell list,
    per-active base values, and active lengths; it no longer allocates dense
    `len`/`pos`/`m0val`/`cur` arrays or clones `m0val`. `bind` walks only
    active cells. Cycle-round lookups fall back to `M_0` evaluation on demand.
  - Address rounds evaluate constant `eq0`/`inc0` and affine `phi` tables
    directly during each sum-check round and bind only the data-dependent
    `vtab` and address-histogram tables (3 dense tables instead of 7); the
    affine state is updated analytically after each challenge. Transcript
    messages and proof bytes are unchanged (exact field arithmetic).
  - Val/final-memory fixed-table lookups use the split `eq` table; these were
    the two temporary 256 MiB `K` tables.
- **Prover-side Shout plan builder** (`engine/crates/zks-prover/src/shout_plan.rs`):
  reserves each bytecode table column with `Vec::with_capacity(rows)` before
  filling instead of collecting `n_rom` entries and resizing to `2^rom_a`, so
  there is no grow/copy on every column. `prove.rs` drops the plan immediately
  after `shout_prove` (before mosaic/PCS), releasing the ~496 MiB table.
- **Feature wiring:** `zks-memcheck` has an optional `prover` feature; the
  prover crate enables it. No verifier/shared crate source change.

## F-40c — measurements (this host, 12 GiB RAM, 12 CPUs, Linux; `/tmp` scratch)

Bundles unchanged from F-25 (`/tmp/f25-fresh/echo.zks` 138,661 B sha256
`c7f4210f…ecbd`, `ct.zks` 16,096,507 B sha256 `28257980…9f01`); fixed seed
`000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f`;
`RAYON_NUM_THREADS=1 MALLOC_ARENA_MAX=1`; cgroup v2 `MemoryMax` enforced with
`systemd-run --user --scope -p MemoryMax=…`; manager scratch dir empty after each
run; `zks verify` → `OK`.

| workload (A=24) | manager | cap / enforcement | wall | peak RSS (VmHWM) | cgroup memory.peak | proof sha256 | verify |
|---|---|---:|---:|---:|---:|---|---|
| echo T=8,192 | off | none | 15.50 s | 1,035.5 MiB | n/a | `ebf66424…1538549` | OK |
| echo T=8,192 | on | 475 MiB cgroup | 24.66 s | 475.5 MiB | 498,073,600 B (= 475 MiB max) | same `ebf66424…1538549` | OK |
| credit-transfer T=262,144 | off | none | 51.57 s | 1,414.3 MiB | n/a | `9d0871ad…0a41ba1c` | OK |
| credit-transfer T=262,144 | on | 450 MiB cgroup | 80.85 s | 449.6 MiB | 471,859,200 B (= 450 MiB max) | same `9d0871ad…0a41ba1c` | OK |

- Manager accounting after F-40 (manager on, off/on proofs byte-identical):
  - echo: `file_allocs=73`, `file_bytes=1,426,532,836`, `peak_live_bytes=1,024,700,548`,
    `live_bytes=0`, `failures=0`.
  - credit-transfer: `file_allocs=407`, `file_bytes=3,988,862,752`,
    `peak_live_bytes=1,324,816,964`, `live_bytes=0`, `failures=0`.
- Improvement vs F-25 on this host (`spec/notes/f25-host-memory-manager.md`):
  - credit-transfer on: wall 94.85 → 80.85 s; cumulative spill bytes
    6,540,013,716 → 3,988,862,752 (-39.0%); allocs 446 → 407;
    peak live 2,331,449,928 → 1,324,816,964 (-43.2%); on/off wall ratio
    80.85 / 51.57 = **1.57×** (F-25 local 1.81×; 8 GB reviewer F-25 1.73×;
    ≤ P-03 1.56× is essentially met, target ~1.2× not reached).
  - echo on: wall 44.02 → 24.66 s; cumulative spill bytes
    3,775,343,080 → 1,426,532,836 (-62.2%); allocs 81 → 73;
    peak live 2,031,333,512 → 1,024,700,548 (-49.6%); on/off wall ratio
    24.66 / 15.50 = 1.59×.
- In-memory baselines did not regress; they improved (echo 1,995.5 → 1,035.5 MiB
  peak RSS; credit-transfer 2,374.2 → 1,414.3 MiB) because the same temporary
  dense tables were removed from the tenant path.
- Scratch files are unlinked at `mmap`/free: `scratch_files=0`, `live_bytes=0`
  after all four runs. Both proof hashes match F-25's declared-host evidence
  hashes (F-45c: echo 246,686 B `ebf66424…1538549`, credit-transfer 471,270 B
  `9d0871ad…0a41ba1c`), off and on byte-identical; `zks verify` OK.

## Verification (release builds)

- `cargo test --release --offline -p zks-prover`: 4 hostmem + 18 protocol + 1
  vector = 23 passed.
- `cargo test --release --offline -p zks-sdk --test sdk`: 7 passed.
- `cargo test --release --offline -p zks --test cli`: 5 passed.
- `cargo test --release --offline -p zks-memcheck --features prover`: 9 onehot
  + 10 shout + 22 twist + 8 vectors passed.
- `cargo test --release --offline -p zks-verifier`: 5 fuzz + 22 protocol + 1
  vector passed (with the verifier's pinned wasm path unaffected).
- `node compiler/tools/vector-runner.mjs`: PASS 102/102.
- `node compiler/tools/v05-release-gate.mjs`: PASS mandatory 10/10; gated F-05b
  and pending P-02 sweep explicitly not counted; `verifier.wasm` canonical
  rebuild remains 756,004 B sha256
  `3e1f19c39e9ac46a062717cf55c58edb242bca53670e86077a32f18b0ebb54a3`.
- F-44 large-example validation (`spec/notes/f44-large-example.md`): at
  T=1,048,576 the manager-on run under a 512 MiB cgroup cap uses 531 allocs /
  7,572,906,798 cumulative bytes / 1,785,702,711 peak live, 228.13 s, 511.6 MiB
  peak RSS, proof byte-identical to the 141.17 s / 2002.1 MiB in-memory run and
  `zks verify` OK; scratch empty.
- No A=28 proof on a constrained host; no protocol/receipt/circuit/layout/
  manifest/image change.
