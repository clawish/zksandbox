# zksandbox — PLAN

Developer plan of record, moved out of `spec/`. **The contract is `spec/`**
(`spec/zksandbox.md`, `spec/language/js.md`, `spec/TERMS.md`); normative
technical detail lives there. `TASKS.md` is the ordered tickable view; briefs
live in `tasks/<type>/` and are instructions with spec references, not spec
restatements.

## Major phases

| Phase | Purpose | State |
|---|---|---|
| **Phase 0 — gates** | Prove the numeric law is practical and the vertical slice is understood | **DONE** (`P-01`, `F-VS`) |
| **Phase 1 — compiler** | Bundle → subset check → WASM → RV64I bridge → image/artifact → receipt → verifier | **DONE** (F-01…F-08; F-05a/b done) |
| **Phase 2 — runtime and module** | In-runtime JS semantics, metering, low-A image, memory-safe proving path | F-11 production A=24 image DONE (`images/js-v1/`); F-12 real runtime integration + §4.3 metering/limits DONE (`spec/notes/f12-runtime-integration.md`, real A=24 seal verified); F-19 image registry + per-run hot switch DONE (`spec/notes/f19-image-registry.md`; spec §8.1); F-14 Map/Set (`map-set`) 2.0.0 extension DONE (`spec/notes/f14-map-set.md`); F-20 refreshed production image DONE and F-22 re-proved it at T=2^21 (`spec/notes/f22-a24-reproof.md`); A=28 separated in `images/js-v1-a28/`; P-02 host-limited sweep done; F-05b gated |
| **Phase 3 — verification hardening** | End-to-end artifact pipeline and release-acceptance checks | **DONE** (V-01–V-06); gated/parked items remain |
| **Phase 4 — 0.2.x** | Host memory manager, prover tenant housekeeping, reproducible image CI, docs; parked F-06b/F-13 | **F-25, F-40, F-44, F-45, F-46, F-48, F-39 done**; F-05b closed (F-45/F-46); F-06b closed; F-14/15/17/18 done |
| **Phase 5 — 0.3.x/0.4.x roadmap** | Runtime/tooling then next language | **0.3.0 scope DONE 2026-12-24: F-16 GC (incl. F-16e single collector) + F-47 image manager; F-48e .1–.6 DONE 2026-12-30 (hard `ram` cap met for A=24 CT/batch: peak RSS/VmHWM ≤ `ram` + 32 MiB fixed allowance, no cgroup required, runtime enforcement aborts an over-budget run with the explicit memory-cap error and no proof); next: F-55 sparse Twist migration (P-12 GO), F-53 run timeout, then 0.3.0 release cut (F-54)**; **F-49d + F-49e OPEN (before F-50)**; **F-49 internal hardening DONE** (not an audit); **0.4.0: F-41 WASM image**; F-50 audit on hold; F-42/F-43/Rust/F-36 later |

**Release scope:** Phases 0–3 are the `0.1.x` release series; Phase 4 is the `0.2.x` backlog (host memory manager F-25/F-48, tenant housekeeping F-40, CI gate F-05b, docs F-39, parked F-13/F-06b); Phase 5 is the `0.3.x` backlog (F-16 guest GC, F-41 multi-language images, F-42 Windows native, F-43 GPU prover acceleration). Release/package versions follow Semantic Versioning 2.0.0 (`0.MINOR.PATCH` pre-1.0; see `spec/zksandbox.md` §8 and `docs/versioning.md`): versions are release labels, one release cut/tag per merge, not per-commit counts. Wire-format versions (`receipt.v`, `zksandbox/*/v1` labels, artifact/image versions) are separate axes and bump only on their own contract changes.

## Task references

Each row is the instruction shortcut; open the **spec** for all technical
requirements and acceptance detail. Splits/slices have a brief in `tasks/`.

### Phase 0 — gates

| ID | Instruction | Spec | State |
|---|---|---|---|
| P-01 | Probe: numeric-law feasibility — number-to-string + softfloat under RV64I; report go/no-go | `spec/language/js.md` annex A.3; `spec/zksandbox.md` §3.6; `tasks/probe/P-01-tasks.md` | DONE |
| F-VS | Hand-written micro-program → one seal produced and verified end-to-end | `spec/zksandbox.md` §3.3, §4.3; `probes/NOTES.md` | DONE |

### Phase 1 — compiler

