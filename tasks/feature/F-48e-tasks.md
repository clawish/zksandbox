# F-48e — hard `[memory] ram` cap via explicit managed paging (Option C)

**Status:** DONE 2026-12-30 (owner 2026-12-25; closed by F-48e.6 runtime
enforcement). Owner ruling: `ram` must be a real maximum
resident-RAM budget a user can trust; use **Option C — explicit managed paging /
bounded cache + ordinary file I/O in our own code** (not cgroup dependence, not
madvise as the contract). cgroup stays optional hardening. **Type:** host memory
manager + prover table storage + admission + docs/tests; no proof/receipt/image/
wire change. Feasibility: P-11 `GO_WITH_CONDITIONS`
(`spec/notes/p11-explicit-paging.md`, `probes/p11-explicit-paging/`).

## Contract (target)

- `[memory] ram = X` → hard cap on the run's **process resident memory**: bounded
  paging cache (`cache_bytes` in `zks-paged`) + non-paged live data + pinned
  random-access window + small documented fixed overhead. A run admitted under
  `ram=X` must stay near X (say ≤ X + fixed allowance), never OOM/exit 137;
  slower is acceptable. OS page cache for pread/pwrite is kernel-managed,
  reclaimable, and **outside `ram`** — state this explicitly; a host cgroup may
  bound total host memory (F-48e.5 measures both with/without cgroup).
- `scratch = Y` → disk capacity only (paging/backing files; no unbounded mmap
  page-cache working set). Working set is our bounded cache; eviction policy
  ours (CLOCK/LRU, block-aligned, sequential prefetch).
- Admission refuses **only** when logical footprint needs more than `ram+scratch` /
  free disk (or a required random-access working set cannot fit the budget) —
  clear out-of-model message; otherwise completes with byte-identical proofs.
- Guest `run_memory_limit` unchanged; placement still invisible; timeout F-53
  independent.
- **Runtime enforcement (F-48e.6, owner ruling 2026-12-30):** a run that would
  exceed `ram` (plus the documented fixed allowance) must be stopped by our
  own accounting/allocation path with an explicit memory-cap error naming
  `ram`, non-zero exit, and no proof/instance/receipt. A completed proof with
  peak RSS above the cap, or a bare OOM/SIGKILL, is a failure of the contract.
  External cgroups are optional hardening, not the mechanism.
- **Do not advertise `ram` as a total hard cap in docs/doctor until F-48e.5
  and F-48e.6 close** — closed 2026-12-30: both F-48e.5 and F-48e.6 closed;
  `ram` is now advertised as the total process resident-memory cap for A=24
  CT/batch, enforced at runtime by F-48e.6.

## Slices (one commit each; report per slice)

### F-48e.1 — promote probe blockstore to maintained crate `zks-paged` — **DONE 2026-12-25**
- Move/rewrite `probes/p11-explicit-paging/blockstore` (`p06-blockstore`) into a
  maintained engine workspace crate (e.g. `engine/crates/zks-paged`): typed
  `PagedTable<T>`, fixed-size blocks (default 256 KiB), CLOCK + sequential
  prefetch depth 2, LRU optional, LRU/CLOCK deterministic, unlink-at-open
  backing files in `scratch_dir`, clear error types (`EIO`/space/`ram`/cache),
  stats/telemetry (reads, writes, hits/misses, evictions, writebacks, bytes),
  platform file-ext abstraction (Unix now, Windows hook for F-42), unit tests
  (roundtrip/fold/bounds/reopen/no leftovers/crash-safe temp files).
- No production prover wiring yet; feature-gated consumers only.

### F-48e.1b — zks-paged API cleanup from F-48e.1 review — **DONE 2026-12-25**
- Rename `Config.ram_budget` → `cache_bytes` (or `cache_budget`) so the cache
  portion is never confused with total `[memory] ram`; update call sites, tests,
  README/notes, stats line. Keep defaults (256 MiB cache, 256 KiB blocks,
  prefetch 2, CLOCK).
