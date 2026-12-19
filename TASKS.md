# TASKS — builder's running checklist

> **The contract is `spec/`** (technical detail and acceptance) + `tasks/PLAN.md`
> (major phases and task references). This file is only the ordered, tickable
> view of what is open now. It does not restate acceptance criteria — read the
> spec sections referenced by the task before starting. Tick items, link the
> commit/PR, keep the order honest.

## Phase 0 — gates (both must exit green before Phase 1 opens)

- [x] **F-VS** — vertical slice: micro-program → one seal produced and verified end-to-end.
  *Historical, do not re-run.*
- [x] **F-00** — numeric-law spike — **green**: printer passes the gate, cost table
  in `spec/notes/spike-numeric.md` §7, NAMED cases promoted to `vectors/float/`.
  Outcome: **(a) `floats: true`**. Details in `probes/f00-numeric/README.md`.
  Acceptance work:
  - [x] fix ① `cmp_dist` NULL out-param — pass a scratch `bi`; never write guest address 0
  - [x] fix ② x<1 hang — root causes fixed (`decimal_exponent` floor, `ge_pow10` negative exponent, division remainder); `render_digits` bounded
  - [x] fix ④ denormal exponent — predecessor-zero lower bound and s-nearest choice fixed (`5e-324` prints `5e-324`)
  - [x] 31/31 `NAMED` + 64/64 sweep pass (oracle + A.6 round-trip) on the guest
  - [x] 20-case float-edge cycle-cost table + final go/no-go note in `spec/notes/spike-numeric.md` (§7, 2026-12-17)
  - [x] promote the NAMED cases into `vectors/float/` (+ A.6 extras) — 37 vectors, `ce8ae97`
  - [x] commit `probes/f00-numeric/fmt2.c` (+ harness) — committed 2026-12-16; fixes 2026-12-17

## Phase 1 — the compiler (opens after F-00 green + the GO)

- [~] **F-04p — `mul64`/`divrem64` precompiles (mandatory v1, first priority)** — Tier-1 `mul64` + `divrem64` + cleanup DONE in vendored `backend/`; Tier-2 SHA/Keccak remain backlog — full
      agent-facing breakdown in **`tasks/feature/F-04p-tasks.md`**. Design `spec/notes/mul64-design.md`;
      layout c=6 `NW=131,072`, 7,680 bits/instance `pw` reserve, memory neutral.
      Subtasks (each one commit + tests):
  - [x] F-04p.1a layout c=6 + pw fields + min T=64 (`2d65615`, `26ad74e`, `907bdf9`)
  - [x] F-04p.1b `pmul8` 8×8 tile R1CS gadget + witness fill, exhaustive test (`ea06197`)
  - [x] F-04p.2 `pmul8` VM/reference semantics + row-level KATs (`79fed64`; proof smoke landed with F-04p.3)
  - [x] F-04p.3 `mul64` 230-cycle macro + ECALL a7=0/1 dispatch, KATs, real proof smoke (`3c26334`, `e365d8e`)
  - [x] F-04p.4 `divrem64` macro (a7=2), KATs + cycle count — **DONE in vendored `backend/`** (`backend/crates/om-isa/src/bytecode.rs`: 779 cycles/call, KATs + zero-divisor trap + proof smoke; selector a7=2)
  - [x] F-04p.5 F-00 re-measurement with precompile path — gate 31/31+64/64, table 724k→466k typical (`a565c4a`)
  - [x] F-04p.6 menu/ABI/manifest alignment notes in `spec/notes/mul64-design.md`/bridge README (closed selector map 0/1/2, unknown traps, pinned menu)
  - [x] F-04p.7 old c=2 fixture cleanup — regenerated c=6 `cpu.json` and `fib_ligerito_test.json` via Rust generators in `backend/` (`om-circuit/examples/regen_cpu_vector.rs`, `om-prover/examples/regen_fib_vector.rs`); 4 legacy tests unignored and green; stale c=2 constants in backend tests updated
  - Note: feasibility spike closed 2026-12-17; `divrem64`, macro trimming, conversion optimization, Tier-2 SHA are production backlog, not Phase-1 blockers
      Then Tier-2 `sha256_compress`/`sha256_extend` block gadgets (multi-instance or larger c); higher tiers compose as ordinary code over `mul64`/`divrem64`.