| ID | Instruction | Spec | State |
|---|---|---|---|
| F-01 | Subset validator + static shape checker + reject vectors | `spec/language/js.md` §3; `spec/zksandbox.md` §5 stage 2 | DONE |
| F-02 | Deterministic bundle stage + pinned tool versions; two-runner CI hash check | `spec/zksandbox.md` §5 stage 1; `compiler/tool-versions.json` | DONE |
| F-03.1 | Canonical WASM encoder + validator | `spec/zksandbox.md` §5 stage 3 | DONE |
| F-03.2 | Closed MVP+memory64 lowering/interface | `spec/zksandbox.md` §5; `tasks/feature/F-03.2-split.md` | DONE |
| F-03.3 | Lowering determinism/golden tests | `spec/zksandbox.md` §4, §5 stage 3 | DONE |
| F-04.1 | `mapping.toml` i32 width law + totality checker | `spec/zksandbox.md` §5 stage 4 | DONE |
| F-04.2 | Bridge emitter + invariants | `spec/zksandbox.md` §5 stage 4; `tasks/feature/F-03.2-split.md` | DONE in-tree |
| F-04.3 | Differential vs WASM runtime | `spec/zksandbox.md` §5 stage 4 | DONE |
| F-04.4 | Startup/cycle measurement report | `spec/zksandbox.md` §4.3; `spec/notes/runtime-costs.md` | DONE |
| F-04p | `mul64`/`divrem64` precompile menu (Tier-1; Tier-2 backlog) | `spec/zksandbox.md` §3.6; `tasks/feature/F-04p-tasks.md` | DONE Tier-1 |
| F-05a | Low-A integration image + local seal/verify recipe | `spec/zksandbox.md` §3.1, §3.2, §8; `images/js-v1-a20/` | DONE |
| F-05b | CI-reproducible image build | `spec/zksandbox.md` §3.1, §3.2, §8; `spec/notes/f45-build-determinism.md`; `spec/notes/f46-official-image.md` | **DONE 2026-12-24** — covered by F-45 pinned toolchain + F-46 official-image CI build/record check; OQ 5 hardening/audit remains separate |
| F-05c | Narrow backend boundary (`keygen/execute/prove/verify`, pinned profile) | `spec/zksandbox.md` §3.1, §3.3 | DONE |
| F-06 | Receipt assembly (`zkvm-receipt`, claim tuple, status map) | `spec/zksandbox.md` §3.3–§3.5 | DONE |
| F-07 | Vector runner over all seven classes, standalone + CI | `spec/zksandbox.md` §7; `tasks/feature/F-07-tasks.md` | DONE |
| F-08 | Verifier wasm in Node + browser, no prover code | `spec/zksandbox.md` §7, §3.4; `tasks/feature/F-08-tasks.md` | DONE |

### Phase 2 — runtime and module

| ID | Instruction | Spec | State |
|---|---|---|---|
| F-RT | Runtime library: UTF-8/JSON/arrays/slots/softfloat/counters/faults | `spec/language/js.md` §2, §4, annexes B/C; `spec/zksandbox.md` §4.3; `tasks/feature/F-RT-tasks.md` | DONE |
| P-02 | Probe: prover memory budget + low-A seal test; host budget gate | `spec/zksandbox.md` §1.1, §3.3; `tasks/probe/P-02-tasks.md` | DONE host-limited (`spec/notes/p02-sweep.md`; A=16/20/24 measured, A=26 guard-aborted, A=28 unmeasurable on 12 GiB host; A=24 recommended; adequate-host A=26/28 pending) |
| F-05b | CI-reproducible runtime image build | `spec/zksandbox.md` §3.1, §3.2, §8; `tasks/feature/F-05b-tasks.md` | **DONE 2026-12-24** (covered by F-45/F-46) |
| F-11 | Production A=24 runtime image (0.1.x default) | `spec/zksandbox.md` §3.1, §3.2, §3.5, §8; `tasks/feature/F-11-tasks.md` | DONE (`spec/notes/f11-a24-image.md`; `images/js-v1/` A=24; A=28 retained `images/js-v1-a28/`) |
| F-12 | Real runtime-library image integration + §4.3 metering/limits | `spec/zksandbox.md` §3.3–§3.5, §3.8, §4.3; `tasks/feature/F-12-tasks.md` | DONE (`spec/notes/f12-runtime-integration.md`; real runtime-ABI A=24 image + proof/gates) |
| F-19 | Image registry + per-run dispatch (hot switch across images/backends) | `spec/zksandbox.md` §8.1, §8, §1.2; `tasks/feature/F-19-tasks.md` | DONE (`spec/notes/f19-image-registry.md`; immutable registry + per-run dispatch/hot switch) |

### Phase 3 — verification hardening

| ID | Instruction | Spec | State |
|---|---|---|---|
| V-01 | End-to-end artifact pipeline: script → ELF/artifact/region → real proof → canonical receipt → both verifiers | `spec/zksandbox.md` §3.2–§3.5, §7 V-01; `tasks/verify/V-01-tasks.md` | DONE (`spec/notes/v01-evidence.md`) |
| V-02 | Vector-driven conformance gate | `spec/zksandbox.md` §7 V-02; `tasks/verify/V-02-tasks.md` | DONE (`spec/notes/v02-evidence.md`) |
| V-03 | Independent runtime oracle/differential | `spec/zksandbox.md` §7 V-03; `tasks/verify/V-03-tasks.md` | DONE (`spec/notes/v03-evidence.md`) |
| V-04 | Negative/edge fuzzing | `spec/zksandbox.md` §7 V-04; `tasks/verify/V-04-tasks.md` | DONE (`spec/notes/v04-evidence.md`) |
| V-05 | Verifier/receipt layer and release acceptance | `spec/zksandbox.md` §7 V-05; `tasks/verify/V-05-tasks.md` | DONE (`spec/notes/v05-evidence.md`) |
| V-06 | Close RT-6b adapter gaps before F-07 claim | `spec/zksandbox.md` §7 | DONE |