- Add safety comments on every unsafe block (AlignedBuf raw ptr, unaligned
  read/write casts, zero_vec::set_len) and document the `T` requirements
  (Copy + Send + Sync + 'static, align_of ≤64, all-zero-bit valid).
- Document single-thread/global-mutex serialization and its expected effect on
  parallel folds (F-48e.3 measures; note as accepted until then).
- Keep tests green; no production wiring; no behavior change.
- **Evidence:** `Config.cache_bytes` + `[zks-paged] cache_bytes=` stats (defaults
  unchanged); `// SAFETY:` on every unsafe block; `T` requirements and
  `Arc<Mutex<Inner>>` serialization/parallel-fold contention documented;
  `cargo test --offline -p zks-paged` 14 passed (2 unit + 12 integration);
  `cargo build --offline --release -p zks` unchanged; vector-runner 102/102;
  V-05 mandatory 10/10.

### F-48e.2 — `ram` budget model, config, admission, doctor — **DONE 2026-12-25**
- Define budget partition for a given `ram` X: non-paged fixed/metadata floor
  (target ≤ small overhead) + pinned random-access window (needed for `m0_list`
  at A=24: 128 MiB if raw random access; or 0 if address-sorted/chunked) +
  streaming caches for twist/witness/commit/PCS; publish formulas + defaults
  (P-11 suggests 256 MiB baseline: ~128 pinned + 64–96 twist + 32–48 other +
  ~16 overhead; 448–512 MiB for T=2^20; scale or fixed minimums for X).
- `[memory] ram` semantics = total resident budget; `scratch` = disk backing;
  admission checks logical footprint vs `ram+scratch`, and checks the budget can
  hold required pinned window + minimum streams (fail cleanly if not).
- `doctor` shows effective budget/partition + whether current build satisfies
  hard cap; add warning while interim F-48 manager remains.
- Tests: budget partition formulas, refusal paths, config precedence, no change
  to run_memory_limit/guest semantics.
- **Evidence:** partition constants + `RamBudgetPartition` in
  `compiler/crates/zkvm-receipt/src/prover_budget.rs` (16 MiB floor + pinned
  m0_list window `8*2^A` for A in 21..=28: 32/64/128/256 MiB at A=22/23/24/25,
  2 GiB at A=28, A<=20 folded into floor, A>28 refused; >=112 MiB streams =
  64 twist + 48 other; 256 MiB baseline at A=24; 448 MiB recommended at
  A=24/T=2^20; invalid padded T reported as input error);
  `zks_sdk::preflight_memory_pool` adds RAM-partition admission alongside the
  existing `ram+scratch` footprint gate; `zks doctor` prints `budget partition`
  + interim `hard resident cap: WARN` while retaining F-51 minimum-pool WARN.
  Verified: `zkvm-receipt`, `zks-sdk`, `zks-paged`, `cargo test -p zks --test cli`
  (13 passed incl. partition/precedence/refusal + proof identity),
  vector-runner 102/102, f16-gc-gate PASS, V-05 mandatory 11/11;
  `verifier.wasm` `3e1f19c3…` unchanged; no proof/receipt/image/wire change.

### F-48e.3 — migrate dense twist tables + `m0_list` — **DONE 2026-12-25**
- Replace dense A=24 `hist`/`vtab` twist tables (768 MiB) with `PagedTable<K>`
  per P-11 gated code; prove byte-identical proofs and verify OK for
  credit-transfer T=262,144 and batch T=2^20.
- Handle `m0_list` (128 MiB) random access: pinned window when cache budget
  allows, else address-sorted / reordered access (choose with measurements);
  no 34 GB read thrash; document chosen policy.
- Gates: vector runner 102/102, V-05 10/10, extension gates, proof hashes
  unchanged; add a bounded-RSS regression test (RSS ≤ budget + allowance).
- At this slice the remaining non-paged floor still exists (measured residual
  ~989–992 MiB CT pinned / ~1,131 MiB CT address-sorted / ~1,944–1,948 MiB
  batch, the latter overlapping the legacy F-48 mmap spill) — do not claim
  total cap yet.
- **Evidence:** `zks_paged::configure_prover` wired from `hostmem::init` with
  resolved `[memory] ram` + `scratch_dir`; `zks-memcheck::paged` pages the
  dense `hist`/`vtab` tables as `PagedTable<K>` (256 KiB blocks, CLOCK,
  prefetch 2) with `cache_bytes` from the F-48e.2 partition (112/304/368/880
  MiB at ram=256 MiB/448 MiB/512 MiB/1 GiB; A>=24 only, A<=23 stays in memory).
  `m0_list` policy: `Pinned` resident dense `Vec<u64>` (128 MiB window) when
  `ram >= floor + 8*2^A + 112 MiB` (A=24: 256 MiB), else `AddressSorted`
  `PagedTable<u64>` (16 MiB stream) with sorted-key loads in WriteLog / Inc /
  `M_0~` and `build_witness_lean_paged` (no thrash). `preflight_memory_pool`
  admits `Pinned` if it fits else `AddressSorted`; `zks doctor` shows the
  effective mode/split and keeps an interim hard-cap WARN. Proof bytes
  byte-identical to same-binary in-memory and pre-slice commit 8d9ccae: CT
  `T=262,144` 467,670 B sha256 `0e70358d…fe9985`; batch `T=1,048,576` 569,414 B
  sha256 `6dab3860…f38ea`; `zks run` verify OK. New gate
  `compiler/tools/f48e3-paging-gate.mjs` → **F48E3 PAGING PASS** (CT @256/448/
  512 MiB peak RSS 1244.5/1439.2/1497.4 MiB, wall 31.25/29.38/30.65 s; batch
  @256/448/512 MiB 2204.1/2392.1/2456.8 MiB, 69.92/72.85/68.80 s; CT @128 MiB
  AddressSorted 1258.9 MiB, 32.99 s; in-memory 1424.0 MiB/21.40 s and
  2047.8 MiB/56.85 s). Residuals above `ram`: CT pinned ~985–993 MiB, CT
  address-sorted ~1,131–1,135 MiB, batch ~1,914–1,948 MiB (batch paging peak is
  slightly above in-memory 2047.8 MiB because it overlaps the legacy F-48 mmap
  spill; to be reduced in F-48e.4/.5). Gate allowances = measured residual +
  64 MiB (CT pinned 1,056 MiB, CT sorted 1,195 MiB, batch 2,012 MiB) plus
  previous-RSS + 128 MiB regression guard; A/B switch is test-feature-only
  (`test-policy-switch` + `ZKS_PAGED_TEST_DISABLE`, compiled out of default
  release); `plan()` cache is single-active (A<24 does not poison A>=24; switching
  A evicts/drops the old plan and its BlockStore cache — F-48e.4 review); first-call-wins
  `configure_prover` documented. `paged::checked` panic-to-structured-error
  refactor recorded as F-48e.4/.5 residual. No hard total RSS cap claimed
  before F-48e.5.

### F-48e.4 — migrate remaining large tables; retire mmap spill — **DONE 2026-12-30 (closed with F-48e.6)**
- Migrate execution trace, component witness `w`, `g` commit, Shout plan
  columns, PCS open tables (P-11 per-table classification; trace 64 B/cycle,
  press). Share one bounded store across phases (do not stack separate caches);
  phase-aware budget; free/drop after phase.
- **Partial progress (2026-12-25, stage 1):** one shared `BlockStore`/cache in
  `PagingPlan.store` across twist, AddressSorted `m0_list` (separate
  `m0-sorted` store removed) and Shout; 31 Shout ROM columns (496 MiB at
  `rom_a=20`, constant across T) written as `PagedShoutTable` columns and
  streamed through the new `ShoutTable` trait in `shout_prove::phi_table`
  (dense slice path unchanged for A<24 / test-disable); sparse `m0` witness
  builder used for Pinned too (removes 128 MiB dense clone); post-Shout
  telemetry emitted (`tables_created=34` pinned / `35` sorted).
  Measured proof-identical same-binary CT/batch (`0e70358d…` CT 467,670 B /
  `6dab3860…` batch 569,414 B, verify OK): CT peak RSS @256/448/512 MiB
  861–866 / 1055–1056 / 1119–1126 MiB (was 1244–1245 / 1439–1441 / 1497–1499),
  sorted @128 MiB 876–883 (was 1259–1262); batch
  2195–2210 / 2362–2402 / 2452–2465 MiB (was 2204–2204 / 2375–2392 / 2426–2457;
  Shout phase heap peak 1456→960 MiB, overall peak still PCS open). Gate
  tightened: CT pinned allowance 674 MiB, sorted 812 MiB, batch 2,014 MiB
  (~64 MiB over measured residual) + prior-RSS 128 MiB guard + shared-store
  post-Shout tables (`tables_created=34`/`35`) / read-thrash checks.
  **Stage-1 review fix:** `PagedShoutTable` owns `Vec<PagedTable<K>>` (no
  `Box::leak`); `zks-paged` adds `BlockStore::drop_table`/`active_tables` and
  `PagedTable::release`/`Drop` (close file, invalidate/free cache slots, reuse
  tids); twist releases at end of its function, sorted `m0_list` at RAM-twist
  end (`build_sorted_m0` returns an owned table), Shout columns at
  `drop(plan)`; tests `f48e4_repeated_paged_builds_release_tables_and_fds`
  (3 in-process rounds, active tables + `/proc/self/fd` backing fds return to
  baseline) and `drop_table_releases_file_cache_and_reuses_tid`;
  `twist_cache_bytes`/`m0_cache_bytes` clarified as virtual telemetry
  partitions of the one shared `cache_streams` cache in note/docs/doctor.
  **Follow-up:** `PagedTable::release` now clones store+tid, drops once and
  `mem::forget(self)` (prevents a second `drop_table` disturbing a table that
  reused the tid; deterministic regression test with a test-only gap hook);
  pinned/sorted `m0` fills iterate the sparse map over a zero-initialized
  buffer/table instead of 2^A BTreeMap lookups (CT proof hash `0e70358d…`
  unchanged at 256 MiB pinned and 128 MiB sorted).
  **PCS paging slice (2026-12-26):** `zks-pcs` has a non-default `paged`
  feature (optional `zks-paged` dep, enabled only by `zks-prover`;
  `zks-verifier`/wasm build graph unchanged, `verifier.wasm` sha256
  `3e1f19c3…` unchanged). `zks-paged` adds a **replaceable** shared store
  (`register_shared_store` replaces and returns the previous store;
  `shared_store` clones it; `clear_shared_store` removes it) and `PagingPlan`
  publishes its one shared `BlockStore` there, replacing any earlier plan's
  store so PCS and all phases never split across two caches; the old return
  is handled explicitly and dropped. The `plan()` cache holds a single active
  `Arc<PagingPlan>`: switching A evicts/drops the previous plan and its
  `BlockStore` cache, so only the active plan's store/cache is live;
  `f48e3_plan_cache_is_single_active_and_not_poisoned_by_small_a` proves
  A1→A2 uses the new store for PCS (`shared_store` config matches A2), drops
  old A1 (`Weak` upgrade fails), and rebuilds correct A1 params on return.
  **Concurrency model:** `prove_execution` resolves `paging =
  paged::plan(derived.ram_a)` once and holds the `Arc` for the proof; the same
  plan/store is threaded explicitly into `make_m0_storage`,
  `twist_prove_with_plan` / `twist_prove_m0_with_plan`, `build_shout_plan` /
  `log_stats`, and `BitPCS::commit_packed_with_store` (open uses the store in
  `BitStatePacked::Paged`). No proof phase calls `paged::plan()` again or
  reads `zks_paged::shared_store()`; the legacy global/wrapper remains for
  tests/compat only. Another thread switching A may evict the cache slot and
  replace the legacy global, but an in-flight proof's `Arc` keeps its own
  plan/store alive and all tables stay in that store. Tests:
  `zks-pcs/tests/paged.rs` explicit store while legacy global is B (B
  `tables_created` unchanged), new `zks-pcs/tests/paged_concurrent.rs`
  two-thread explicit-store proofs with a third global store untouched, and
  `f48e4_inflight_plan_store_survives_other_a_eviction` (in-flight A=24 Arc
  usable/accounted while A=25 evicts cache/global, dropped afterwards).
  When a store is registered (A>=24
  paging active), `BitPCS::commit_packed` pages the level-0
  `pack_packed`, `eq_table`, coset NTT encode, leaf hashes and every Merkle
  layer as `PagedTable`s (`PagedTree`/`PagedLevel0`); `BitPCS::open_packed`
  streams paged ring-switch `p`/`a` tables + sumcheck binds, level-0
  `f`/`b` sumcheck/folds/`columns_consuming`, and releases all tables via
  `Drop`. Levels >= 1 stay dense (small); with no shared store (A<24,
  test-disable, verifier build) the dense path is unchanged. New
  `zks-pcs/tests/paged.rs` compares paged root/ring-switch/Ligerito proofs
  byte-for-byte against the dense path for multi-level and `r_hi>=14` cases,
  asserts `active_tables()==0`, and registers store A then replaces it with
  store B proving PCS uses B (A untouched), releases all tables, and
  `clear_shared_store` removes the static handle before scratch cleanup; the
  separate-process `tests/paged_dense_fallback.rs` runs with `paged` enabled
  and NO shared store, asserting dense fallback bytes and verify. Paged I/O
  failures remain a documented fatal out-of-model host error (`ok()` panic in
  `zks-pcs/src/paged.rs`; see p11 note "Paged I/O failure policy"), not a
  guest status. `tests/ligerito.rs` is feature-compatible. `[zks-paged]`
  telemetry adds `active_tables`. `pack_packed` reuses one paged `f` table
  refilled per coset in commit/`columns_consuming`.
  Proof hashes byte-identical: CT `0e70358d…fe9985` (467,670 B), batch
  `6dab3860…38ea` (569,414 B). Updated `f48e3-paging-gate.mjs` PASS:
  CT @256/448/512 MiB peak RSS **673.8/839.4/910.2 MiB** (residual
  417.8/391.4/398.2), sorted @128 MiB **668.9 MiB** (residual 540.9);
  batch @256/448/512 MiB **1270.4/1377.4/1443.1 MiB** (residual
  1014.4/929.4/931.1); walls 36.7/34.5/33.8/36.7 s and 103.0/86.0/83.3 s;
  all proofs byte-identical to same-binary in-memory and `zks run` verify OK.
  **Gate vs cap:** `f48e3-paging-gate.mjs` PASS is a **regression gate only**;
  it is NOT the F-48e hard-cap acceptance. The hard-cap target is **not met**
  — at `ram=512 MiB` batch still peaks at **1,443 MiB (931 MiB residual)** and
  CT at ~910 MiB (398 MiB residual), far above a small documented allowance.
  Single-`f`-table reuse re-gate drift: CT walls 39.60/37.13/33.75/37.79 s,
  batch 102.17/86.01/85.20 s (vs 36.69/34.49/33.84/36.68 s and
  103.01/86.04/83.34 s; within ~±3 s host variance, no material regression),
  latest batch @512 MiB 1,419.8 MiB peak / 907.8 MiB residual (same
  not-a-cap conclusion). **Still open:** witness `w`/spartan, remaining dense
  twist temporaries + component witnesses, compact `Derived`/ROM, retire
  `MAP_SHARED` spill in hostmem, admission/doctor new model, final hard-cap
  gate. F-48e remains OPEN (.5).
- **Streaming `g` into the shared store — DONE 2026-12-26 (F-48e.4 memory
  item; not a hard-cap claim).**
  `prove.rs` no longer allocates the flat `PackedBits` `g` (256 MiB at batch) or
  per-segment temporary bit tables. New `engine/crates/zks-prover/src/gbits.rs`
  streams every committed layout segment from its compact source into a
  `PagedTable<u64>` in the proof's own `PagingPlan.store` in ascending
  layout-offset order through a 128-bit carry buffer (`Writer`), explicitly
  zero-filling gaps/padding; segment content/order/offsets are identical to
  `build G` + `place_in_g_packed` (direct CPU/SIMD from `w`, `twist/reg/*`
  ra0/ra1/wa/inc, `twist/ram/*` ra0/inc, `shout/bytecode/ra/*`). A small
  `zks_sumcheck::BitSource` trait (prover-feature-gated, off in verifier)
  abstracts dense `PackedBits` vs `PagedBits` and is implemented by
  `gbits::PagedBits`. All `g` consumers stream bounded chunks: PCS commit
  (`BitPCS::commit_packed_source_with_store`, feeding the packed table once and
  reusing it per coset in PCS paged commit), PCS open/ring-switch
  (`partial_evals_source` + `open_packed_source`, store carried by
  `BitStatePacked::Paged`), Mosaic (`batch_prove_packed_source`, bounded
  `region_sums_source`/`bind_bits_source`), and transparent/layout reads.
  Dense fallback (A<24 / no plan / test-disable) is unchanged and byte-for-byte
  identical. `gbits.rs` has a carry/gap/reader unit test.
  **Remaining materialization:** the compact source witnesses (`w`, `reg_wit`,
  `ram_wit`, `sh_comps`, `sh_wit`, `st_wit`) are still retained because later
  phases consume them (Spartan uses `w`; Twist uses reg/ram witnesses; Shout
  uses `sh_comps`); the flat `g` and all packed per-segment temp tables are
  gone. Moving those compact witnesses to paged/recomputed sources remains the
  next F-48e.4 slice, as do twist temporaries, `Derived`/ROM and retiring
  `MAP_SHARED`.
  Gate (`f48e3-paging-gate.mjs`) PASS, proof hashes byte-identical CT
  `0e70358d…fe9985` (467,670 B) / batch `6dab3860…38ea` (569,414 B), full
  `zks run` verify OK; peak RSS before → after: CT @256/448/512
  672.2/841.9/908.4 → **623.0/794.0/861.3 MiB**, sorted @128 668.4 → **604.1
  MiB**, batch @256/448/512 1270.5/1379.5/1419.8 → **1017.6/1118.3/1171.8
  MiB** (≈-48–64 MiB CT, ≈-248–261 MiB batch); walls 37.1/33.8/35.0/36.7 s
  CT and 99.2/83.4/85.4 s batch (no regression). Hard-cap target still NOT met
  (batch @512 MiB peak 1,171.8 MiB / residual 659.8 MiB); F-48e stays OPEN.
- **Streamed CPU witness `w` (2026-12-26):** removed the dense `Vec<PackedBits>`
  `w` (~530 MiB at batch) on the A>=24 paged path. New prover-only
  `zks_prover::witness_rows` provides `WitnessRows` (dense + paged impls),
  `PagedWitnessRows::build` (bounded ~1 MiB row chunks from `trace` into one
  `PagedTable<u64>` `w-bits` in the proof's own `PagingPlan.store`, using
  appended `zks_circuit::circuit::witness_packed_row_words` at EOF so shared
  line numbers stay intact), `gbits::build_paged_g` direct-segment streaming,
  and `PagedWitnessRow: BitRow` handles with a per-thread bounded `ROW_WORDS`
  buffer so `spartan::prove` consumes paged rows with **zero verifier-shared
  crate edits**. `w-bits` is dropped immediately after Spartan; dense fallback
  (A<24 / no plan / test-disable) is byte-for-byte unchanged. New equivalence
  test `paged_w_matches_dense_bit_for_bit_and_spartan_proof_bytes` checks all
  row words/bits, `BitRow::packed_words`/`for_each_one`, and Spartan proof
  equality; `store.active_tables()==0` after release. Gate
  `f48e3-paging-gate.mjs` PASS with tightened allowances: CT @256/448/512
  **568.7/742.6/804.1 MiB** (was 623.0/794.0/861.3), sorted @128 **545.6**
  (was 604.1), batch @256/448/512 **763.7/877.4/933.3 MiB** (was
  1,017.6/1,118.3/1,171.8); walls 56.31/53.16/52.73/52.98 s CT and
  172.68/162.81/161.18 s batch (~1.5–1.7×, paged row reads; permitted by the
  contract). Residuals above `ram`: CT ~292–313 MiB, sorted ~418 MiB, batch
  ~421–508 MiB; scratch telemetry (batch @512 MiB): `tables_created=28` at RAM
  twist → `59` after Shout (31 Shout columns), `active_tables=26 → 23`,
  `bytes_read=5.34 → 6.22 GB`, `bytes_written=2.12 → 2.51 GB`, `w-bits` logical
  **256 MiB batch / 64 MiB CT** (raw pre-paging dense `w` was ~530 MiB; released
  before twist). Proof hashes unchanged (`0e70358d…fe9985`
  CT 467,670 B; `6dab3860…38ea` batch 569,414 B), `zks run` verify OK, vector
  102/102, V-05 11/11, `verifier.wasm` `3e1f19c3…` deterministic rebuild
  unchanged. **Hard cap still NOT claimed; F-48e OPEN.** Next slice: compact
  reg/ram/Shout witnesses, Derived/ROM, twist/mosaic temporaries, then retire
  `MAP_SHARED` spill and close admission/doctor in F-48e.5.
  **Follow-up (2026-12-26, `7b0370b` + review-fix):** added a per-thread
  last-row cache in `PagedWitnessRow` (`ROW_CACHE`, keyed by a monotonic
  process-wide `AtomicU64` `table_id` assigned in `PagedWitnessRows::build`
  plus row id/`wpr`/length — **not** `Arc` pointer, avoiding ABA stale hits
  when a dropped table's address is reused by a later proof on the same
  thread). `ZKS_W_ROW_STATS=1` is a **diagnostic-only** print gated behind the
  non-default `test-policy-switch` feature (compiled out of default release
  builds; not a release optimization switch). Renamed `BusyGuard` to
  `ReentryGuard` with honest scope: debug-only guard against (a) nested
  `packed_words`/`for_each_one` inside a `for_each_one` callback while its
  slice is live and (b) cache-miss load re-entrancy. It does **not** catch two
  direct overlapping `packed_words()` calls (`let a = ...; let b = ...;`) —
  the guard drops on return, so holding two slices or re-calling before
  consuming/copying is an **unchecked caller invariant and UB** (explicit
  warning comment added at the two-slice pattern; no test asserts an
  impossible panic). Tests:
  `last_row_cache_avoids_repeated_paged_loads`,
  `reentry_guard_panics_on_for_each_one_nested_packed_words` (only the
  `for_each_one` re-entrancy case), and
  `row_cache_table_id_prevents_stale_hits_after_drop` (4-round drop/rebuild of
  same-shape tables with different trace data on one thread: words/bits match
  new dense trace, `bit()` checked before `packed_words`, first
  `packed_words` is a cache miss via `element_reads` delta = `wpr`, and two
  separate handle sets sharing one `PagedWitnessRows` still hit cache). Also
  bulk `load_rows_words` ~1 MiB slabs for `gbits::append_direct_segment` (one
  `load_range` per chunk instead of per row). Spartan hot loops already hoist
  `packed_words()` once per row, so no verifier-shared line edits. Gate PASS:
  CT 561.4/735.0/800.2 MiB, sorted 539.2 MiB, batch 765.4/867.3/943.4 MiB.
  **Cache hit rate and wall honesty:** last-row cache hit rate is only **4%**
  (`hits=16384, misses=393217` on batch @512). `7b0370b` **does NOT recover**
  the `9cb7621` wall regression — walls remain **~55 s CT / 161-170 s batch**
  vs **~35 s CT / ~85 s batch** pre-w (batch @256: 169.64 s vs 99.21 s pre-w).
  Cache/slab are small local wins only. The real wall fix is **P-13 / F-58**
  (chunk/fuse Spartan passes so `w` slabs are scanned once per fused pass
  instead of ~24 times); not started in this review-fix commit. Also fixed a
  CI flake in compiler's `parse_str` (pid+`SystemTime` temp-name collision
  under parallel tests; `2747cb8`, CI all green including rust/Lint).