- [x] **F-01** — subset validator + static shape checker + CLI — **done** (`91dfe9a`..`8a8055f`, 19 reject vectors, 25 tests green). Detailed tasks:
      `tasks/feature/phase1-tasks.md`): F-01.1 parser/AST → F-01.2 rule registry → F-01.3 rule
      checks → F-01.4 shape checker → F-01.5 `vectors/reject/` (19 rules) → F-01.6
      `zksandbox check`/`compile` CLI + reject runner scaffolding
- [x] **F-02** — bundler ADR (esbuild 0.28.2) + tool pin + normalized bundle + cross-cwd identity tests (`39d1b8e`); CI two-runner job still pending
- [x] **F-02.3-ci** — GitHub Actions two-runner hash comparison job (`0d02648`)
- [x] **F-03.1** canonical WASM encoder + validator (`3ce235d`)
- [x] **NEXT-1 (agent) — F-04.1-fix: `mapping.toml` i32 truncation + totality check.** — DONE (`89dde17`). `mapping.toml` currently maps i32.add/sub/shl/shr to 64-bit RV64 ops; fix to RV64I W-width ops (`addw/subw/sllw/sraw/srlw`) and mask `and/or/xor` to 32 bits. Strengthen `check_totality()` beyond name-set/length equality (compare each mapping entry against emitter's canonical sequence; i32 truncation/width aware).
- [x] **NEXT-2 (agent) — F-03.2-mem64: migrate stage-3 encoder/validator + lower.mjs to memory64-only.** — DONE (`537dfc1`). Per spec commits `bbcb69f`,`e3f633e`,`2814c17`: `zkvm-wasm` encoder emits memory64 memory section (limits flag `0x04`, u64 LEB min/max/memarg offsets), validator checks memory section and data segments (reject non-memory64 with `IO-B10`; data-segment offset expr must be i64); `lower.mjs` migrates pointers/memory operands to i64 and removes memory32 legacy. Keep lengths/capacities/indices and branch conditions i32 (agent Q1/Q6). Tests must validate in Node/v26 memory64 per spec `bbcb69f` etc.
- [x] **NEXT-3 — resume remaining F-03.2 slices** after NEXT-1/NEXT-2 (e5, f2–f5, rest g3/g4–g6, rest h2/h3–h5, i1–i3); F-03.2 details below. — DONE (`c76cd0c`, `577b8e2`, `49b890f`, `2dcce6d`).
- [x] **NEXT-4 (agent) — F-04.2b bridge control flow (START NEXT).** — generic MVP+memory64 emitter landed with b–f coverage (`generic.rs`), trap/slot ABI v1 docs + tests. ELF/om-fork leg skipped locally (toolchain absent). In `zkvm-bridge`, implement RV64I emission for block/loop labels, `br`/`br_if`, `if`/`else`, `br_table` if needed, `return`/`unreachable`/`nop`; tests compare ELF behavior against Node/V8 WASM for control-flow fixtures. Then continue F-04.2c (memory64 load/store widths, bounds/alignment, memory.size, memory.grow -> arena ceiling/MEMORY_LIMIT, artifact-read-once). F-07 waits; F-03.3 can run in parallel.
- [ ] **F-03.2** closed MVP+memory64 lowering/interface — **split in `tasks/feature/F-03.2-split.md`**:
      F-03.2a numeric core DONE; b control-flow and c expressions mostly DONE.
      **Bindings d1–d5 DONE** (`0d0bca7`, `dff4f4c`, `484ed6f`, `fb5851f`, `71efc3c`).
      **Arrays e1–e4 DONE** (`90821aa`, `db4510e`, `6b01aec`, `f4759a5`); **e5 DONE** (`c76cd0c`:
      map/filter/forEach/some/every/find/findIndex/reduce with inline callbacks/captures).
      **Records f1 DONE** (`3a083fa`); **f2–f5 DONE** (`49b890f`: declared shapes, optional-null
      slots, canonical JSON.parse/stringify, Object.assign merge). **Strings g1 DONE**; g2 partial
      (byte indexing + slice/codePointAt alignment traps); g3–g5 DONE and g6 basic numeric/string
      conversions DONE (`577b8e2`, including split/replace $ patterns, case mapping known-answer
      set, padStart/End, at/codePointAt, String.fromCodePoint, numberToString integer/decimal).
      **h1 Math whitelist + constants DONE**; **h2 DONE** (`577b8e2`: String/Number/Boolean/
      parseInt/parseFloat); **h3–h5 DONE at lowering stage** (`2dcce6d`: Error/throw/try/catch/
      finally, fault trap paths, slot ABI lowering with literal-only __call dispatch); **i1–i3 DONE**
      (`2dcce6d`: deterministic `.zksandbox` metadata, golden SHA-384 corpus, line diagnostics).
      memory64-only lowering/validator landed (`537dfc1`). repeat overflow guarded in lowering (clean
      halt; final MEMORY_LIMIT reason mapping is F-RT). Lowering suite 31/31 green. Spec updated:
      `4ebe927` (max_cycles/no-silent-failure), `bbcb69f`/`e3f633e`/`2814c17` (TERMS glossary,
      runtime rename, memory64-only, max_image_memory_bytes, max_call_depth, backend rv64i).
      Remaining runtime-dependent work is F-RT (real input-region read, output/outbound buffers, full
      exact numberToString, status mapping).
- [x] **F-03.3** determinism/golden tests for lowering — two-run/cwd byte identity, source-order determinism, stable `.zksandbox`, golden SHA-384 corpus (`tests/determinism.rs`, lowering golden).
- [x] **F-04.1** `mapping.toml` (171 ops) + totality checker/test — **reopened by reviewer finding, fixed i32 width law + structural validation (`89dde17`)**
- [ ] **F-04.2** bridge emitter + invariants — **split in `tasks/feature/F-03.2-split.md`**:
      F-04.2a i32 straight-line DONE; **F-04.2b–f generic emitter DONE in-tree** (control flow, memory64 ops/traps/grow ceiling, i64/precompile div/rem, softfloat calls, invariant scan, trap/slot ABI v1 docs). ELF builds/`om run` available with vendored `backend/`; verified locally.
- [x] **F-04.3** differential vs WASM runtime — Node/V8 reference suite + ELF `om run` legs green (`tests/differential.rs`, `spec/notes/differential.md`); i64.div ELF runs against vendored `backend/` a7=2; f64 ELF leg still skipped (softfloat runtime symbols absent from guest runtime).
- [x] **F-04.4** startup/cycles-per-step report — **DONE** (`spec/notes/runtime-costs.md`): minimal AOT hello artifact via `hello/build_hello.sh`; `om run --max-cycles` bisection gives startup **104** cycles (N=0), N=100 **27663**, N=1000 **277008** (≈276.9 cycles/iteration steady-state); reproducible script `hello/measure_cycles.py`.

## Phase 2 — the runtime and the module (staged)

- [x] **F-RT** — runtime library — **split in `tasks/feature/F-RT-tasks.md` (RT-1…RT-6)**; **RT-1…RT-6 DONE** (`compiler/crates/zkvm-runtime/`: RT-1 entry/memory64/meters/status (`tests/rt1.rs`); RT-2 I/O+closed slot dispatch (`tests/rt2.rs`); RT-3 UTF-8 strings/case tables/R-03 (`tests/rt3.rs`); RT-4 arrays/records/canonical JSON/R-01/R-08/R-09/R-21 (`tests/rt4.rs`); RT-5a math/conversions + exact annex A.3 shortest-roundtrip `numberToString` shared with RT-3d and all 37 `float/` vectors (`tests/rt5a.rs`); RT-5b integer-only canonical-NaN softfloat + mul64/divrem64 soft-vs-precompile KATs + f64 ELF bridge leg enabled under `om run` (`tests/rt5b.rs`, bridge runtime symbols); RT-5c Error/throw/try/catch/finally, annex C.2 byte-exact faults, catchability split, manifest limits, reachable `limits/` vectors (`tests/rt5c.rs`)). RT-6a real F-04.4 measurements in `spec/notes/runtime-costs.md` (startup 104, N=100 27663, N=1000 277008, ~276.9 cycles/iteration); RT-6b `compiler/tools/vector-adapter.mjs` executes compiled vector WASM with output-hash/status assertions (adapter snapshot **102/102 full pass**: float-edge 37/37, string 17/17, control 7/7, slot 3/3, reject 19/19, determinism 2/2, limits 17/17) and `tests/rt6b.rs` asserts control/determinism green.
      (UTF-8 string methods, canonical JSON, arrays, pinned merge sort, `crypto.sha256`,
      softfloat, slot impls, step counter)
- [~] **P-1 (agent) — prover memory budget + low-A seal test.** **DONE:** host gate `zkvm_receipt::prover_budget` + CLI example refuses pre-proof with explicit out-of-model failure log (no receipt/status); distinct low-A claim-emitting image `images/js-v1-a20/` (A=20, image_id `721817240212adf4…`) rebuilt/packaged/proved/verified on this host: real `provable-120` seal `T=1,048,576`, 572,022 B proof, ~1.9 GiB peak RSS, `om verify` **OK**, F-08 wasm verify **OK**, tamper rejects `VR-B6` (see `spec/notes/v01-evidence.md`; `images/js-v1-a20/README.md`). **PENDING:** A/T RSS/wall sweep (16/20/24/26/28 on adequate machine) to choose any future production profile default.
- [~] **F-05a / F-05b** — backend-fork integration + image manifest: **F-05a DONE via low-A claim-emitting integration image** `images/js-v1-a20/` (A=20, own manifest/image_id `721817240212adf4…`, real `provable-120` seal T=1,048,576 + `om verify` OK + deterministic proof/instance; recipe/commands/evidence in its README and `spec/notes/v01-evidence.md`). High-A `images/js-v1/` (A=28) remains recipe/high-memory profile; production A=24/A/T sweep pending P-1. F-05b CI-reproducible build **gated on the fork's hardening milestone**.
- [x] **F-05c** — narrow backend boundary — **DONE** (`compiler/crates/zkvm-backend/`, README + `tests/boundary.rs`, 4 tests). **F-05c-1:** only `keygen`/`execute`/`prove`/`verify` exposed; `ImageAbi` has no prover/hash params; boundary pins `pcs=ligerito`, `pcs_profile=provable-120`, `hash_profile=sha384` (`pcs_r=2`, `pcs_t=0`); manifest names and keys with `test`/`conjectured-100`/mock/SHA-256 rejected as **IO-B8** before work. **F-05c-2:** all `om_sdk::SdkError`/backend failures map to `BoundaryError::OutOfModel` with explicit failure log + no receipt/no status; `UnsupportedReceiptBackend` (via `check_receipt_backend`) is a distinct error type for manifests naming a backend build this crate cannot run; tests cover refusal/no-receipt paths and profile pin. No A=28 proving.
- [x] **F-06** — receipt assembly in `compiler/crates/zkvm-receipt/`: exact §3.3
      twelve-field canonical receipt, §3.4 SHA-384 domain-separated hashes,
      §3.5 input-region parse/build, ten-field claim tuple, all ten statuses
      (incl. synthetic `INTERNAL_FAULT`), total/injective 0..9 exit-code map,
      outcome-document status consistency, and verifier rejects `VR-B1…B8`
      (`tests/receipt.rs`, 7 tests green)
- [x] **F-07** — vector runner: all seven classes, one command, CI + standalone — **DONE** (`compiler/tools/vector-runner.mjs`, `tasks/feature/F-07-tasks.md`). **F-07a:** strict wrapper over verified adapter, no gap allowance, deterministic per-class summaries + per-case expected/got status/hash/rule/location failure reports, `--class` filter, `--compile-only` labelled non-acceptance and non-zero; current corpus **102/102 pass, exit 0**. **F-07b:** `.github/workflows/ci.yml` `vectors` job pins Node 26.12.1 per `compiler/tool-versions.json`, installs pinned parser via `npm ci`, builds `zksandbox`, and runs the same runner command; standalone instructions in `vectors/README.md`. **F-07c:** 9 temp-fixture negative tests in `compiler/crates/zkvm-subset/tests/vector_runner.rs` (wrong hash/status, missing/malformed case.json, reject wrong rule/location, missing/empty class, adapter gap non-zero, compile-only non-acceptance, `--allow-gaps` refusal); RT-6b marked consumed in `tasks/feature/F-RT-tasks.md`.
- [x] **F-08** — verify wasm: browser + node, no prover code; rejects `VR-B1…VR-B8`, accepts synthetic `INTERNAL_FAULT` — **DONE** (`verifier/`, `verifier/README.md`, `tasks/feature/F-08-tasks.md`). **F-08a:** `verifier/verifier.wasm` core via `om_verifier::verify_bytes_strict` + `zkvm-receipt` rules reconstructs public instance `(T, bound_region, claim_tuple, status.exit_code)`; deterministic checkout-path-independent build via fixed canonical staging (`build.sh`, sha256 `b50c71f2…`; `check-deterministic.sh` cmp-checks clean default target, separate target dir, and second checkout path). **F-08b:** shared matrix covers `VR-B1…B8` (malformed/wrong-key/tampered seal, artifact/hash/field mismatch, image_id, unknown v, malformed outbound, output hash, unknown/status-outcome, bound limits), **17/17 PASS in Node + headless Chrome**. **F-08c:** checked-in real `OK` seal + synthetic `INTERNAL_FAULT` (exit 9, outcome doc) fixtures verify; unknown v/status and status/outcome disagreement rejected (`VR-B4`/`VR-B7`). **F-08d:** same wasm/wrapper/cases in browser + Node harnesses; `dep-check.mjs` enforces verifier/`om-verifier` normal `cargo tree` has no `om-prover`/`om-sdk` (shared verifier-safe `om-protocol` crate holds `Derived`/common/params); `bundle-scan.mjs` reports imports=0, only minimal exports, no prover markers; CI `verifier` job runs deterministic checkout-path gate + dep-check + scan + both harnesses. No A=28 proving performed.

### Later verification hardening (after RT/runner)
- [x] **V-01** end-to-end artifact pipeline tests: script → artifact → RV64I ELF → prove/verify → receipt/output_hash — **DONE** (`spec/notes/v01-evidence.md`, `tasks/verify/V-01-tasks.md`). **V-01a (`64b5eca`):** claim-emitting RV64I runtime in `images/js-v1-a20/` (reads §3.5 region, hashes artifact/input+seed/output with §3.4 labels, `image_id` from §3.2 meta, limits/status, canonical 10-field claim tuple output; program output separate; `test_claim_runtime.py` byte-exact + field-sensitivity tests green). **Metering caveat:** `steps_used=122` is the minimal fixture shim's visible counter (entry + one per SHA-384 block), NOT the §4.3 per-wasm-op runtime counter; `step_limit`/`max_cycles` are recorded/only minimally checked at shim boundaries, not enforced over script execution — real runtime metering/limits remain V-02/V-04 or a real-runtime image. **V-01b (`8902547`):** `verifier/v01-e2e.mjs` live script→lower→WASM→RV64I ELF→artifact/region→real proof→receipt→`om verify`+`zkvm-backend::verify`+F-08 `verifier.wasm`, tamper output rejects `VR-B6`; real A=20 T=1,048,576 proof 572,022 B / ~2 GiB RSS; no A=28. **V-01c:** one command `node verifier/v01-e2e.mjs`, evidence recorded, CI `v01` job added. Formerly V-1.
- [x] **V-02** vector-driven conformance gate — **DONE** (`spec/notes/v02-evidence.md`, `tasks/verify/V-02-tasks.md`). **V-02a (`2c54c61`):** shared loader `compiler/tools/vector-loader.mjs` exhaustively loads all 102 `vectors/*/*/case.json` across seven classes (inputs/seed/limits/status/hash/reject rule+location, no undocumented fields), fails missing/unreadable/malformed/duplicate/unaccounted cases and missing/stale/duplicate coverage; `vectors/coverage.json` maps 102 = 78 runtime + 24 explicit gaps; loader tests 6/6. **V-02b (`a1f9980`):** `zkvm-runtime` conformance driven from shared loader (`rt_vectors.rs` loops 78 runtime vectors; `rt5a.rs` evaluates all 37 float scripts; inputs literal-extracted from vector scripts; loaded hashes/status asserted; hand-copied vector expectations removed); runtime tests call `Runtime::read_input()`/`__seed()` directly with loaded input/seed and explicitly do not count adapter literal substitution; 78 runtime covered, 19 reject + 5 control lowering gaps listed and not counted. **V-02c:** runner/adapter use the shared loader and enforce coverage gate; strict F-07 remains 102/102 gap-free exit 0; 12 runner negative tests (stale hash/status, missing/malformed/unreadable/unaccounted/duplicate cases, wrong reject rule/location, missing/stale/duplicate coverage, adapter gap, compile-only, allow-gaps refusal); CI `vectors` job runs loader tests + runtime tests + runner gate + strict runner.
- [x] **V-03** independent oracle/differential for runtime semantics — **DONE** (`spec/notes/v03-evidence.md`, `tasks/verify/V-03-tasks.md`). **V-03a (`e8c7bfe`):** standalone from-spec oracle `compiler/tools/vector-oracle.py` (no JS engine/runtime/lowering code, reads shared-loader corpus, never uses expected hash as input or oracle_output) implements annex A.3 exact-rational Number::toString + literal UTF-8 string oracle; **39/39 oracle:true match** (37 float-edge + 2 string), 0 gaps, 63 oracle:false listed out of scope (not counted); stale-hash mismatch negative test fails as expected. **V-03b (`7cef2ba`):** `compiler/tools/semantic-differential.mjs` compares actual stage-3 lowered WASM artifact behavior to independent references beyond bridge ops: **79/83 non-reject covered, 0 failures**, references Node/V8 22 (control/arrays/sort 7, slot/seed/output 3, determinism 2, UTF-8/string standard intersection 10), spec oracle 39 (37 float + 2 literal string cross-check), annex C.2/§4.3 spec fault/limit tables 19, pinned shape law 1 canonical-JSON shape; 4 explicit host-dependent string skips listed and not counted; 19 compile-time rejects out of scope. **V-03c:** one strict command `node compiler/tools/v03-gate.mjs` (no --allow-gaps) runs oracle + differential, CI `v03` job runs `node --test compiler/tools/v03.test.mjs` (4/4) + gate, evidence recorded.
- [ ] **V-04** negative/edge fuzzing — **split in `tasks/verify/V-04-tasks.md`** (V-04a boundary fuzz suite: input region/artifact/limits; V-04b runtime semantic edges: NaN/softfloat, UTF-8, JSON depth/cycles, limits/fault messages; V-04c gate/CI/evidence). Deterministic seeded, minimal reproducers, explicit skips never pass. Normative acceptance in `spec/zksandbox.md` §7 V-04.
- [ ] **V-05** verifier/receipt layer tests: `VR-B1…B8`, synthetic `INTERNAL_FAULT`, image reproducibility (F-05) and release process.
- [x] **V-06** close RT-6b adapter gaps before F-07 claim: **FULL 102/102 adapter pass** (`node compiler/tools/vector-adapter.mjs --allow-gaps` → float-edge 37/37, string 17/17, control 7/7, slot 3/3, reject 19/19, determinism 2/2, limits 17/17; no gaps/fails, strict invocation exits 0). Closed float exact-printer folding, string 4-byte İ/catchable faults, limits outcome emission, nested-array cyclic/depth JSON checks, and terminal step/cycle/memory/call-depth self-limit instrumentation under adapter limit config. F-07 runner/CI packaging landed separately (`compiler/tools/vector-runner.mjs`).

## Out of Phase 1 / later

- [ ] **F-06b** — chained receipts / recursive backend — v2, not scheduled
- [ ] **F-10** — Q10 out-of-core proving feasibility — report only: peak RSS vs T,
      wall clock, scratch size
- [ ] open questions in `spec/zksandbox.md` §9 (e.g. OQ 11 bundler byte-stability,
      pending F-02 measurement)