### Active — ruled 2026-12-20

| ID | Instruction | Spec | State |
|---|---|---|---|
| P-06 | c=6 64-cycle multiply-fit probe (feasibility; report/gate) | `spec/zksandbox.md` §3.6; `spec/notes/mul64-design.md`; `tasks/probe/P-06-tasks.md` | DONE — owner ruling: c7 required; old c6 macro/precompiles retired (`spec/notes/p06-c6-mul-fit.md`) |
| P-07 | c/W layout width probe: W=2,048 vs 4,096 across c5–c7 (proof cost + wide multiply; report/gate) | `spec/zksandbox.md` §3.6, §4.3; `spec/notes/rv64im-c7.md`; `tasks/probe/P-07-tasks.md` | DONE — `WIDTH_LOSES`; no width change (`spec/notes/p07-width-layout-probe.md`) |
| P-08 | W=8,192 two-row multiply probe (c5 vs c6; interface feasibility + net cost) | `spec/zksandbox.md` §3.6, §4.3; `spec/notes/p07-width-layout-probe.md`; `tasks/probe/P-08-tasks.md` | DONE — `TWO_ROW_BLOCKED`/`CURRENT_BETTER` (`spec/notes/p08-w8192-two-row-probe.md`) |
| P-09 | Direct wide-row RV64IM M-instruction actual circuit probe (W=4096/8192; real constraints/KAT/proof) | `spec/zksandbox.md` §3.6, §4.3; `spec/notes/p07-width-layout-probe.md`; `spec/notes/p08-w8192-two-row-probe.md`; `tasks/probe/P-09-tasks.md` | DONE — `0cfe1fc`; report `spec/notes/p09-wide-row-m-circuit.md`; c5@8192 direct all-five 1 slot (6,098 pw); c6@4096 DIAG8 31/77–83; divider blocked; width loses globally |
| P-10 | W=4,096 direct 2–4-slot RV64IM multiply circuit probe (replace/compare DIAG8 compromise) | `spec/notes/p09-wide-row-m-circuit.md`; `spec/notes/p10-w4096-multislot-design.md`; `tasks/probe/P-10-tasks.md` | DONE — `958905b`; `mul`4/`mulw`1 slots (target met); high 14/17/20 MIN_ROWS_ONLY; high direct target blocked; P10 fixed gadget cost high; global width still loses |
| F-26 | RV64IM M extension via macro rows + production layout **c=6** (c7 historical) | `spec/zksandbox.md` §3.6, §3.1, §4.3; `tasks/feature/F-26-tasks.md`; `spec/notes/layout-instance-comparison.md`; `spec/notes/f26.5-glue-mul.md`; `spec/notes/f26.9-f26.10-pairs.md`; `spec/notes/rv64im-c6.md` | **DONE 2026-12-21 (F-26.7 closed)** — 2026-12-20(g) production c=6; F-26.8 c7→c6 layout migration DONE (`spec/notes/rv64im-c6.md`; 64 slots, NW131,072, used131,072, 0 spare, minT64, rho15); F-26.5 `mulpair` fused pair + peephole DONE (a7=7/8/9, 192 slots vs two-M 267/270/273); F-26.9 rename + legacy cleanup DONE; F-26.10 `divrempair` fused div/rem + peephole DONE (a7=10–13, 840 slots vs two-M 1544/1568/1548/1572; guest T1024/146,774 B vs T2048/193,702 B; `spec/notes/f26.9-f26.10-pairs.md`; fib/F08/verifier refreshed); F-26.1–3 c7 historical; F-26.4 CLOSED by owner 2026-12-21(f): ≤128 target withdrawn, c6 counts accepted (mul93/mulw29/high174–180); F-26.11 probe-code extraction DONE (`spec/notes/f26.11-probe-extraction.md`; production probe-free); F-26.6 RV64IM M softfloat/softint + new A=24/A=20 images DONE (`spec/notes/f26.6-rv64im-image.md`; real A=24 hello + heavy JS proofs, V-05b PASS); F-26.7 evidence + close DONE (`spec/notes/rv64im-c6.md` full F-26 close evidence); F-26.4 target withdrawn by owner 2026-12-21(f); c6 counts accepted; no layout/code/wire change |
### Additional active — 2026-12-20(e)