- **Derived/ROM sharing — DONE 2026-12-26 (F-48e.4 slice 1; not a cap claim).**
  `zks-isa` gains a prover-only `RomRows` alias (`prover` feature enabled by
  `zks-prover`): `Arc<Vec<Row>>` in prover builds, original `Vec<Row>` in the
  verifier build. `Program.rom` and `Derived.rom` now share one ROM allocation
  instead of `Derived::new` cloning `program.rom` (`38.3 MiB` batch /
  `31.1 MiB` CT saved); `rom_fields` stays owned so verifier-shared
  `ShoutPlan::new`/`common.rs` are untouched, and all existing prover callsites
  keep using `derived.rom` via `Arc` deref. The verifier wasm build compiles the
  original `Vec` path (same-line cfg in `bytecode.rs`/`keygen.rs`; `verifier.wasm`
  `3e1f19c3…` deterministic rebuild unchanged). A first attempt that also
  skipped `rom_fields` broke the host verifier when Cargo unified the prover
  feature into `zks-verifier` (`common.rs` read an empty rom); fixed by the
  `Arc` sharing above (no `common.rs` change). Proof hashes unchanged on clean
  single runs (`--ram 512m --scratch 2g`): CT `0e70358d…fe9985` 467,670 B,
  batch `6dab3860…38ea` 569,414 B; RSS CT **800.2 (gate) → 764.2 MiB** single
  run (`-36 MiB`, expected `-31`), batch **943.4 (gate) → 903.3 MiB** single
  run (`-40 MiB`, expected `-38`); walls CT 44.82 s / batch 126.17 s (single
  runs). Tests: `cargo test -p zks-prover --lib` (13), `zks-protocol`,
  `compiler` `zkvm-backend --test boundary` (4), `cargo check -p zks-verifier`,
  `verifier.wasm` `3e1f19c3…`. Full `f48e3-paging-gate.mjs` re-run deferred
  while P-13 holds the box; no hard-cap claim. **Still open:** `rom_fields`
  lazy/paged storage, compact reg/ram/Shout witnesses, twist/mosaic temporaries,
  legacy `MAP_SHARED` spill, F-48e.5 admission/doctor.
- **Slice-3a active-cell WriteLog CSR + early view/log drop — DONE 2026-12-27.**
  `WriteLog` now indexes CSR offsets by active-cell ordinal (compact `T`-sized
  arrays instead of dense `2^a` `off/len` arrays; ram twist `a=24` ~128 MiB
  dense arrays removed) with compact `SortedEval` key/value vectors instead of
  `HashMap`; paged address-round path drops bound `RwView`/`WriteLog` before
  per-round tables. Active-indexed CSR test added; dense fallback unchanged.
  Single runs `--ram 512m --scratch 2g`: CT proof `0e70358d…fe9985` (467,670 B),
  RSS 763.1 MiB, wall 45.47 s; batch proof `6dab3860…38ea` (569,414 B), RSS
  897.2 MiB, wall 129.71 s. Overall peak is still shout (CT) / register twist
  (batch), so slice-3a primarily lowers the ram-twist phase peak; full gate
  deferred. F-48e OPEN.
- **Slice-3b `shout_prove_paged_with` — DONE 2026-12-27 (commit `e29fcb1`).**
  Prover-only `zks_memcheck::shout::shout_prove_paged_with` stores the `2^a`
  `ra`/`phi` sum-check tables (two per claim group; dense `Vec<Vec<K>>` at
  `rom_a=20` caused the ~193 MiB CT / ~196 MiB batch Shout phase heap peak) as
  `PagedTable<K>`s in the proof's own `PagingPlan.store` (same shared cache,
  no global store), folds via `fold_in_place_with`, and drops all tables before
  `virt_prove`/`onehot_prove`. `prove.rs` uses it only when the explicit
  paging plan is active; dense fallback (`A<24`/no plan/test-disable) is
  unchanged. New test
  `paged_shout_matches_dense_proof_and_claims_byte_for_byte` asserts proof and
  claims equality plus `active_tables()==0` after return, covering the shape
  matrix `(a=8,d=2,n=4,2 groups incl. partial cols)`,
  `(a=12,d=4,n=8,1 group)` under a 2-block 4096-byte CLOCK cache (asserts real
  evictions/reloads mid-fold), and `(a=10,d=2,n=8,3 groups)`. `cargo test
  -p zks-memcheck --features prover` passes. No verifier-shared edits
  (`shout.rs` additions appended at EOF under `cfg(feature = "prover")`;
  `verifier.wasm` `3e1f19c3…` unchanged). Heavy phase-timing/gate measurement
  deferred to a quiet box window; F-48e stays OPEN.
- **Slice-3c register-twist T-linear temporaries — DONE 2026-12-27 (branch
  `f48e-slice-3c` → `0322262`, off `origin/develop 9653b7a`/`1916173`;
  review follow-up `work/f48e.4-3c-fix`).** Prover-only `zks-memcheck`
  (`twist_prover.rs`, `paged.rs`): added `PagedWriteLog`
  (`grp: PagedTable<u32>`, `v_avg`/`v_after: PagedTable<K>` in the proof's own
  `PagingPlan.store`), `stream_cycle0` + `stream_cycle0_bind` (no `aval0`
  48 MiB / `inc_val` 16 MiB materialisation at batch T=2^20, np=3),
  `bind_csr` + `rw_bind_in_place` (reuses `eq`/`inc`/`aval` buffers), and
  `rw_sumcheck_cycle_rounds_paged` entered at the *start* of
  `rw_sumcheck_sparse` (so the dense `WriteLog` cycle temporaries are never
  built and transcript state matches dense exactly). Logical bytes avoided at
  batch: `aval0` 48 MiB, `inc_val` 16 MiB; paged tables `v_avg` 16 MiB,
  `v_after` 16 MiB, `grp` 4 MiB (plus 4 MiB transient `grp_scratch`
  binary-search buffer). `PagedWriteLog` tables live in the store across the
  address rounds (for A == plan.A, `hist`/`vtab` init consumes `active` /
  `v_group_active` and drops the log before the address-round loop; for
  A < plan.A the dense address rounds consume it) and are released when the
  twist function returns — NOT before the address rounds. `LogGroups` lets
  `paged::rw_sumcheck_address_rounds` consume either dense `WriteLog` or
  `PagedWriteLog`; dense no-plan fallback (`ZKS_PAGED_TEST_DISABLE=1`) is
  unchanged. New `paged_cycle_rounds_tests` asserts full twist proof+claims
  byte equality, cycle-round and write-log bind equality, paged-`m0` path,
  `store.active_tables()==0` and tagged backing fd count `== 0`.
  Review follow-up (`work/f48e.4-3c-fix`) fixed three findings:
  (1) scope — at `0322262` the entry filter `p.partition.a == a` excluded
  register twist (REG_A=6, plan A=24); entry is now `paging.is_some()` (same
  A>=24/test-disable rule as `paged::plan`), with paged address rounds only
  when `plan.partition.a == a` and dense address rounds after paged cycle
  rounds for A=6; new `register_twist_with_a24_plan_uses_paged_cycle_rounds_dense_address_rounds`
  asserts `tables_created` delta == 3 (`tw-grp`/`tw-v-avg`/`tw-v-after`, no
  `hist`/`vtab`) and proof+claims byte equality;
  (2) memory — removed the 2^A-sized dense `addr_to_ai` Vec (up to 64 MiB at
  A=24); `PagedWriteLog::active_index` binary-searches the sorted `active`
  keys instead;
  (3) docs — corrected the table-lifetime comment and phase attribution
  below. **Phase attribution correction:** `ZKS_TRACE` labels a phase by the
  `mark` name emitted at its *end*, so `register twist` covers REG_A=6 while
  `ram twist` covers A=24. At `0322262` the paged cycle path did NOT apply to
  register twist, so the drop of the `register twist` phase heap peak
  (CT 712.0 → 511.7 MiB, batch 950.1 → 753.0 MiB) cannot be attributed to
  slice-3c; it came from intervening host/config changes. Measured
  `ZKS_TRACE=1` phase heap peaks at `--ram 512m --scratch 2g` (separate rows,
  same host, single runs; `0322262` vs `work/f48e.4-3c-fix`):

  | Case | Phase | `0322262` (before fix) | `3c-fix` (a=6 paged + no `addr_to_ai`) | Delta |
  | --- | --- | --- | --- | --- |
  | CT (T=262,144) | `register twist` (REG_A=6) | 511.7 MiB | 494.3 MiB | −17.4 MiB |
  | CT | `ram twist` (A=24) | 540.9 MiB | 501.7 MiB | −39.2 MiB |
  | CT | overall RSS / wall | 624.9 MiB / 52.53 s | 628.2 MiB / 46.55 s | +3.3 MiB / −5.98 s |
  | batch (T=2^20) | `register twist` (REG_A=6) | 753.0 MiB | 682.1 MiB | −70.9 MiB |
  | batch | `ram twist` (A=24) | 713.4 MiB | 713.4 MiB | 0.0 MiB |
  | batch | overall RSS / wall | 829.9 MiB / 152.45 s | 793.1 MiB / 136.27 s | −36.8 MiB / −16.18 s |

  Proof hashes unchanged throughout: CT `0e70358d…fe9985` (467,670 B),
  batch `6dab3860…38ea` (569,414 B); `verifier.wasm`
  `3e1f19c39e9ac46a062717cf55c58edb242bca53670e86077a32f18b0ebb54a3`
  unchanged. VPS verify green: `cargo test -p zks-memcheck --features prover`
  (lib 12, integration 9+10+22+8), `-p zks-prover --lib` (16),
  `-p zks-pcs --features paged`, `-p zks-paged`, `cargo check -p zks-verifier`.
  No hard cap claim; F-48e stays OPEN.
- **Slice-3d Spartan transient accumulators — DONE 2026-12-27 (branch
  `work/f48e.4-3d`, off `origin/develop fd763b3`; partial scope, named
  residual).** Step 0 baseline (`ZKS_TRACE=1`, `--ram 512m --scratch 2g`):
  CT overall RSS 638.9 MiB / `spartan` heap phase peak 562.0 MiB, batch
  799.2 MiB / `spartan` 643.2 MiB (both single runs). Temporary guarded
  per-step instrumentation (removed before commit) split the spartan phase:
  `derived+ex` live 138.1 MiB (CT); `paged::plan` + `PagedWitnessRows::build`
  adds ~320 MiB **retained** (eager `BlockStore::new` cache slots, part of the
  budgeted `cache_streams` bound, not a Spartan temporary); `row_handles`
  adds only +0.2 MiB (CT) / +0.7 MiB (batch); `orels` +24.7/+25.1 MiB;
  `gf2_caches` +1.0 MiB; `round0-compiled` +19.5/+19.4 MiB; the two transient
  peaks are `round0-pair-sums` (565.8 CT / 643.2 batch, ~+58/+63 MiB over
  live) and `fold_witness` / `wfold` (560.5 CT, ~+98 MiB over live). Thus
  bypassing paged-w rows does NOT shrink the spartan peak; the live set is
  dominated by the eager bounded paged cache, while the *peak* is transient
  per-round accumulators. Step 1 cut the transient accumulators in
  `zks-spartan/src/spartan.rs`: `fold_witness` and row-round `pair_sums` now
  use `rayon::fold` (reuse a bounded number of accumulators per fold
  split/task instead of allocating one per chunk × 4×threads), and the
  GF2-cache init / `pair_sums` / `fold_witness` chunks use
  `chunk = len.div_ceil(num_threads)` (GF2-cache init stays `map`+`reduce`);
  7 insertions / 7 deletions, line count preserved above `verify`
  (`verifier.wasm` `3e1f19c3…` unchanged).
  New `paged_w_spartan_fold_and_pair_sums_match_dense_with_paged_tables_released`
  in `zks-prover/src/witness_rows.rs` asserts dense/paged Spartan proof+claims
  byte equality over 32 instances with non-empty sparse matrices and
  `active_tables()==0`. Before/after `ZKS_TRACE` phase heap peaks (single
  runs, `--ram 512m --scratch 2g`):

  | Case | Phase | `fd763b3` before | `work/f48e.4-3d` after | Delta |
  | --- | --- | --- | --- | --- |
  | CT (T=262,144) | `spartan` | 562.0 MiB | 531.9 MiB | −30.1 MiB |
  | CT | `register twist` (REG_A=6) | 494.3 MiB | 494.3 MiB | 0.0 MiB |
  | CT | `ram twist` (A=24) | 501.7 MiB | 501.7 MiB | 0.0 MiB |
  | CT | overall RSS / wall | 638.9 MiB / 53.62 s | 586.2 MiB / 60.09 s | −52.7 MiB / +6.47 s |
  | batch (T=2^20) | `spartan` | 643.2 MiB | 609.3 MiB | −33.9 MiB |
  | batch | `register twist` (REG_A=6) | 682.1 MiB | 682.1 MiB | 0.0 MiB |
  | batch | `ram twist` (A=24) | 713.4 MiB | 713.4 MiB | 0.0 MiB |
  | batch | overall RSS / wall | 799.2 MiB / 154.20 s | 787.3 MiB / 181.78 s | −11.9 MiB / +27.58 s |

  **Residual / honest limits:** the remaining spartan peak is driven by
  retained `orels`/`compiled` (~45 MiB) plus the entry live floor (~456 MiB
  CT / ~533 MiB batch), which includes the ~320 MiB eagerly allocated bounded
  `BlockStore` cache (`cache_streams`) and ~138 MiB `Derived`+`Execution`;
  `vk.code`/`rom_fields`/`rels` are small and `Derived` is owned by the SDK,
  so cutting that floor further requires changing keygen/derivation or the
  paged cache policy (out of scope here). Chunk-factor follow-up (PR review):
  tried `chunk = len.div_ceil(2 * num_threads)` and `4 * num_threads` for
  `fold_witness`, `pair_sums` and the GF2-cache init (fold reuse kept) to see
  whether wider chunking recovers the wall. Measured single runs
  (`ZKS_TRACE=1`, `--ram 512m --scratch 2g`; the 1× row was re-measured in the
  same session because host load drifted: the untouched `witness` phase took
  17.5 s in the original quiet window vs 20.6–22.0 s during the follow-up):

  | Case | Chunk factor (fold) | `spartan` phase heap peak | overall RSS peak | wall |
  | --- | --- | --- | --- | --- |
  | CT | `fd763b3` baseline (`map`, 4×) | 562.0 MiB | 638.9 MiB | 53.62 s |
  | CT | 1× (`c68ea7e` kept) | 531.9 MiB | 586.2 MiB | 60.09 s |
  | CT | 1× re-measured | 531.9 MiB | 578.7 MiB | 69.38 s |
  | CT | 2× | 545.7 MiB | 601.6 MiB | 71.67 s |
  | CT | 4× | 565.8 MiB | 612.9 MiB | 71.36 s |
  | batch | `fd763b3` baseline (`map`, 4×) | 643.2 MiB | 799.2 MiB | 154.20 s |
  | batch | 1× (`c68ea7e` kept) | 609.3 MiB | 787.3 MiB | 181.78 s |
  | batch | 1× re-measured | 609.3 MiB | 792.5 MiB | 203.25 s |
  | batch | 2× | 623.1 MiB | 792.7 MiB | 199.25 s |
  | batch | 4× | 639.4 MiB | 789.2 MiB | 200.43 s |

  **Chunk-factor decision / honest trade:** 2× and 4× did **not** recover the
  wall (same-session CT 71.4–71.7 s vs 69.4 s at 1×; batch 199–200 s vs
  203 s at 1×, all within host noise) and raised the `spartan` peak
  (+13.8/+33.9 MiB CT and +13.8/+30.1 MiB batch vs 1×) because more chunks
  create more per-split/task accumulators. Kept **1×** (lowest spartan peak
  and lowest CT wall; the 1×–4× wall differences are well below the observed
  host drift between windows, so the original +6.5/+27.6 s delta over
  `fd763b3` cannot be attributed to chunk size from these single runs).
  Follow-up: P-13/F-58 remains the speed lever; a controlled box measurement
  (multiple repeats, quiet host) should re-establish the true wall delta of
  the bounded-accumulator fold. Proof hashes unchanged:
  CT `0e70358d…fe9985` (467,670 B), batch `6dab3860…38ea` (569,414 B).
  VPS verify green: `cargo test -p zks-memcheck --features prover` (lib 12,
  integration 9+10+22+8), `-p zks-prover --lib` (17), `-p zks-spartan`,
  `-p zks-pcs --features paged`, `-p zks-paged`,
  `cargo check -p zks-verifier`; `./verifier/check-deterministic.sh` PASS.
  No hard cap claim; F-48e stays OPEN.
- **Slice-3e entry live floor (branch `work/f48e.4-3e`, off `origin/develop
  b21b851`; F-48e stays OPEN, no hard-cap claim).** Step 0 (`--ram 512m
  --scratch 2g`, temporary `ZKS_FLOOR_TRACE=1` + `ZKS_TRACE=1` owner probe at
  spartan entry, removed before commit; diagnostic build only):
  CT live 456.3 MiB = `BlockStore` eager cache capacity 320.0 MiB
  (cached 230.5 MiB / 922 blocks) + `Derived` 101.9 MiB (`vk.code` 18.0,
  `program.upc_of_pc` 18.0, `rom` Arc 31.1, `rom_fields` 21.8, `rels` 12.5,
  `vk.m0_program` 0.1, maps/segments 0.3) + `Execution+di` 11.3 MiB
  (`ex.m0` 9.9, `instance` 1.4, trace already 0) + compact witnesses 17.2 MiB
  (`reg_wit` 5.0, `ram_wit` 4.0, `sh_wit` 2.5, `st_wit` 4.5, `sh_comps` 1.0,
  `w_rows` 0.2) + other 6.0 MiB. Batch live 532.9 MiB = cache 320.0 MiB
  (cached 320.0 MiB / 1280 blocks) + `Derived` 123.1 MiB (`vk.code` 22.6,
  `upc_of_pc` 22.6, `rom` 38.3, `rom_fields` 26.8, `rels` 12.5, other 0.3)
  + `Execution+di` 14.1 MiB (`ex.m0` 12.4, `instance` 1.8) + compact witnesses
  68.6 MiB (`reg_wit` 20.0, `ram_wit` 16.0, `st_wit` 18.0, `sh_wit` 10.0,
  `sh_comps` 4.0, `w_rows` 0.6) + other 7.0 MiB. Top reducible owners were
  the eagerly materialized 320 MiB bounded cache (slots allocated up front,
  retained in the free list after table drops) and droppable `Derived`/
  `Execution` fields; `Derived` itself is owned by the SDK so no keygen/struct
  change was needed.
  Step 1 implemented (a)+(b), no paging of compact witnesses needed:
  - `zks-paged`: `Slot.buf` is now `Option<AlignedBuf>`, allocated on first
    block load (`load_block`) and freed on `drop_table`; capacity
    (`capacity_blocks`/`cache_bytes`) and CLOCK/prefetch/index/stats order
    unchanged, so proof bytes and cache telemetry remain identical.
  - `zks-prover`: added `prove_execution_owned(mut Derived, Execution, hook)`
    (SDK path) sharing `prove_execution_impl(&mut Derived, ...)` with the
    backward-compatible borrowed `prove_execution` (field-wise `clone_derived`
    helper since `Derived` has no `Clone`); destructure `Execution` and drop
    `program.upc_of_pc` at entry, `ex.m0` after `make_m0_storage`,
    `vk.code`/`vk.m0_program` after `absorb_statement`'s `vk.digest()`,
    `rels`/`spartan_segments` after Spartan, and `rom`/`program.rom`/
    `rom_fields` after `build_shout_plan`; dense `Derived::new` path unchanged.
  - `zks-memcheck` test isolation: serialized the paged-table tests under
    `PAGED_TEST_LOCK` (lazy buffers made them fast enough to race the
    `/proc/self/fd` assertion).
  New tests: `zks-paged::lazy_cache_buffers_allocate_on_demand_and_release_with_table`
  (0 buffers at construction, on-demand count, release on `drop_table`,
  capacity preserved) and `zks-prover/tests/owned_drop_floor.rs` (echo A=24
  VK/instance: owned drop path proof bytes == dense `prove_instance`,
  `active_tables()==0`, `/proc/self/fd` count unchanged).
  Same-session interleaved A/B (parent `b21b851` vs branch release binaries,
  2 rounds parent/branch and branch/parent, `--ram 512m --scratch 2g`):

  | Case | Round | Parent peak RSS / wall | Branch peak RSS / wall | Delta RSS |
  | --- | --- | --- | --- | --- |
  | CT (T=262,144) | 1 | 533.8 MiB / 56.24 s | 478.5 MiB / 56.23 s | -55.3 MiB |
  | CT | 2 | 537.5 MiB / 55.65 s | 479.7 MiB / 49.42 s | -57.8 MiB |
  | batch (T=2^20) | 1 | 807.8 MiB / 168.23 s | 788.1 MiB / 145.27 s | -19.7 MiB |
  | batch | 2 | 810.0 MiB / 162.76 s | 787.1 MiB / 146.72 s | -22.9 MiB |
  | CT | 3 (final binary) | 538.2 MiB / 55.89 s | 473.5 MiB / 48.72 s | -64.7 MiB |
  | batch | 3 (final binary) | 810.2 MiB / 164.05 s | 781.9 MiB / 157.16 s | -28.3 MiB |

  `ZKS_TRACE` clean phase heap peaks (parent -> branch, MiB): CT commit
  379.9->354.2, spartan 442.4->416.6, register twist 349.8->375.6 (+25.8),
  ram twist 462.9->424.7, shout 456.7->418.5, pcs open 320.1->228.9;
  batch component witnesses 541.5->520.8, commit 545.7->525.0,
  spartan 609.3->577.1, ram twist 557.5->573.1 (+15.6), shout 485.2->440.5,
  mosaic batch 467.1->357.3, pcs open 502.1->392.3. Wall deltas are not
  attributed causally to this slice (host drift; see 3d chunk-factor note).
  Proof hashes byte-identical: CT `0e70358d...fe9985` (467,670 B), batch
  `6dab3860...38ea` (569,414 B). VPS verify green: `zks-memcheck --features
  prover` (12 lib + 9+10+22+8 integration), `zks-prover --lib` (17),
  `zks-prover --test owned_drop_floor` (1), `zks-spartan`,
  `zks-pcs --features paged`, `zks-paged` (5 lib + 12 integration),
  `cargo check -p zks-verifier`; `verifier.wasm` `3e1f19c3...` unchanged.
  Residual: CT ~473.5 MiB / batch ~781.9 MiB at ram=512 MiB (final binary); compact
  witnesses (68.6 MiB batch), full cache working set and Twist cycle-round
  temporaries remain; hard cap NOT met, F-48e OPEN, F-48e.5 untouched.
- **Slice-3f compact witnesses + twist/Mosaic temp floor; legacy spill retirement
  (branch `work/f48e.4-3f`, off `origin/develop eb45e5b`; F-48e.4 and F-48e
  stay OPEN, no hard-cap claim).** Step 0 (`--ram 512m --scratch 2g`, temporary
  `ZKS_FLOOR_TRACE` + `ZKS_TRACE` + `/proc/self/smaps` probes removed before
  commit): CT spartan-entry owner probe showed `BlockStore` bounded cache
  320.0 MiB (166.5 MiB cached), `Derived` ROM 31.1 + `rom_fields` 21.8 +
  `rels` 9.4 + `vk.code` 0.3 MiB, `Execution`+`m0_list` 128 MiB, compact
  witnesses 17.2 MiB (`reg_wit` 5.0, `ram_wit` 4.0, `sh_wit` 2.5, `st_wit` 4.5,
  `sh_comps` 1.0) and other ~6 MiB. Batch spartan-entry probe showed cache
  320.0 MiB (64.0 MiB cached), `Derived` ROM 38.3 + `rom_fields` 26.8 +
  `rels` 9.4 + `vk.code` 0.4 MiB, `m0_list` 128 MiB, compact witnesses 68.6 MiB
  (`reg_wit` 20.0, `ram_wit` 16.0, `st_wit` 18.0, `sh_wit` 10.0, `sh_comps` 4.0).
  Batch peak RSS 784.4 MiB occurred at ram twist; smaps attributed ~341 MiB to
  glibc `[heap]` high-water retained from 256 KiB `AlignedBuf` cache-buffer
  churn and compact-witness construction, plus ~65 MiB `Derived` ROM/rom_fields,
  ~68.6 MiB compact witnesses and twist/Mosaic temporaries (phase heap peaks:
  witness 457.8, component witnesses 520.8, spartan 577.1, ram twist 512.8,
  shout 440.5, mosaic batch 357.3, pcs open 392.3 MiB). Top reducible owners:
  glibc arena retention from cache buffers, dense compact witnesses, and
  phase-boundary heap high-water.
  Step 1 implemented:
  - `zks-paged`: Linux `AlignedBuf` uses a direct anonymous `mmap`/`munmap` per
    block (page-aligned 256 KiB, zeroed by kernel), replacing `<1 MiB` glibc
    `alloc_zeroed` that pinned freed buffers in the main arena across phases;
    lazy on-demand allocation and `capacity_blocks()`/`cache_bytes` unchanged;
    added `allocated_buffers()` diagnostic and extended the lazy-buffer test.
  - `zks-prover::compact_pages`: `PagedCompact::stream_from_trace` streams all
    five compact witnesses straight from `trace` into the proof's single shared
    `BlockStore` in 16,384-cycle chunks (register/rAM `Inc` replay matches
    `tw::build_witness_lean` / `build_witness_lean_paged`), so no dense O(T)
    compact witness vector is retained. `CompactWitness` materializes only the
    phase-needed structures (G inputs, register Twist, RAM Twist, routers,
    Shout) and releases them immediately; dense fallback keeps the original
    builders (moved, no clone).
  - `zks-prover::memtrace::mark`: Linux `malloc_trim(0)` phase-boundary arena
    hint returning freed small-allocation pages to the OS; pure allocator hint,
    no proof/receipt bytes change.
  - `zks-prover::hostmem`: legacy `MAP_SHARED` scratch spill was already retired
    as the default bound in `6d21d59` (anonymous `MAP_PRIVATE|MAP_ANONYMOUS`
    `mmap` default; `ZKS_HOSTMEM_LEGACY_POOL=1` opt-in/test only); added
    `legacy_shared_spill_is_opt_in_only_not_a_default_bound` regression test.
  New tests: `compact_pages::tests::streamed_compact_witnesses_match_dense_builders`
  (echo trace > `STREAM_CHUNK`, all five compact witnesses equal to dense
  builders, `active_tables()==0`, `/proc/self/fd` unchanged), lazy-buffer
  `allocated_buffers()` + `mapped` assertion, hostmem legacy-opt-in test;
  `owned_drop_floor` proof equality + `active_tables()==0` + fd check passes.
  Same-session interleaved A/B (parent `eb45e5b` vs branch release binaries,
  parent/branch/branch/parent order per ram, `--scratch 2g`):

  | Case | ram | Parent RSS / wall | Branch RSS / wall | Delta RSS | Branch residual over ram |
  | --- | ---: | --- | --- | ---: | ---: |
  | CT (T=262,144) | 256 MiB | 322.3 MiB / 62.39 s | 266.5 MiB / 58.64 s | -55.8 MiB | +10.5 MiB |
  | CT | 448 MiB | 460.3 MiB / 56.04 s | 452.1 MiB / 55.34 s | -8.2 MiB | +4.1 MiB |
  | CT | 512 MiB | 477.2 MiB / 61.56 s | 454.6 MiB / 56.21 s | -22.6 MiB | -57.4 MiB |
  | batch (T=2^20) | 256 MiB | 514.0 MiB / 194.50 s | 341.0 MiB / 183.29 s | -173.0 MiB | +85.0 MiB |
  | batch | 448 MiB | 761.5 MiB / 186.15 s | 515.7 MiB / 163.16 s | -245.8 MiB | +67.7 MiB |
  | batch | 512 MiB | 792.8 MiB / 180.44 s | 551.0 MiB / 160.38 s | -241.8 MiB | +39.0 MiB |

  Clean `ZKS_TRACE` phase heap peaks at ram=512 (parent -> branch, MiB):
  CT witness 194.1->173.3, commit 354.2->114.6, spartan 416.6->169.1,
  register twist 311.6->124.1, ram twist 424.7->135.5, shout 418.5->107.3,
  pcs open 228.9->77.6; batch witness 457.8->247.4, component witnesses
  520.8->200.8, build G 513.0->165.0, commit 525.0->137.0, spartan
  577.1->189.1, register twist 417.4->269.4, ram twist 512.8->316.7,
  routers 143.5->126.8, shout 440.5->195.4, mosaic batch 357.3->101.3,
  pcs open 392.3->118.0. Wall deltas are not attributed causally to this slice
  (host drift; see 3d chunk-factor note).
  Proof hashes byte-identical: CT `0e70358d…fe9985` (467,670 B), batch
  `6dab3860…38ea` (569,414 B); `zks run` full verify OK. VPS verify green:
  `zks-memcheck --features prover` (12+9+10+22+8), `zks-prover` (19 lib +
  1 `owned_drop_floor` + 18 + 1), `zks-paged` (5+12), `zks-pcs --features
  paged`, `zks-spartan`, `cargo check -p zks-verifier`,
  `./verifier/check-deterministic.sh` PASS; `verifier.wasm` `3e1f19c3…`
  unchanged. Residual: batch still +85.0/+67.7/+39.0 MiB over ram at
  256/448/512; CT +10.5/+4.1/-57.4 MiB. Remaining mass: 320 MiB bounded
  cache working set (64/240/304 MiB at 256/448/512), Twist cycle-round
  temporaries (`crosses`, `eq`/`inc_v`/`aval`), non-paged `Derived`/ROM and
  glibc arena fragments. An experimental chunked `PagedWriteLog::bind` broke
  the rw claim (`g(0)+g(1) != claim`) and was reverted; Twist temporary paging
  is left for a follow-up slice. Hard cap NOT met, F-48e.4 and F-48e OPEN,
  F-48e.5 untouched, no box work.