| ID | Instruction | Spec | State |
|---|---|---|---|
| F-27 | Remove guest metering; charge public padded `T` | `spec/zksandbox.md` §4.3, §1.1, §3.3–§3.5; `tasks/feature/F-27-tasks.md`; `spec/notes/t-cost-metering-removal.md` | **DONE 2026-12-20/21** — receipt v2/region/envelope/status map, `zkrt_op`/cycle/meters removed, semantic limits kept, host `(A,T)` admission/refusal + verifier `POLICY-T`, vectors 100/100, F08/V01 refreshed, before/after measurements |
| F-29 | npm packaging + first `@zksandbox` publish (F-29b verifier package later) | `tasks/feature/F-29-tasks.md`; `spec/notes/f29-npm-packages.md`; `packages/cli/` | **DONE (F-29a/c) 2026-12-22** — `@zksandbox/cli@0.1.0`/`0.1.1` published; OIDC Trusted Publishing validated; F-29b later |
| F-28 | Backend host-tool naming + RV64IM surface alignment | `README.md`; `engine/README.md`; `zks --help`; `tasks/feature/F-28-tasks.md`; `spec/notes/f28-naming-cleanup.md` | **DONE 2026-12-21** — 17 crates `om-*`→`zks-*`, binary `om`→`zks` (no alias), scripts/CI/imports/env/guest/reference/docs updated, repository metadata removed, RV64IM/c6 active README/help truth; image rebuilds byte-identical; deterministic verifier wasm refreshed (756,088 B sha256 `72ac32a9…`); protocol IDs/historical lineage preserved; release gate PASS; F-29 next |
| F-31 | Public CLI: `compile` + full-flow `run` | `spec/zksandbox.md` §4.4; `tasks/feature/F-31-tasks.md`; `spec/notes/f31-public-cli.md` | **DONE 2026-12-21** — `zks compile` deterministic `.zks` bundle (`ZKSBNDL\x01`), `zks run <bundle|script>` default prove→verify→v2 receipt, `--no-prove` local-only no receipt, input/seed/image/out options, magic/suffix validation, public proof path, raw verbs escape hatch, `docs/cli.md`/help/CI/tests; demo T8192/249198 B/receipt 499024 B; backend 68 groups/compiler 62/vectors 100/100/release gate PASS |
| F-32 | Binary magics out of `om` + residual prefix sweep | `spec/notes/f32-binary-magics.md`; spec §3.4/changelog (k) | **DONE 2026-12-21** — `ZKSV`/`ZKSI`/`ZKSP`; regenerated all keys/images/fixtures/evidence; no active om prefixes; release gate PASS |
| F-33 | Full in-proof credit-transfer demo: array JSON shapes + large-script link range | `spec/language/js.md` §2.4; `tasks/feature/F-33-tasks.md`; `spec/notes/f33-credit-transfer-demo.md` | **DONE 2026-12-21** — F-33a lowerer array-of JSON shapes + vectors (corpus 102); F-33b range-safe `js-v1` `tail` trampolines/branches + `zkrt_fault` outcome bridge, new A24 pin `4004b3f9…`, refreshed A20 V-01/V-05 evidence; F-33c full ledger credit-transfer example + input/docs; demo T262144/proof470422/receipt941472; gates PASS |
| F-35 | Rename top-level `backend/` workspace to `engine/` | `tasks/feature/F-35-tasks.md`; `spec/notes/f35-engine-rename.md` | **DONE 2026-12-21** — directory/active path/CI/verifier/compiler/image/docs sweep; verifier wasm rebuild `3e1f19c3…`; gates recorded in note |
| F-34 | `zks doctor` + `zks run` startup memory preflight | `tasks/feature/F-34-tasks.md`; `spec/notes/f34-cli-preflight.md` | **DONE 2026-12-21** — default 5 GiB required; startup available-memory preflight; doctor diagnostic; `prove` estimate gate retained; docs/spec/tests updated |
| F-37 | Split `zks prerun` from `zks run`; add `run --max-t` | `spec/zksandbox.md` §4.4; `tasks/feature/F-37-tasks.md`; `spec/notes/f37-prerun-cost-cap.md` | **DONE 2026-12-22** — F-37a `69315bb` `prerun` exact trace/`T` no proof/receipt + remove `--no-prove`; F-37b `944fb32` `run --max-t` pre-proof cost cap; F-37c help/docs/package smoke/evidence; SDK release 7/7, CLI release 4/4 + bin 2/2, package smoke PASS; no wire/receipt/image change |
| F-38 | CLI `--version` / `-V` | `spec/zksandbox.md` §4.4; `tasks/feature/F-38-tasks.md` | **DONE 2026-12-22** — `zks --version`/`-V` prints `zks 0.1.1`; no version subcommand |
| F-39 | Terminology/doc sweep: host memory manager | `spec/TERMS.md`; `spec/notes/p03-out-of-core.md` | **DONE 2026-12-23** — swept spec/docs/tasks; TERMS term added |
| F-40 | Prover tenant housekeeping (lifetimes, arena reuse, realloc churn) | `spec/notes/f40-tenant-housekeeping.md`; `tasks/feature/F-40-tasks.md` | **DONE 2026-12-23** — compact active-cell WriteLog + functional address-round sumcheck + split-eq lookups in prover-gated twist; exact-capacity Shout plan + drop after shout; A24 proofs byte-identical; credit-transfer 407 allocs / 3,988,862,752 cumulative / 1,324,816,964 peak live, 80.85 s @450 MiB (1.57× off); echo 73 / 1,426,532,836 / 1,024,700,548, 24.66 s @475 MiB; verifier wasm pinned unchanged |
| F-56 | Prover speed follow-ups (CPU parallelism, field math, phase targets) | `tasks/feature/F-56-tasks.md`; `spec/notes/prover-speed-levers-2026-12-26.md` | **OPEN backlog 2026-12-26** — after F-55/0.3.0 cut unless reprioritized; profile PCS/Shout/Spartan/witness/ram-twist remainder, rayon parallel scan, 128-bit field mul/SIMD, thread-scaling harness; proof-identical gates |
| F-57 | PCS (Ligerito) commit/open performance | `tasks/feature/F-57-tasks.md`; `spec/notes/prover-speed-levers-2026-12-26.md`; `engine/docs/spec/04-pcs.md` | **OPEN backlog 2026-12-26** — profile commit/open, remove copies/repack, parallel/batch NTT/SHA-384/Merkle, coordinate F-48e.4 streaming; proof/profile unchanged |
| F-41 | Multi-language images (roadmap) | — | 0.3.x roadmap, not scheduled |
| F-42 | Windows native (roadmap): `zks.exe`, per-platform npm packaging, compile path | — | 0.3.x roadmap, not scheduled |
| F-43 | GPU prover acceleration (roadmap): optional GPU backend for heavy prover phases | — | 0.3.x roadmap, not scheduled |