- **Slice-3g bounded Twist bind + staged Derived ROM/rels (branch
  `work/f48e.4-3g`, off `origin/develop 93aa80e`; F-48e.4 and F-48e stay
  OPEN, no hard-cap claim).** Step 0 (`--ram 512m/256m --scratch 2g`, temporary
  owner/heap/smaps/Twist probes removed before commit): at 512/256 MiB parent
  CT peak RSS 456.3/274.2 MiB (`+18.2 MiB` at 256), batch 551.9/346.3 MiB
  (`+39.9/+90.3 MiB` over ram). Batch-512 owner breakdown: shared store
  `cache_bytes=320 MiB` (`store_cached=320` at component witnesses/build G,
  235 at commit, 64 at spartan, 84/139 at reg/RAM twist, 28 at routers, 256
  at mosaic batch, 64 at pcs open); non-paged `Derived.rom` Arc 38.3 MiB,
  `rom_fields` 26.8 MiB, `rels` 9.4 MiB, `vk.code` 0.4 MiB resident through
  the peak phases. Twist `cycle0-bind` spikes (VmRSS, parent): batch-512
  register twist 285.3 -> 381.7 MiB (`+96.4`), RAM twist 301.0 -> 366.0
  (`+65.0`); batch-256 register 223.9 -> 319.9, RAM 228.0 -> 293.3. Smaps
  at witness: bounded cache + ~56 MiB `[heap]` + trace `Vec<TraceRecord>`
  (~84 MiB at T=2^20) and per-record `Arc<Row>` (~38 MiB) plus `Cols::new`
  transient allocations. Exact residual accounting: bounded paged cache
  working set (48/240/304/704 MiB by ram), Twist cycle-round temporaries,
  non-paged Derived ROM/rom_fields/rels, dense execution trace, and glibc
  arena fragments.

  Step 1 changes (all paged paths use the proof's single shared
  `BlockStore`/one active `PagingPlan`; dense fallback unchanged):
  - `zks-memcheck::twist_prover::PagedWriteLog::bind`: bounded `CHUNK = 1<<14`
    compaction with separate input/output buffers; chunk boundary cuts before
    an even `gl` marker so a `(gl, gr)` pair is never split, and cumulative
    output offset `w_total <= r_start` cannot overwrite unread chunk inputs.
    New test `paged_write_log_bind_chunk_boundaries_match_dense` (>2 chunks on
    one hot address, 4 successive binds, every field compared to dense
    `WriteLog::bind`, `active_tables()==0`, fd check), plus existing
    `paged_write_log_bind_matches_dense` and full paged/dense byte-for-byte
    twist proof tests validate round claims and transcript.
  - `zks-prover::prove`: drop `derived.rom_fields` at entry and recompute from
    `derived.rom` only at the bytecode Shout plan builder; release
    `rom_fields`/`rom`/`program.rom` immediately after `build_shout_plan`
    (before Shout sumcheck).
  - `zks-prover::paged_rom` (new): stage `Derived.rom` (41 `COLUMNS` values +
    `pmul8` = 42 `u64`/row) into the shared store in 4096-row chunks, release
    the dense `Arc` before witness, materialize for the Shout plan, release
    table. Roundtrip test over all row fields + `active_tables()==0` + fd.
  - `zks-prover::paged_rels` (new): stage `Derived.rels` sparse entries
    `(row, col, K)` as 4 `u64` words in 4096-entry chunks, release dense
    `Vec<R1CS>` before witness, materialize before Virtual Spartan, release
    tables. Roundtrip test + `active_tables()==0` + fd.
  - `compiler/tools/f48e3-paging-gate.mjs`: fix stale `released` table-delta
    assertion (parent `93aa80e` already released 18/19 tables between the
    RAM-twist and post-Shout telemetry lines after slice-3f's 15 compact
    witness tables; slice-3g adds 1 staged `pv-rom` table released at the
    Shout plan; `pv-rel-*` tables release at Spartan before the first line).

  Same-session interleaved A/B (parent `93aa80e` vs branch release binaries,
  `--scratch 2g`, `ZKS_TRACE=1`):

  | Case | ram | Parent RSS / wall | Branch RSS / wall | Delta RSS | Branch residual over ram |
  | --- | ---: | --- | --- | ---: | ---: |
  | CT (T=262,144) | 256 MiB | 276.6 MiB / 56.92 s | 226.5 MiB / 60.10 s | -50.1 MiB | -29.5 MiB |
  | CT | 448 MiB | 448.6 MiB / 63.29 s | 402.2 MiB / 58.62 s | -46.4 MiB | -45.8 MiB |
  | CT | 512 MiB | 457.4 MiB / 58.18 s | 466.7 MiB / 52.76 s | +9.3 MiB | -45.3 MiB |
  | batch (T=2^20) | 256 MiB | 346.4 MiB / 177.80 s | 297.0 MiB / 193.79 s | -49.4 MiB | +41.0 MiB |
  | batch | 448 MiB | 515.6 MiB / 159.63 s | 438.1 MiB / 163.96 s | -77.5 MiB | -9.9 MiB |
  | batch | 512 MiB | 546.3 MiB / 166.59 s | 501.8 MiB / 169.59 s | -44.5 MiB | -10.2 MiB |

  CT-512's +9.3 MiB is cache residency of the newly staged tables when the
  320 MiB cache has spare capacity (heap live 81.1 -> 28.2 MiB, but cached
  staged tables fill cache); it stays 45.3 MiB under ram. Batch-256 peak
  (297.0 MiB) occurs in the witness phase: 64 MiB bounded cache + ~123 MiB
  dense trace/`Arc<Row>` + glibc `[heap]`/Cols transient; Twist/ROM are no
  longer its cause. Wall deltas are not attributed causally (host drift).
  Proof hashes byte-identical: CT `0e70358d…fe9985` (467,670 B), batch
  `6dab3860…38ea` (569,414 B); echo proof equality via `owned_drop_floor`;
  `zks run verify OK`; `verifier.wasm` `3e1f19c3…` unchanged;
  `cargo check -p zks-verifier` PASS. VPS verify green: `zks-memcheck
  --features prover` (13+9+10+22+8), `zks-prover` (21 lib + 1
  `owned_drop_floor` + 18 + 1), `zks-paged` (5+12), `zks-pcs --features
  paged`, `zks-spartan`, clippy/fmt on new files clean; `f48e3-paging-gate.mjs`
  PASS (ct/batch pinned 763.9/874.4 MiB, sorted 226.9/404.7/464.6 and
  297.2/438.1/501.9 MiB, `full_verify=OK`, all `bytes_read` guard rows pass).
  **Recommendation:** do **not** open the strict F-48e.5 hard-cap gate yet —
  batch at 256 MiB still has +41.0 MiB residual, now entirely witness-phase
  dense `Vec<TraceRecord>` (~84 MiB) + per-record `Arc<Row>` (~38 MiB) +
  `Cols::new` transient and glibc `[heap]` on top of the 64 MiB bounded
  cache. Next slice should page/stream the execution trace (or replace
  per-record `Arc<Row>` with a ROM-index reference) to close the last
  witness-phase floor; only then does `VmHWM <= ram` at 256/448/512 qualify
  F-48e.5. Hard cap NOT met, F-48e.4 and F-48e OPEN, no box work.
- **Slice-3h staged execution trace + no per-record `Arc<Row>` (branch
  `work/f48e.4-3h` off `4224992`; PR against `develop`).** VPS-only.
  Step 0 on `4224992` at batch `--ram 256m --scratch 2g` (temporary smaps/owner
  probes removed before commit): overall `296.9 MiB` / `186.30 s`, peak already
  reached in the `witness` phase (`rss peak 296.9 MiB`, phase heap peak
  `247.4 MiB`, heap live `123.1 MiB`). Owner probe at `witness`:
  `trace_len=1048576 vec=64.0 MiB unique_arc_rows=59904 arc_heap~5.5 MiB
  store_cached=64.0 MiB`; smaps `VmRSS 250768 kB`, `RssAnon 246288 kB`, largest
  maps `[heap] 89.7 MiB`, anonymous `64.0 / 56.0 / 19.2 / 6.0 / 3.5 MiB`. By
  `component witnesses`, `[heap]` falls to `57.3 MiB` and by `build G` to
  `28.7 MiB`; `VmHWM=304088 kB` was already reached before post-execution dense
  trace staging, so avoiding the dense `Vec<TraceRecord>` during VM execution
  (not staging it afterwards) was the necessary cut.
  Changes: `zks-isa::VirtualMachine` gained shared `step_scalars` and prover-only
  `step_packed` (`[u64; 7]`), leaving `TraceRecord` shape and `step` unchanged;
  `zks-paged::PagedTable::store_range_direct` writes one-time staging data
  straight to the backing file without filling the bounded cache (new test);
  new `zks-prover::paged_trace` packs 7 `u64`/record (`56 B`, ~58.7 MiB logical
  at `T=2^20`) into one `pv-trace` table of the proof's shared store via
  `PagedTraceBuilder` (`STAGE_CHUNK=4096`), with a bounded `RomRowCache`
  (4096 rows) over `PagedRom` reconstructing `Arc<Row>` only in witness builders;
  `PagedRom::load_row` + `store_range_direct` for `pv-rom`/`pv-rel-*` staging;
  `PagedWitnessRows::build_from_paged` and `PagedCompact::stream_from_paged`
  consume bounded reconstructed chunks (new dense/paged equivalence test);
  `derive_and_stage_execution`, `StagedExecution`, `prove_execution_staged` route
  all four `zks-sdk` prove paths through staged execution. Dense fallback
  (`A<24`, no plan, `test-policy-switch`, trace hooks) and `prove_execution_owned`
  remain dense and unchanged in proof bytes.

  Same-session interleaved A/B (parent `4224992` vs branch release binaries,
  `--scratch 2g`, `ZKS_TRACE=1`):

  | Case | ram | Parent RSS / wall | Branch RSS / wall | Delta RSS | Branch residual over ram |
  | --- | ---: | --- | --- | ---: | ---: |
  | CT (T=262,144) | 256 MiB | 226.6 MiB / 61.02 s | 221.1 MiB / 60.51 s | -5.5 MiB | -34.9 MiB |
  | CT | 448 MiB | 401.7 MiB / 53.26 s | 414.0 MiB / 60.10 s | +12.3 MiB | -34.0 MiB |
  | CT | 512 MiB | 463.4 MiB / 56.27 s | 473.3 MiB / 54.67 s | +9.9 MiB | -38.7 MiB |
  | batch (T=2^20) | 256 MiB | 296.9 MiB / 186.30 s | 276.1 MiB / 185.71 s | -20.8 MiB | +20.1 MiB |
  | batch | 448 MiB | 437.7 MiB / 157.42 s | 414.7 MiB / 156.95 s | -23.0 MiB | -33.3 MiB |
  | batch | 512 MiB | 502.0 MiB / 163.28 s | 483.5 MiB / 157.29 s | -18.5 MiB | -28.5 MiB |

  Batch@256 phase peaks: parent `witness 296.9 MiB` (heap phase peak `247.4`,
  heap live `123.1`) -> branch `witness 190.3 MiB` (phase peak `177.9`, heap
  live `54.3`), `component witnesses 190.3`, `build G 190.3`, `commit 190.3`,
  `spartan 224.0`, `register twist 276.1`, `ram twist 276.1`, `pcs open 276.1`.
  The witness-phase dense trace/`Arc<Row>` floor is gone (-106.6 MiB witness
  RSS); the branch maximum has moved into Twist cycle rounds. CT@448/512's
  small +12.3/+9.9 MiB rise is cache/arena residency with the newly staged
  tables (both remain >34 MiB under ram); wall deltas are not attributed
  causally (host drift). Proof hashes byte-identical: CT `0e70358d…fe9985`
  (467,670 B), batch `6dab3860…38ea` (569,414 B); echo proof equal;
  `zks run verify OK`; `verifier.wasm` deterministic rebuild unchanged
  `3e1f19c3…`; `cargo check -p zks-verifier` and dep-check/bundle-scan PASS.
  VPS verify green: `zks-memcheck --features prover`, `zks-prover --lib` +
  `owned_drop_floor`, `zks-paged`, `zks-pcs --features paged`, `zks-spartan`,
  `zks-isa`; `f48e3-paging-gate.mjs` PASS (ct/batch pinned 760.9/874.2 MiB,
  sorted 225.8/408.5/471.0 and 278.6/425.9/489.4 MiB, `full_verify=OK`,
  all `bytes_read` ceilings pass).
  **Recommendation (go/no-go): NO-GO for the strict F-48e.5 hard-cap gate yet.**
  Batch@256 still peaks at `276.1 MiB (+20.1 MiB over ram)` in
  `rw_sumcheck_cycle_rounds_paged`: the 64 MiB bounded BlockStore cache
  co-resides with the first cycle-round `crosses` (`half*np*16 B`, ~48 MiB) and
  `stream_cycle0_bind`'s `RwView::Csr` `aval`/`eq`/`inc`/CSR arrays (~64 MiB
  combined). Streaming `crosses` into the proof's shared store in bounded
  chunks (as slice-3g did for `PagedWriteLog::bind`) should recover ~20-32 MiB
  and bring batch@256 at/under `ram`; that is the estimated remaining work for
  one more slice before F-48e.5 opens. Hard cap NOT met, F-48e.4 and F-48e
  remain OPEN, no box work.