### Phase 4 — 0.2.x backlog (parked)

| ID | Instruction | Spec | State |
|---|---|---|---|
| F-06b | Chained receipts / recursive backend | `spec/zksandbox.md` §3.3, §8 | **CLOSED 2026-12-24** — superseded by host memory manager; not planned | `spec/zksandbox.md` §3.3, §8; `tasks/feature/F-06b-tasks.md` | 0.2.x, not scheduled |
| F-13 | Tier-2 precompiles (`sha256_compress`, `sha256_extend`, `keccak_permute` on demand) | `spec/zksandbox.md` §3.6, §9.1; `tasks/feature/F-13-tasks.md` | 0.2.x, parked |
| F-14 | `Map`/`Set` language extension (0.2.x `map-set`) | `spec/language/js.md` §11.0–§11.1; `spec/zksandbox.md` §9.2.1; `tasks/feature/F-14-tasks.md` | DONE (`spec/notes/f14-map-set.md`; 2.0.0 image + vectors/oracle + registry dispatch) |
| F-15 | `BigInt` language extension | `spec/language/js.md` §2.1/§3; `spec/zksandbox.md` §9.1; `tasks/feature/F-15-tasks.md` | DONE (`spec/notes/f15-bigint.md`; 2.0.0 image + oracle vectors + registry dispatch) |
| P-11 | Explicit bounded paging/cache probe (Option C for host memory) | `tasks/probe/P-11-tasks.md`; `spec/notes/p11-explicit-paging.md`; `probes/p11-explicit-paging/` | **DONE 2026-12-24 — `GO_WITH_CONDITIONS` for F-48e** — `p06-blockstore` + feature-gated `p06-paging` (off by default); byte-identical proofs (`9d0871ad…`, `8cc3689c…`) + `zks verify OK`; CT 1.02–1.09× local / 0.84–0.90× cgroup, batch paired A/B 1.005–1.008× local / 0.85× cgroup; 256 MiB baseline cache, 256 KiB blocks, CLOCK+prefetch 2; pin/chunk `m0_list` random window |
| P-12 | Sparse address-round Twist sumcheck probe | `tasks/probe/P-12-tasks.md`; `spec/notes/p12-sparse-twist.md` | **DONE 2026-12-26 — GO** (`ff44121`) — feature-gated `p12-sparse-twist` (`ZKS_P12_SPARSE=1`), default prover unchanged; byte-identical proofs (CT `0e70358d…fe9985`, batch `6dab3860…38ea`, `zks run/verify` OK); `ram twist` 15.85→0.53 s echo paged, 18.00→3.22 s CT paged, 24.71→10.02 s batch paged; round-0 active pairs 65/424/722 of 2^23; 768 MiB tables never created; migration ~1.5–2.5 eng-days |
| F-48e | Hard `[memory] ram` cap via explicit managed paging (Option C) | `tasks/feature/F-48e-tasks.md`; `spec/notes/p11-explicit-paging.md` | **DONE 2026-12-30** — .1/.1b/.2/.3/.4/.5/.6 complete: explicit paging over one bounded `zks-paged` cache, direct anonymous mmap for ≥1 MiB, legacy F-40 mmap+cgroup pool retired; `[memory] ram` is the total process resident-memory cap for A=24 CT/batch (peak RSS/VmHWM ≤ `ram` + 32 MiB documented fixed allowance, no OOM; OS page cache outside `ram`; `scratch` is disk capacity; no cgroup required); F-48e.6 runtime enforcement (`zks-paged::budget`): every tracked allocation is reserved against `ram + 32 MiB` before allocating (`ACCOUNTED` accumulates from process start so pre-init frees balance exactly; paged cache buffers are charged; non-Linux avoids double charge), actual RSS/peak RSS is sampled at phase marks and 8 MiB checkpoints, and an over-budget run aborts with `out-of-model host failure: [memory] ram memory cap exceeded ...` naming `ram` and the budget, exits non-zero, and writes no proof/instance/receipt; deterministic tests `f48e6_over_budget_prove_aborts_with_memory_cap_error_and_no_proof`, `pre_init_free_budget`, and `over_budget_reservation`; `zks doctor` prints `hard resident cap: PASS`; 8 GB box A/B (develop `de3dcce` binaries): CT T=2^18 in-memory 16.20 s/1015.3 MiB, Option C 256/448/512 MiB 32.28/31.27/30.93 s at 178.0/374.2/434.1 MiB; batch T=2^20 in-memory 37.54 s/1558.6 MiB, Option C 94.36/85.15/88.54 s at 241.3/433.8/494.8 MiB; all proofs byte-identical (`0e70358d…fe9985` / `6dab3860…38ea`), `zks verify OK`; wall ratios informational only (CT 1.91–1.99×, batch 2.27–2.51×; no wall-time acceptance limit, optimization deferred to F-56/F-57); gc-pressure T=2^23: in-memory 5g/10g OOM after 64.22 s at 7159 MiB RSS, Option C clean_refusal at 2g scratch (~2.5–2.7 s); gc-decision default gc script T=2^23 under F-48e.6 (8 GB box at `b3e7af2`): `clean_refusal`, status 1, gate 4/4 at 512m/10g (195.52 s, RSS 521.2 MiB, `accounted=572072675`, `budget=570425344`, `requested=33554432`) and 1g/10g (189.65 s, RSS 935.1 MiB, `accounted=1107299578`, `budget=1107296256`, `requested=262144`), explicit memory-cap error, no proof/instance, scratch empty; dense prover temporaries exceed the cap, warning/refusal accepted, separate owner decision on default-script RAM); honest residuals (OS page cache, untracked resident pages bounded by RSS sampling, informational performance overhead, Windows file-ext F-42); pinned hashes and `verifier.wasm 3e1f19c3…` unchanged |
| F-55 | Sparse Twist address-round production migration | `tasks/feature/F-55-tasks.md`; `spec/notes/p12-sparse-twist.md` | **OPEN 2026-12-26 (P-12 GO)** — after F-48e.6/F-48e DONE 2026-12-30, before F-53/F-54 cut; `a>=24` sparse policy + density guard/fallback, sparse `m0` seeding, test-only A/B switch; proof-identical gates |
| F-53 | Optional wall-clock timeout for host run/prove | `tasks/feature/F-53-tasks.md` | **OPEN 2026-12-25 (owner suggestion)** — host guard config/flag; out-of-model failure with no proof; default 300s (0 off) |
| F-54 | 0.3.0 release cut | `tasks/feature/F-54-tasks.md` | **OPEN 2026-12-25** — pre-flight gates (V-05 11/11), version bump 0.2.1→0.3.0, npm publish, merge main, tag/release, docs; after F-55 and F-53 (F-48e DONE 2026-12-30); before F-49d/F-49e |
| F-52 | Real-image closure invocation returns 0 | `tasks/feature/F-52-tasks.md`; `spec/notes/f52-closure-call.md` | **DONE 2026-12-25** — `zkvm-bridge` runtime-ABI call emission clobbered `a0..a7` across `zkrt_enter_call`/`zkrt_leave_call`; fixed arg-load/result-store ordering; restored `gc-records-closures` `add(5)` (`15|HELLO|hi|abab` on real v1+gc), real v1 `control-closures-loop` gate check; pinned v1/gc ELF/vk/image_id unchanged; bridge 25/25, gc gate PASS, vectors 102/102; F-52-review follow-up refreshed stale F-16d lowering golden case 1 (`226ec9a9…`) and added mandatory V-02b lowering suite (34/34) → V-05 11/11 |
| F-16f | Delete JS GC host mirror; gate uses real `RawGc` | `tasks/feature/F-16f-tasks.md` | **DONE 2026-12-24** — `makeJsGc` deleted; gate builds real gc/v1 ELFs and runs `zks run --elf` for all gc vectors, with real collection evidence; no production change |
| F-51 | `zks doctor` minimum host-pool warning | `tasks/feature/F-51-tasks.md` | **DONE 2026-12-24** — derived recommended minimum (~1.30 GiB for js-v1 A=24 at T=65,536) from `prover_budget`; non-fatal WARN below / PASS with min shown above; pre-proof refusal unchanged |
| F-16e | Single GC implementation cleanup (remove GcHeap scaffold; RawGc only) | `tasks/feature/F-16-tasks.md` F-16e; `spec/notes/f16-gc.md` | **DONE 2026-12-24** — `GcHeap`/runtime gc module deleted, shared types in `zkvm-gc`, 10 RawGc tests, JS mirror test-only, v1 bytes unchanged, gc image rebuilt + real ceiling run |
| F-16 | Deterministic GC | `spec/zksandbox.md` §4.1/§9.1; `tasks/feature/F-16-tasks.md` | **DONE 2026-12-24** (including F-16e single-implementation cleanup) — F-16a/b/c/d: pinned `zkvm-runtime-ms-v1` collector + AOT `lower.mjs` root frames/`zkrt_gc_alloc` raw bridge; ceiling vector passes real gc image (output `48`) and no-GC fails pinned `MEMORY_LIMIT`; reproducible gc image + default script `179700`; v1 bytes unchanged; real `zks run --elf` execution verified; pressure gc-image proof/verify OK on 8 GB box, default-script proof deferred to F-48e.5 (`spec/notes/f16-gc.md`) |
| F-17 | Correctly-rounded transcendental libm | `spec/language/js.md` annex A/§3; `spec/zksandbox.md` §9.1; `tasks/feature/F-17-tasks.md` | DONE (`spec/notes/f17-libm.md`; established `cbrt`/`hypot` subset released, other D.3 functions stay JS-B17) |
| F-18 | Extended Number conversions (`toFixed`/`toPrecision`/`toExponential`/radix `toString`) | `spec/language/js.md` §11.0/§11.4; `spec/zksandbox.md` §9.2.1; `tasks/feature/F-18-tasks.md` | DONE (`spec/notes/f18-number-formats.md`; 2.0.0 image + oracle vectors + registry dispatch) |
| F-20 | Canonical JSON number fast path / outbound arg serialization (optimization) | `spec/notes/p04-hello-memory.md`; `tasks/feature/F-20-tasks.md` | DONE (`spec/notes/f20-json-number-fastpath.md`; 4.00M threshold / ~1.59 GiB outbound, production ELF 28.6 KiB) |
| F-21 | Runtime startup cost: SHA-384 commitments + ELF size (optimization) | `spec/notes/p04-hello-memory.md`; `tasks/feature/F-21-tasks.md` | SUPERSEDED by F-23 (fallback implemented: 1,835,420→1,279,220 cycles 1.435×, ELF 24,168 B, study + fresh A=24 seal in `spec/notes/f21-runtime-startup.md`; ≥5× gap documented) |
| F-22 | Re-prove refreshed production A=24 image (new image_id after F-20) | `spec/notes/f12-runtime-integration.md`; `tasks/feature/F-22-tasks.md` | DONE (`spec/notes/f22-a24-reproof.md`; 1,835,420 cycles, T=2^21 seal 3.60 GiB / 105.9 s) |
| F-23 | Minimal attested output: commitments out of the guest (§3.3.1) | `spec/zksandbox.md` §3.3.1; `tasks/feature/F-23-tasks.md` | DONE (`spec/notes/f23-minimal-attested-output.md`; hello 39,171 cycles, T=2^16/2^17, A=24 seal 2.11 GiB / 12.7 s, VR-B9 + native derivation, fixtures/gates green) |
| F-24 | Bounded execution memory: compact trace records / trace storage (optimization) | `spec/notes/p05-dense-vs-trace.md`; `tasks/feature/F-24-tasks.md` | DONE (`spec/notes/f24-trace-storage.md`; 392→64 B/cycle =6.125×, loop RSS 446.6→119.0 MiB, proofs byte-identical, gates green) |
| F-25 | Host memory manager (0.2.0): RAM+disk pool, budget/failure, CLI config | `spec/zksandbox.md` §1.2/§4.3/§9.3; `spec/notes/f25-host-memory-manager.md`; `tasks/feature/F-25-tasks.md` | **DONE 2026-12-23** — off-by-default allocator file-backed pool, aligned base headers, unlink/release, cap/admission refusal, doctor (pool-aware memory fit when on, RAM-only when off)/config/docs; A24 echo/ct proofs byte-identical under cgroup caps (4.24× / 5.29× RAM; 246,686 B `ebf66424…`, 471,270 B `9d0871ad…`) |
| F-44 | Large example + host-memory-manager performance showcase (0.2.0) | `tasks/feature/F-44-tasks.md`; `spec/notes/f44-large-example.md` | **DONE 2026-12-23** — `examples/credit-transfer-batch/` T=1,048,576; off 141.17 s/2002.1 MiB, on 512 MiB cgroup 228.13 s/511.6 MiB, proof `8cc3689c…` byte-identical, verify OK; 531 allocs / 7,572,906,798 bytes / 1,785,702,711 peak live, scratch empty; example-only |
| F-45 | Cross-host build determinism (F-44 finding; prerequisite for F-05b) | `tasks/feature/F-45-tasks.md`; `spec/notes/f45-build-determinism.md` | **DONE 2026-12-23** — pinned toolchain preflight (clang/lld 20.1.2, rustc 1.100.1), canonical metadata/remap wrapper preserving tracked pins, two-checkout repro PASS (echo bundle/proof + batch bundle/vk); evidence aligned on declared host; F-05b closed 2026-12-24 after the F-49 gate condition was met |
| F-46 | Official image release record/version + official-only toolchain check (0.2.0) | `tasks/feature/F-46-tasks.md`; `spec/notes/f46-official-image.md`; `images/OFFICIAL_IMAGES.md` | **DONE 2026-12-23** — custom builds silent/any toolchain; official `OFFICIAL_IMAGE_BUILD=1` pins; `js-v1@0.1.0` record `4004b3f9…`/hashes; generator `--write/--check` + release job; docs/tests/gates green |
| F-48 | Host memory config: `[memory] ram/scratch`, config file, `zks init`, remove legacy manager env flags (0.2.0) | `tasks/feature/F-48-tasks.md`; `spec/notes/f48-memory-config.md`; `spec/zksandbox.md` §9.3 | **DONE 2026-12-23** — dependency-free `[memory]` config/precedence/units/`zks init`; always-on manager (RAM budget + file-backed scratch spill, `scratch=0` pure RAM, tmpfs check), env flags removed; recalibrated footprint model admits default `1g+2g` batch (2 GiB estimate) and refuses below capacity; proofs byte-identical + verify OK (echo/ct/batch), scratch empty; docs/spec updated |
| F-47 | `zks image` manager + official image index (0.3.0) | `tasks/feature/F-47-tasks.md`; `spec/notes/f47-image-manager.md` | **DONE 2026-12-24** — index/local store + verified `ZKSIMG01` bundles; `zks image list/add/info/use/remove`; installed recipe compile lookup (`--image`/`[image] default`/bundled `js-v1`); `images/image_bundle.py` + publish asset; fake-index e2e add→use→compile/prove→verify→remove; errors bad hash/unknown/offline/corrupt; no protocol/image-byte change; gates green |
| F-49 | Backend fork internal hardening (before WASM; audit excluded) | `tasks/feature/F-49-tasks.md`; `spec/notes/f49-backend-hardening.md`; `spec/notes/f49-sbom.txt` | **DONE 2026-12-24 (internally hardened; NOT an audit; OQ 5 open pending F-50)** — F-49a inventory/threat model; F-49b deterministic adversarial/fuzz suites (verifier/SDK/registry/backend/CLI); F-49c fixed CLI manifest/input boundary (`validate_bundle` full schema/limits + `IO-B6`; zero-limit bundle now rejected) and `zkvm-backend` `log_t=6..=40` T=64 bug; offline deps/license check + SBOM; pinned verifier wasm unchanged; gates green |
| F-49d | Single-fault verifier vectors + planted-fault scoring | `tasks/feature/F-49d-tasks.md` | **OPEN 2026-12-24 (owner GO)** — one-fault vectors per `VR-B*`/`IO-B*`, boundary rows, planted faults + `cargo-mutants`, native/wasm/backend agreement; before F-50 |
| F-49e | `spec/SOUNDNESS.md` claims/status register | `tasks/feature/F-49e-tasks.md` | **OPEN 2026-12-24 (owner GO)** — terms table + claim/status/rests-on/evidence rows; before F-50 |
| F-50 | Independent backend audit (external) | `tasks/feature/F-50-tasks.md` | **ON HOLD** |
| P-03 | Q10 out-of-core proving feasibility — measurement/report only | `spec/zksandbox.md` §9; `tasks/probe/P-03-tasks.md`; `spec/notes/p03-out-of-core.md` | **DONE 2026-12-23 — GO**: host memory manager at A=24/T=262144 2,374→448 MiB, 41.17→64.41 s (5.30× / 1.56×); OQ 12 closed |
| P-05 | Dense 2^A vs trace witness isolation (report only) | `spec/notes/p05-dense-vs-trace.md`; `tasks/probe/P-05-tasks.md` | DONE (`spec/notes/p05-dense-vs-trace.md`) |
| P-04 | hello-world memory cost breakdown + optimization levers (report only) | `spec/notes/p04-hello-memory.md`; `tasks/probe/P-04-tasks.md` | DONE (`spec/notes/p04-hello-memory.md`; follow-ups F-20/F-21) |

## Working rules

- **Next task = the first open/active row in plan order**; when an agent is told to
  take the next task, it reads that row's brief/spec, implements, pushes slices,
  and reports. No task-brief rewrite is needed between tasks.
- **Task briefs** (`tasks/<type>/<ID>-tasks.md`) are instructions; normative
  detail is in the specs above. See `tasks/README.md` and `spec/task.naming.md`.
- **One slice → one commit → push `origin/develop`; tick `TASKS.md` only with
  evidence.** A local commit is not a deliverable.
- **Vectors are the conformance truth:** case schema and minimums live in
  `vectors/README.md`, `spec/language/js.md` §5, and `spec/zksandbox.md` §7.
- **If spec and implementation disagree**, report it; don’t silently change the
  wire format.