- **Slice-3i streamed Twist `crosses` + bounded `RwView::Csr` + halved lazy
  sumcheck bound tables (branch `work/f48e.4-3i` off `b7bf931`; PR against
  `develop`).** VPS-only; no box work; F-48e.4/F-48e remain OPEN until F-48e.5
  closes.
  Step 0 on `b7bf931` at batch `--ram 256m --scratch 2g` (`ZKS_TRACE=1`,
  temporary owner probes removed before commit): overall `277.5 MiB` /
  `188.69 s`, `register twist` rss peak `277.5` (heap phase peak `204.2`),
  `ram twist` rss peak `277.5` (heap phase peak `251.5`). Owner split:
  first-round `crosses` REG_A=6 `24,576 KiB` / A=24 `16,384 KiB` (r=1
  `12,288` / `8,192 KiB`, halving each round); first `RwView::Csr` REG_A=6
  `eq 8192 + inc 8192 + aval 24576 + off 12288 + keys 9023 + vals 36095 KiB
  ≈ 97 MiB`, A=24 `≈ 62 MiB`.
  Changes (prover-only, dense fallback and verifier-shared surface untouched):
  `PagedWriteLog::stream_cycle0` writes r=0 crosses in bounded `CHUNK=1<<14`
  pair chunks to one `"tw-crosses"` `PagedTable<K>` in the proof's shared
  `BlockStore` (reused every round, never a full-round dense allocation);
  new `PagedCsrView` + `paged_bind_csr` replace dense cycle-round
  `eq`/`inc`/`aval`/`off`/`keys`/`vals` with paged tables in the same store,
  with bounded `OFF_CHUNK=1<<12` / `FILL_CHUNK=1<<10` CSR rebuild and
  `CHUNK=1<<12` parallel `eval_round`/`bind`; `rw_bind_in_place` removed from
  the paged path; `zks-paged::PagedTable<T>::Clone` shares the same logical
  table handle so old CSR tables stay alive across rebuild; `finalize()`
  returns a tiny dense view for the address rounds. New test
  `paged_crosses_and_csr_view_match_dense_element_for_element` checks r0
  crosses, r0 bind CSR, r=1 evals/crosses, r1 bind CSR, `v_group_active`,
  `active_tables()==0` and fd baseline.
  **Owner after crosses/CSR streaming:** register-twist heap phase peak fell
  `204.2 → 159.2 MiB` and wall improved, but overall batch@256 rose to
  `290.8 MiB`: tail probes showed VmHWM `232092 → 265944` (post-`virt_prove`)
  `→ 298728 kB` (post-`onehot_prove`) while VmRSS stayed `~94 MiB`. The
  remaining owner is `sumcheck_prove_rows` bound tables in `lazy.rs`
  (`DIRECT_ROUNDS=1` → `2^(n-1) × width × 16 B`, up to ~210 MiB for `onehot`
  width 25 at `T=2^20`). An adaptive extra direct round when those tables
  exceed `BOUND_TABLE_BUDGET = 64 MiB` halves the wide `virt`/`onehot`
  transients (same transcript, proof, claims; one extra direct row pass only
  for large widths), leaving CT at 1 direct round and closing the residual.
  Flushing shared cache buffers before the tail was tested and found
  unnecessary (`cached=0 bufs=0` at tail entry).

  Same-session interleaved A/B (parent `b7bf931` vs branch release binaries,
  `--scratch 2g`, `ZKS_TRACE=1`, `/usr/bin/time` max RSS):

  | Case | ram | Parent RSS / wall | Branch RSS / wall | Delta RSS | Branch residual over ram |
  | --- | ---: | --- | --- | ---: | ---: |
  | CT (T=262,144) | 256 MiB | 218.6 MiB / 45.87 s | 221.7 MiB / 42.64 s | +3.1 MiB | -34.3 MiB |
  | CT | 448 MiB | 416.2 MiB / 41.74 s | 414.3 MiB / 41.56 s | -1.9 MiB | -33.7 MiB |
  | CT | 512 MiB | 470.3 MiB / 42.46 s | 470.7 MiB / 42.93 s | +0.4 MiB | -41.3 MiB |
  | batch (T=2^20) | 256 MiB | 279.6 MiB / 131.93 s | 232.5 MiB / 129.66 s | -47.1 MiB | -23.5 MiB |
  | batch | 448 MiB | 419.3 MiB / 122.79 s | 415.2 MiB / 123.78 s | -4.1 MiB | -32.8 MiB |
  | batch | 512 MiB | 483.8 MiB / 119.68 s | 479.0 MiB / 122.35 s | -4.8 MiB | -33.0 MiB |

  All six branch points are under `ram` by at least `23.5 MiB` with wall
  essentially neutral; the small +3.1/+0.4 MiB CT deltas are allocator/cache
  residency. Proof hashes byte-identical: CT `0e70358d…fe9985` (467,670 B),
  batch `6dab3860…38ea` (569,414 B); `zks run` `status: OK / verify: OK` for
  both; `verifier.wasm` `3e1f19c3…` unchanged (deterministic rebuild,
  `cargo check -p zks-verifier`, dep-check and bundle-scan PASS). VPS tests
  green: `zks-memcheck --features prover`, `zks-prover --lib` +
  `--test owned_drop_floor`, `zks-paged`, `zks-pcs --features paged`,
  `zks-spartan`, `zks-isa`; `f48e3-paging-gate.mjs` PASS (8 cases, residuals
  `-248.8/-150.2/-44.3/-39.6/-36.4/-29.4/-24.3/-29.9 MiB`,
  `full_verify=OK`; earlier wall-ceiling flake at `ct-p1024` was host drift,
  parent measured `94.70 s` vs branch `82.87 s` back-to-back).
  **Recommendation (go/no-go): GO for opening F-48e.5.** The strict
  `VmHWM <= ram` hard cap holds on all six CT/batch points with ≥23.5 MiB
  margin and no fixed allowance; `F-48e.4` and `F-48e` stay OPEN until
  F-48e.5 itself closes (no box work here).
  **Pre-merge fix (PR #10 review):** `zks-paged` now tracks a per-tid handle
  refcount + monotonic generation (`TableSlot`). `PagedTable::clone` bumps
  the count (or panics on a stale handle), `drop`/`release` consume exactly
  one handle and force-release only when the last one is gone, and a stale
  generation never affects a table that reused its tid. `BlockStore::drop_table`
  remains the explicit force-release escape hatch. Four new regression tests
  cover clone survival, last-drop fd baseline, release with an outstanding
  clone, and stale-handle drop after tid reuse.
- **14:56 phase-profile snapshot (Step 0 re-rank, `ZKS_TRACE=1` on
  `origin/develop 234a491`, after 3a/3b).** `--ram 512m --scratch 0m` was
  refused by admission (CT estimated footprint 1,543,503,872 B; batch
  2,147,483,648 B > 536,870,912 B pool), so the two measured configurations
  are the gate setting (`--ram 512m --scratch 2g`) and the **spill-off**
  setting (`--ram 2g --scratch 0m`). Overall RSS is `/usr/bin/time` max RSS;
  phase numbers are `ZKS_TRACE` heap phase peaks (different accounting, so a
  phase peak can exceed overall RSS).

  | Case | Gate `512m/2g`: overall RSS / phase heap peak | Spill-off `2g/0m`: overall RSS / phase heap peak |
  | --- | --- | --- |
  | CT (T=262,144) | 677.0 MiB / `spartan` 762.3 MiB (`register twist` 712.0 MiB) | 2213.6 MiB / `spartan` 2304.9 MiB (`register twist` 2248.3 MiB) |
  | batch (T=2^20) | 899.0 MiB / `register twist` 950.1 MiB | 2440.4 MiB / `register twist` 2486.4 MiB |

  Ranking held for batch (`register twist`); CT peak had moved to `spartan`,
  so 3c targeted batch register-twist temporaries and 3d opens CT Spartan.
  Proof hashes pinned throughout: CT `0e70358d…fe9985`,
  batch `6dab3860…38ea`.
- **Slice-4 `hostmem` anonymous-mmap default — DONE 2026-12-27:** >=1 MiB global allocations use direct `MAP_PRIVATE|MAP_ANONYMOUS` mmap/mremap/munmap; `MAP_SHARED` spill only via explicit `ZKS_HOSTMEM_LEGACY_POOL=1` opt-in; `<1 MiB` accounted under fixed floor; `anon_*` stats appended. Hashes unchanged, fast battery green, local RSS CT @256/512 507.3/766.6 -> 424.3/689.5 MiB and batch 721.2/895.8 -> 645.2/893.1 MiB. Hard cap still NOT met.
- **Lean keygen/execution — DONE 2026-12-27 (`zks_prover::lean`):** exact ROM/`upc_of_pc` built once via public APIs, no `VMResult.ram` clone, `zks-sdk` routed through `derived_and_execute_lean`; hashes unchanged, @256 MiB RSS CT 424.3→417.5 / batch 645.2→636.1 MiB.
- **Budget model + AddressSorted default at 256/448/512 — DONE 2026-12-27:** 192 MiB floor + 64 MiB streams + `PINNED_MODE_MIN_RAM_BYTES = 1 GiB` + shared `effective_random_access_mode` across admission/plan/doctor; `logical_paged_scratch_bytes` multi-stream checklist; `hard resident cap: WARN` retained. Local no-cgroup RSS @256/448/512 CT 373.2/568.4/619.2 MiB, batch 574.5/771.3/834.6 MiB, hashes unchanged. Gate allowances tightened to residual+32 MiB.
- Replace/retire F-48 `MAP_SHARED` scratch spill in `hostmem.rs` (or leave as
  opt-in legacy only if needed for non-paged small allocs — must not be the
  bound); all large prover data under explicit paging; ensure <1 MiB allocations
  are accounted/under budget via smaps/watch or documented allowance.
- Achieve real `VmHWM/peak RSS <= ram + small fixed allowance` on
  `ram=256/448/512 MiB` for A=24 CT & batch, **without cgroup**; proof bytes
  identical; remove cgroup from requirements (keep optional).
- Update `prover_budget` admission to the new model; update `doctor` to state
  hard resident cap; update spec §1.2/§9.3 + docs/cli + f48/p11 notes.

### F-48e.5 — 8 GB-box A/B validation + release gate + close — **DONE 2026-12-30 (closed with F-48e.6)**
- Same-box A/B on the 8 GB box: in-memory reference (`ZKS_PAGED_TEST_DISABLE=1`)
  vs Option C at 256/448/512 MiB for credit-transfer T=262,144 and batch
  T=2^20, plus the gc pressure case and an explicit **default gc-script
  decision point** (T=8,388,608, ~7.78 GB): attempt it under the hard cap; if
  it cannot complete, record the measured outcome and take an owner ruling to
  lighten the default script or close with pressure-image evidence as
  sufficient: peak RSS/VmHWM, IO, proof sha256 identical, `zks verify OK`;
  wall time is recorded for information only; no cgroup needed for Option C.
- **Acceptance (owner ruling 2026-12-30, final):** **memory cap + proof
  identity are the only acceptance targets** — Option C peak RSS ≤ `ram` +
  documented fixed allowance, no OOM, proofs byte-identical across arms with
  pinned hashes unchanged, `zks verify OK`, scratch empty. **There is no
  wall-time acceptance limit:** if Option C runs and finishes with the memory
  cap and byte-identical proofs, it passes. Wall time and wall ratios are
  recorded for information only; optimization is deferred to F-56/F-57.
- **Owner ruling (2026-12-29):** the new project does not maintain legacy
  code. The F-40 mmap+cgroup reference (`ZKS_HOSTMEM_LEGACY_POOL=1`,
  `MAP_SHARED` scratch spill) is retired; its historical numbers stay in
  notes only. See the measured 8 GB box results table below.
- **Paged logical-scratch accounting checklist (from 17a7ace/9edae47 review):**
  count all three logical paged streams in the same store — streamed CPU
  witness `w` (`w-bits`, ~530 MiB at batch), streamed witness `g` (`g-bits`,
  256 MiB at batch) and PCS level-0 packed/`f` table (256 MiB at batch) — plus
  PCS Merkle layers/other tables. The bounded cache residency is
  shared, but admission/doctor's logical scratch footprint model must not count
  only one stream; add the calculation/test when updating `prover_budget`
  admission/doctor (current coarse footprint model does not model per-table
  paged scratch; documented in p11 note "F-48e.5 scratch/logical-footprint
  checklist"). Also document the verifier-wasm line-metadata rule for shared
  crates (p11 note; top-of-file comments).
- Final docs/spec/changelog/doctor/README; mark F-48e DONE only here. Report
  honest residuals (OS page cache still used by pread/pwrite for file pages, but
  process RSS bounded; small allocations; Windows file-ext path left to F-42).

#### Slice 1 — VPS preparation (logical scratch accounting + same-box A/B harness), 2026-12-29 — **VPS prep DONE; box A/B pending Arche**
Base `origin/develop 2ece8b9` (PR #10, CI run `52433431329` green), branch
`work/f48e.5-accounting`, worktree `~/zksandbox-f48e-5a`. F-48e and F-48e.4
remain **OPEN**; no box work, no hard-cap claim, no README/docs final wording
change, no proof/receipt/wire/image change.

- **Measured logical backing telemetry (`active_logical_bytes`):** added to
  `zks-paged::Stats` (sum of live tables' `file_bytes`; decremented on
  `force_release`), plus regression test
  `active_logical_bytes_tracks_live_tables_and_release`. On real proofs at
  `--ram 256m --scratch 2g`, peak telemetry line CT `1265369088` B →
  `170917888` B after release, batch `1652293632` B → `472907776` B after
  release. A temporary per-tag table dump (removed before commit) confirmed
  CT peak includes `hist0/hist1/vtab` 768 MiB, `pv-rom` 137 MiB, `m0_list`
  128 MiB, `g-bits` 64 MiB, `pcs-leaves` 48 MiB, `pcs-node` ~47 MiB and
  compact `cw-*`; second line `g-bits` + `pcs-leaves`/`pcs-node`.
- **Derived logical scratch model (`zkvm-receipt::prover_budget`):** replaced
  the old `g = T/8` (128 KiB at batch) / `pcs-f = 2^A*16` estimate with terms
  derived from real table allocations and `layout.ell = log2_t + 11`
  (`ELL_OFFSET`), `p.n = ell - 7` (`KAPPA`), `r0 = 2`, `dsz = 48` (sha384):
  `w-bits = 256*T`, `g-bits = 2^(log2_t+11)/8 = 256*T` (256 MiB at batch), `pcs-f`/`pcs-a`/`pcs-cols-f` =
  `2^(ell-7)*16`, `pcs-merkle <= 2*n_cw*48` with
  `n_cw = 2^(p.n - k0 + 2)` and `k0 = ceil((p.n-6)/ceil((p.n-6)/5))`,
  `twist = 3*2^A*16`, `sorted-m0 = 2^A*8`, `pv-rom = 501444*42*8`,
  `other = T*(56+64+16)`. Phase peaks (witness/Spartan, Twist, PCS open) are
  maxed so mutually exclusive streams are not double-counted; bounded cache
  residency (`cache_streams_bytes`) is counted once and never multiplied.
  Exact expected values in `tests/prover_budget.rs` for A=24:
  CT `T=2^18` (`ell=29`, `p.n=22`): `w=64`, `g=64`, `pcs-f=64`, `pcs-a=64`,
  `pcs-merkle=96`, `twist=768`, `m0=128`, `pv-rom=160.68`, `other=34` MiB →
  **`1311433024` B (1.22 GiB)**; batch `T=2^20` (`ell=31`, `p.n=24`):
  `w=256`, `g=256`, `pcs-f=256`, `pcs-a=256`, `pcs-merkle=192`, `twist=768`,
  `m0=128`, `pv-rom=160.68`, `other=136` MiB → **`1720377664` B (1.60 GiB)**.
  Verified `ell=29/31/34` and `p.n=22/24/27` at `T=2^18/2^20/2^23`.
- **Admission + doctor:** `check_logical_scratch_admission` is wired into
  `zks-sdk::preflight_memory_pool` after the RAM partition; over-pool
  (`ram+scratch`) returns `Out-ofModelHostFailure` with named terms and
  `"no proof and no receipt produced"`. `zks doctor` prints the exact CT and
  batch logical scratch breakdowns with pool fit (`2.25 GiB` PASS at
  `--ram 256m --scratch 2g`) and retains `hard resident cap: WARN`.
  Verifier-wasm line-metadata rule honored: `logical_paged_scratch_bytes`
  replaced by a one-line body, all helpers appended at EOF; deterministic
  `verifier/build.sh` rebuild unchanged
  `3e1f19c39e9ac46a062717cf55c58edb242bca53670e86077a32f18b0ebb54a3`.
- **Same-box A/B harness (`compiler/tools/f48e5-ab-gate.mjs`):** arms
  `inmem` (`ZKS_PAGED_TEST_DISABLE=1`, test-policy-switch build, `--ram 1g
  --scratch 2g`, same pool admission as `f48e3-paging-gate.mjs` with paging
  disabled), `mmap-cgroup` (`ZKS_HOSTMEM_LEGACY_POOL=1`, documented
  F-40 legacy manager path retained opt-in since slice-3f, `--ram 512m
  --scratch 2g` under external cgroup `MemoryMax`), and `option-c`
  (`--ram 256m|448m|512m --scratch 2g`, no cgroup). Cases: `ct` (`T=2^18`),
  `batch` (`T=2^20`), `gc-pressure` (real gc image pressure vector), and
  `gc-decision` (`images/js-v1-gc/script.js` at `T=2^23`, ~7.78 GB; records
  `proof`/`clean_refusal`/`oom`/`timeout` for owner ruling, no cap claim).
  Captures wall, `VmHWM`, cgroup peak when provided, cumulative IO bytes,
  `active_logical_bytes`, proof sha256/bytes, `zks verify` (VK extracted from
  the exact `.zks` bundle), scratch-leftover check, `image_id`, padded `T`,
  toolchain/verifier.wasm SHA; asserts cross-arm proof equality, pinned proof
  hashes, `verify=OK`, no OOM, `VmHWM <= ram + 32 MiB` (configurable), and
  Option C wall `<= 2x` reference. Emits JSON + readable summary;
  `--print-runbook` prints the exact Arche 8 GB box commands.
- **VPS smoke (one quick case, no box claims):** `--case smoke --arm option-c`,
  CT@256: `proof`, wall `91.76 s` (host contention with concurrent cargo
  tests; no wall claim), RSS `218.0 MiB`, IO `11.0 GiB`, proof
  `0e70358d…fe9985` (467,670 B), `verify=OK`, `image_id=13472f0ce0813348`,
  `scratch=0`, `checks=8 failures=0`. Earlier three-RAM smoke also passed
  (`13 checks, 0 failures`; `220.5/411.7/469.2 MiB` at `256/448/512 MiB`).
- **Tests:** compiler `cargo test --offline -p zkvm-receipt` (4 budget + 8
  receipt + 1 boundary fuzz + lib tests) PASS; engine `zks-paged` (11+12),
  `zks-memcheck --features prover` (14+9+10+22+8), `zks-prover --lib` (23),
  `zks-prover --test owned_drop_floor` (1), `zks-pcs --features paged`
  (9+7+1+1+1+8+4), `zks-spartan` (1+22+3), `zks-isa` (6+24) PASS;
  `cargo check -p zks-verifier` PASS; `verifier/build.sh` deterministic rebuild
  and `dep-check`/`bundle-scan` PASS. `f48e3-paging-gate.mjs` PASS (8 cases):
  `ct-p1024` `772.2 MiB` (`-251.8`), `batch-p1024` `868.6` (`-155.4`),
  CT sorted `222.0/411.4/470.5 MiB` (`-34.0/-36.6/-41.5`), batch sorted
  `224.5/425.4/486.5 MiB` (`-31.5/-22.6/-25.5`); pinned proof hashes,
  `full_verify=OK`.
- **Remaining for final closure:** Arche runs the 8 GB box A/B and
  `gc-decision` mode with the runbook and records results; only after box
  acceptance may `hard resident cap: WARN` / README/docs/spec/changelog
  wording be promoted and F-48e.4 / F-48e marked DONE.
- **PR #11 review fixes (2026-12-29; accounting model unchanged):**
  1. `f48e5-ab-gate.mjs` / runbook: plain and `--features test-policy-switch`
     builds now use separate `CARGO_TARGET_DIR`s (`engine/target/f48e5-plain`
     and `engine/target/f48e5-switch`); `--zks-inmem` is mandatory for the
     inmem arm (no fallback to `--zks`), and the gate fails immediately if
     `[zks-paged]` table telemetry appears on the inmem quick case
     (`ZKS_PAGED_TEST_DISABLE` not honored / wrong binary).
  2. Honest legacy reference: `mmap-cgroup` now uses the switch-enabled
     `--zks-inmem` binary with BOTH `ZKS_HOSTMEM_LEGACY_POOL=1` and
     `ZKS_PAGED_TEST_DISABLE=1` under external cgroup `MemoryMax`, requires
     `--cgroup-prefix` and `--cgroup-peak-file` (with `{case}`/`{ram}`
     placeholders), fails if cgroup peak is unavailable, and runs at the same
     `256/448/512m` points as Option C. `ZKS_HOSTMEM_LEGACY_POOL=1` alone
     only moves allocator placement and still pages, so it is not a legacy
     reference. OOM/clean refusal under the cgroup limit is recorded honestly.
  3. F-05b pinned-hash preflight: before any arm, CT/batch are proved on
     `--zks` at `--ram 256m`; `image_id`, `padded T`, expected/actual proof
     hashes and `verifier.wasm` sha256 are written to JSON, and a mismatch
     fails with `box image does not reproduce pinned CT/batch hash (F-05b)`
     plus the VPS pinned image/verifier context instead of generic per-run
     mismatches. Pinned assertions remain the acceptance target.
  4. `g-bits = 2^(log2_t+11)/8 = 256*T` (256 MiB at batch), fixing the
     `32*T` comment/task typo; numeric model and tests unchanged.
  5. Cgroup runbook consistency (runbook-only; accounting untouched): replaced
     the mismatched `systemd-run --scope` + manual-cgroup peak path with ONE
     executable manual cgroup v2 mechanism — helper script
     `compiler/tools/f48e5-cgroup-run.sh` enables `memory` in the parent
     `cgroup.subtree_control`, recreates `/sys/fs/cgroup/f48e5-{case}-{ram}`
     (rmdir + mkdir so a fresh cgroup starts `memory.peak` at 0), sets
     `memory.max = {ram} MiB`, writes its PID to `cgroup.procs`, verifies
     membership, then `exec`s `/usr/bin/time -> zks`.
     `--cgroup-prefix` calls that wrapper as root with
     `sudo --preserve-env=ZKS_PAGED_STATS,ZKS_PAGED_TEST_DISABLE,ZKS_HOSTMEM_LEGACY_POOL`
     (so sudo env_reset does not strip the legacy allocator/paging switches),
     and `--cgroup-peak-file` reads that same cgroup's `memory.peak`. Runbook
     includes the memory-controller enablement and 600 MiB enforcement check
     through the exact wrapper. Follow-up: fixed the single-slash membership
     check (`want="$REL"` for `0::/f48e5-ct-256`) and added `--preserve-env`;
     kernel 6.8 compatibility fix removed the `echo reset > memory.peak` write
     (read-only 444, EINVAL) in both wrapper and gate, replacing it with cgroup
     recreation per run. Box A/B then exposed a legacy allocator hang at 0% CPU
     in futex_wait with `ZKS_HOSTMEM_LEGACY_POOL=1`: `legacy_pool_enabled()`
     called allocating `std::env::var_os` inside `OnceLock::get_or_init` (re-entering
     itself via `CountingAlloc`), and `alloc_global` had no legacy branch while
     dealloc/realloc used the Manager. Fixed with allocation-free `libc::getenv`
     and matching `Manager::alloc` routing; regression test
     `zks-prover/tests/legacy_hostmem_pool.rs` + VPS `zks prove` smoke with the
     legacy env pass with pinned proof hashes. Box A/B must be rerun with the
     unchanged gate env logic.
  **Blocker (F-05b cross-host image/record, unresolved on VPS side):** box
  custom image `00272503…` (official `images/js-v1` manifest/ELF stale after
  the F-16 GC commits; see `spec/notes/p13-spartan-probe.md`) produces CT
  `60e56afc1bc2a494…` / batch `0cfd2a06e3ceed63…`, while the VPS pinned
  image `13472f0ce0813348` with the same `verifier.wasm 3e1f19c3…` produces
  `0e70358d…fe9985` / `6dab3860…38ea`. The gate cannot make a custom box
  image reproduce VPS-pinned hashes; the concrete VPS-side path is to copy
  VPS-built `.zks` bundles to the box and pass `--ct-bundle`/`--batch-bundle`
  (or reproduce the official image under the pinned toolchain,
  `OFFICIAL_IMAGE_BUILD=1`). Full cross-host image reproducibility remains an
  F-05b/backend toolchain issue, not caused by   F-48e.5 paging.

#### Owner ruling — legacy retirement + 8 GB box A/B results (2026-12-29)
Owner ruling: **the new project does not maintain legacy code**. The F-40
`mmap+cgroup` reference (`ZKS_HOSTMEM_LEGACY_POOL=1`, `MAP_SHARED` scratch
spill) is retired; historical mmap+cgroup numbers (P-03/F-40/P-11 and the
earlier F-48e.5 review notes above) stay in notes only. Current A/B arms are
in-memory (`ZKS_PAGED_TEST_DISABLE=1` on the `test-policy-switch` build) vs
Option C (plain build, no cgroup). Deleted in this cleanup:
`ZKS_HOSTMEM_LEGACY_POOL`/`legacy_pool_enabled()`, the `Manager` file-backed
scratch allocation path and legacy `alloc`/`dealloc`/`realloc` branches,
`tests/legacy_hostmem_pool.rs`, `f48e5-cgroup-run.sh`, the `mmap-cgroup` arm
and `--cgroup-prefix`/`--cgroup-peak-file` options, `zks-paged` global
`shared_store`/`register_shared_store`/`clear_shared_store`, `zks-pcs`
`commit_packed` compat wrapper under `feature="paged"`, `zks-memcheck`
`replace_shared_store`, and the unused borrowed `zks_prover::prove_execution`
+ `clone_derived`. Modern `anon_*` mmap allocator coverage replaced the
deleted legacy test; `ManagerStats`/`PoolInfo` fields were initially kept as
inert zeros to preserve the tested `--memory-stats` / `zks doctor` output
contract, then fully removed in the post-PR-#14 stats cleanup below.

**8 GB box A/B results already measured (Arche; Option C vs in-memory):**

| Case | T | Reference (inmem) | Option C points | Wall ratio (informational only, Option C / inmem) | Peak RSS | Proof / verify |
| --- | --- | --- | --- | --- | --- | --- |
| credit-transfer | 262,144 | `--ram 1g --scratch 2g` | `256/448/512 MiB`, `--scratch 2g` | **1.91–2.50×** (measured band; up to 2.50× at the slowest point) | under cap (`ram + 32 MiB` allowance) at all points | `0e70358d…fe9985` (467,670 B) byte-identical, `zks verify OK` |
| batch | 2^20 | `--ram 1g --scratch 2g` | `256/448/512 MiB`, `--scratch 2g` | **1.91–2.50×** (measured band; up to 2.50× at the slowest point) | under cap (`ram + 32 MiB` allowance) at all points | `6dab3860…38ea` (569,414 B) byte-identical, `zks verify OK` |

Exact per-point wall/RSS/IO values from Arche's box run live in the box JSON;
only the owner-reported ratio band and acceptance outcomes are transcribed
here (no fabricated per-point numbers). Per owner ruling 2026-12-30 the wall
ratio is informational only and not an acceptance criterion. `verifier.wasm`
`3e1f19c3…` unchanged. Harness fixes in the same cleanup: `gc-pressure`
gets its own large in-memory reference pool (`--gc-pressure-ram 5g
--gc-pressure-scratch 10g`) because the T=2^23 pressure workload clean-refuses
at 1g/2g, and `gc-decision` defaults to `--ram 512m --scratch 10g` so the
~8.8 GiB logical paged scratch at T=2^23 passes admission and actually attempts
the hard-cap run (recording `proof`/`clean_refusal`/`oom`/`timeout` as the
decision outcome for owner ruling).

#### Post-PR-#14 inert-stats removal (2026-12-29)
Removed `ManagerStats` (13 zero counters), `PoolInfo.stats`, `Manager::stats`
and `hostmem::stats`; `--memory-stats` and `zks doctor` now print only config
(`ram_bytes`, `scratch_bytes`, `scratch_dir`, `scratch_free_bytes`,
`pool_capacity_bytes`) plus live `anon_allocs`, `anon_live_bytes`,
`anon_peak_live_bytes`, `anon_failures` (`anon_stats_suffix()`). Updated CLI /
integration tests to assert anon tokens and the absence of removed tokens,
and fixed `fatal_allocation_failure` wording to cover anonymous-mmap / system
heap allocation failure. Active present-tense docs (`docs/cli.md`, `docs/overview.md`,
`README.md`, normative `spec/zksandbox.md`) updated; historical notes/changelogs
untouched. Interim `hard resident cap: WARN` kept; F-48e/F-48e.4 remain OPEN,
box A/B scripts/results untouched pending Arche's rerun.

#### Owner ruling — no wall-time acceptance limit (2026-12-30, final)
F-48e.5 has **no wall-time acceptance limit**: if Option C runs and finishes
with the memory cap (peak RSS ≤ `ram` + documented fixed allowance) and
byte-identical proofs (`zks verify OK`, pinned hashes unchanged, scratch
empty), it passes. Wall time is recorded for information only; optimization
is deferred to F-56/F-57. `compiler/tools/f48e5-ab-gate.mjs` changes:
- removed the wall-ratio pass/fail check and the `--wall-ratio` option; wall
  time and per-RAM Option C/inmem wall ratios are printed and stored in JSON
  (`wall_ratios`, `wall_time_acceptance: informational only`) for information;
- removed the fixed 900 s proof / 720 s gc-decision spawn timeouts; `run()`
  defaults to unbounded, and `--run-timeout <seconds>` is an opt-in safety cap
  (default 0 = unbounded) so a slow Option C proof finishes rather than being
  killed; the old `--gc-decision-timeout` option was removed in favor of
  `--run-timeout`;
- hard checks unchanged: Option C peak RSS ≤ `ram` + allowance, no unexpected
  outcomes for ct/batch, cross-arm proof equality, pinned hashes unchanged,
  `zks verify OK`, scratch empty, gc-pressure/gc-decision outcomes recorded
  honestly.
F-48e/F-48e.4 remain **OPEN**: Arche is running `gc-decision` and will confirm
the final box summary for the close slice; the interim `hard resident cap:
WARN` wording and README/docs/spec/changelog final wording stay pending that
close.

### F-48e.6 — runtime enforcement of `ram` (stop + explicit error) — **DONE 2026-12-30 (owner 2026-12-30)**

**Why:** the 2026-12-30 box evidence contradicts the F-48e.5 close claim.
`gc-decision` (default script, T=2^23) at `--ram 512m --scratch 10g` completed
with a verifying proof while peak RSS/VmHWM reached **965.2 MiB** (cap
544 MiB), and at `--ram 1g --scratch 10g` completed at **1252.9 MiB** (cap
1056 MiB). No stop, no warning. The custom Option C accounting therefore does
not yet cover all resident memory (or does not refuse at runtime). F-48e.5's
doctor/PASS and docs "total resident-memory cap" claims were premature; the
close PR is held and the docs remain at interim `WARN` / F-48e OPEN.

**Required:**
- Identify what resident memory in `gc-decision` escapes the `ram` accounting
  (non-paged allocations, prover temporaries, allocator caches, file-backed
  resident pages, stack, etc.) and route it through the budget or bound it.
- Enforce the cap at runtime in our own code: when the budget would be
  exceeded, abort the run with an explicit error naming `ram` and the budget,
  non-zero exit, and no proof/instance/receipt. Do not depend on cgroups or
  the OS OOM killer.
- Add a deterministic test that runs over budget and asserts: non-zero exit,
  the memory-cap error message, and no proof written.
- Re-run `gc-decision` at 512m/10g and 1g/10g on the 8 GB box and record the
  actual outcome (clean refusal with warning, or under-cap completion). The
  default gc script itself may still exceed the cap; if so, the correct
  outcome is the warning/refusal and a separate owner decision on the default
  script's RAM requirement (script optimization is deferred, not part of this
  slice).
- Only after this may `zks doctor` change `hard resident cap: WARN` to PASS
  and README/docs/spec claim `ram` as a total resident-memory cap.

**Acceptance:** over-budget run ends with explicit memory-cap error + no
proof (test + box evidence); under-budget runs still produce byte-identical
proofs (`0e70358d…fe9985` / `6dab3860…38ea`, `zks verify OK`); no wall-time
acceptance; no proof/receipt/wire/image/verifier change.

#### Implementation evidence (2026-12-30)

- **What escaped:** the old budget only governed `zks-paged` cache buffers and
  a subset of prover allocations. Dense prover temporaries allocated through
  the global allocator were untracked: mosaic `split_batch_prove_source`
  `gt`/`et` (`Vec<K>` of `1 << (ell - 10)` = 2^24 entries, ~256 MiB each at
  T=2^23), `PagedWriteLog::new` dense `sorted_eval` (key/value vectors over
  unique addresses, up to ~320 MiB) and `grp_scratch` (T*4 B = 32 MiB),
  compact-witness `ram_state` HashMap/`keys` and `sorted_unique_addresses`,
  plus transient compact-witness reloads. Allocations <1 MiB on glibc arenas,
  stack and file-backed resident pages were never checked either.
- **Enforcement (`b3e7af2`):** new `engine/crates/zks-paged/src/budget.rs`
  holds the process-wide budget `ram + 32 MiB` (`FIXED_ALLOWANCE_BYTES`),
  configured by `hostmem::init` from the resolved `[memory] ram`. `ACCOUNTED`
  accumulates from process start while inactive so frees of pre-`configure`
  startup allocations balance exactly (`configure()` does not reset it).
  `memtrace.rs` `CountingAlloc` **reserves** every `alloc`/`alloc_zeroed`
  request before calling `alloc_global` (releasing on OS refusal) and
  reserves `realloc` growth before resizing, so an over-budget request aborts
  with the memory-cap error before any oversized allocation is attempted;
  `zks-paged::AlignedBuf` charges/releases only the Linux direct-mmap path
  (non-Linux goes through the global allocator, avoiding double charge).
  Actual RSS (`/proc/self/statm`) and peak RSS (`getrusage`) are sampled at
  every `memtrace::mark` phase, at 8 MiB allocation checkpoints, and via
  `hostmem::check_resident_budget()` before a proof is returned/encoded.
  Over-budget reserves/RSS write `out-of-model host failure: [memory] ram
  memory cap exceeded ...` with raw `write` (allocation-free) naming `ram`,
  budget, accounted/requested (or resident/peak RSS) and exit 1; no
  proof/instance/receipt is written. Deterministic tests: debug-only
  `ZKS_TEST_MEMORY_CAP_BYTES` CLI test
  `f48e6_over_budget_prove_aborts_with_memory_cap_error_and_no_proof`
  (non-zero exit, memory-cap error, no proof/instance, `zks run` no receipt),
  `pre_init_free_budget` (pre-init free after `configure` without underflow),
  and `over_budget_reservation` (single 128 TiB request aborts with the
  memory-cap error before OS allocation); plus unit test
  `pre_init_allocation_freed_after_configure_does_not_underflow`.
- **gc-decision (8 GB box, Arche at `b3e7af2`, no cgroup, release binary):**
  `f48e5-ab-gate.mjs --case gc-decision --arm option-c`, gate 4/4 at both
  settings, no proof/instance, scratch empty:
  - `512m/10g`: `clean_refusal`, status 1, wall 195.52 s (informational),
    RSS 521.2 MiB, `accounted=572072675`, `budget=570425344`,
    `requested=33554432`.
  - `1g/10g`: `clean_refusal`, status 1, wall 189.65 s (informational),
    RSS 935.1 MiB, `accounted=1107299578`, `budget=1107296256`,
    `requested=262144`.
  - The default gc script still exceeds the cap at both settings; the
    warning/refusal is the accepted outcome and the script's RAM decision
    remains separate (script optimization out of scope).
- **Under-budget proofs unchanged:** `f48e5-ab-gate.mjs --case smoke` (CT) and
  `--case batch --arm option-c256` on the same release binary produce
  byte-identical proofs `0e70358d43a15e77786b6b6a8e209e89bd5de8c46c8ac616922ed134fcbe9985`
  (467,670 B) and `6dab38600420dd16766d9eb59fce3f5ccd91aacd24b81f0da3fbb998844f38ea`
  (569,414 B), `zks verify OK`, scratch empty; `zks-paged` 12/12,
  `anon_hostmem_pool` and `owned_drop_floor` pass, `cargo check -p
  zks-verifier` clean, `verifier.wasm 3e1f19c3…` unchanged.
- **Doctor/docs:** `zks doctor` prints `hard resident cap: PASS` with
  enforcement wording and `budget_bytes`/`accounted_bytes`/
  `peak_accounted_bytes`; README/overview/docs/cli/spec §1.2/§9.3/changelog
  and p11 note updated. `gc-decision` default-script RAM requirement remains a
  separate owner decision (script optimization out of scope).

## Follow-up (2026-12-30)
- **F-48e.7 (`tasks/feature/F-48e.7-tasks.md`, OPEN):** `zks run` on CT at `--ram 256m`/`512m` trips the F-48e.6 RSS check by ~0.5–1.2 MiB from in-process verifier resident pages after proving (prove stays under budget; run passes at `--ram 1g`). Decide documented `run` headroom vs charging those verifier pages at the run verify boundary, with a deterministic test; F-48e.6 prove enforcement unchanged.

## Constraints
- No proof/receipt/wire/T/image changes; all proofs byte-identical to the
  current baselines (`0e70358d…` CT, 467,670 B; `6dab3860…` batch, 569,414 B —
  measured in the F-48e.3 slice at bundle/current `compiler_image`). Older
  `9d0871ad…`/`8cc3689c…` pins predate compiler_image-changing commits (F-16d)
  and stay only in historical notes; F-48e.4/.5 must compare against the
  current hashes, not the stale ones.
- Deterministic paging/cache choices (CLOCK order, block layout) must not leak
  into proofs; only host time/RSS may vary.
- Box/8GB runs; sleep box after; avoid OOM with bounded caches.
