# F-26 — RV64IM M extension and c=7 layout (task brief)

Status: **OPEN — architecture ruled 2026-12-20; implementation pending.**
Normative references: `spec/zksandbox.md` §2, §3.1, §3.6, §4.3; changelog
2026-12-20 (c)/(d). This brief is instructions; the spec is the contract.

**Ruling summary (do not weaken):**
- Runtime ISA target is **RV64IM** (`mul/mulh/mulhsu/mulhu/div/divu/rem/remu`).
  RISC-V fixes instruction semantics; the circuit is ours. Every M instruction
  expands to a multi-row macro; latency is not architecturally fixed.
- Layout is **c=7**: 128 cycles/instance, `NW=262,144`, committed bits/cycle
  still 2,048. Ordinary fields 1,920 + the 120-bit/cycle `pw` reserve
  (`2,040×128=261,120`) + 512-bit instance state = **261,632 used**, leaving
  512 bits/instance (4 bits/cycle) spare. The reserve is 15,360 bits/instance
  (120 bits/cycle; unchanged per cycle). Raw-memory-neutral versus c6.
- **Multiply target:** one 64×64→128 product in at most one 128-cycle
  instance's capacity (**≤128 trace rows; design goal 64–80 rows**), using the
  120-bit/cycle reserve and **no per-cycle width widening**. P-06 found no
  ≤64-row c6 construction, so c7 (128 cycles) is required; 64–80 is still a
  design goal, not a built result.
- **New structure only — no legacy accommodation.** The old c6/RV64I
  `mul64`/`divrem64` 230/779-row precompile structure and the 230-row macro
  are retired for the RV64IM target. Do not carry dual c6/c7 layout branches
  or preserve the old macro path in the new backend; old c6 artifacts remain
  historical pins, not a compatibility constraint on the new c7/RV64IM backend.
  New RV64IM images use `backend.id="rv64im"`, `backend.id="rv64i"` remains
  only the legacy id.
- **Approved accelerator:** build a new fused lo/hi multiply-pair precompile
  ("glue mul") and optionally a fused div/rem pair so 128-bit operations do
  not run the multiply/divide macro twice. It is a new image-pinned entry with
  its own ABI/name; do not reuse the retired `mul64`/`divrem64` structures as a
  compatibility requirement.

**Non-claims until measured:** 64–80 rows is not achieved yet; c7 prover
RSS/proof-byte behavior is not yet measured; the new macro is not built; no
"memory-neutral" claim beyond raw committed-bit arithmetic.

Acceptance gates (each slice independently reviewable; one commit + tests
unless noted):

- [ ] **F-26.1 — c=7 layout + fixtures (START HERE; layout only — no M opcode
  semantics yet).** Make the clean c7 layout real; nothing from c6 is carried
  forward as a compatibility branch.
  - **Goal / exact arithmetic.** Set `log_cycles = 7` (128 cycles/instance) and
    `NW = 262,144`; keep ordinary per-cycle fields 1,920 + `pw64/pw32/pw16/pw8`
    120 = 2,040, plus fixed 512-bit `S_in`/`S_out` state →
    `2,040×128 + 512 = 261,632` used, **512 bits/instance (4 bits/cycle)
    spare**, committed bits/cycle 2,048. `pw` reserve = 120 bits/cycle
    (15,360/instance); field definitions unchanged.
  - **Replace the c6 constants cleanly.** Update `om-circuit`
    (`Params::default.log_cycles` / layout/stats), `om-protocol::keygen`
    (`LOG_CYCLES`, `Derived::new`, `Instance`/`instance` min-T and s =
    n−LOG_CYCLES), `om-format` (`LOG_CYCLES`, `decode_proof`,
    `pcs_free_k_count`), `om-prover` padding (`run_padded_with_min` min ≥128),
    and any hard-coded `log_cycles: 6` in tests/examples/generators. Do **not**
    add dual-layout/c6 compatibility paths; replace old c6 production
    constants with c7, keep only historical notes/notes referencing c6.
  - **Scan:** `grep -rn "LOG_CYCLES\\|log_cycles" backend/crates --include=*.rs`.
    Known files today: `om-circuit/src/circuit.rs`,
    `om-protocol/src/keygen.rs`, `om-format/src/lib.rs`,
    `om-prover/src/prove.rs`, `om-circuit/tests/{circuit,vectors}.rs`,
    `om-circuit/examples/regen_cpu_vector.rs`, `om-format/tests/vectors.rs`,
    `om-verifier/tests/fuzz.rs`, `om-prover/examples/regen_fib_vector.rs`.
    Minimum padded `T` is 128 cycles (2^7); update range checks/tests.
  - **Fixtures + layout test.** Regenerate c7 CPU-layout and fib/proof
    fixtures (replacing the c6 test vectors; old c6 note/report values stay
    historical only). Add/assert layout test: ordinary 1,920, pw 120, state
    512, used 261,632, NW 262,144, spare 512/instance, min T 128.
  - **Proof smoke.** Add a c7 proof smoke (tiny fast test profile + c7-keygen
    real smoke) that proves/verifies. Update `verifier.wasm` only if its build
    hash changes; if so record the refresh and rerun affected receipts gate.
    Do not add legacy c6 proof smoke duties.
  - **Measurement.** Against the historical c6 numbers, measure c7 proof
    bytes/RSS/wall at a small comparable padded T (fit the local ~2.2 GiB exec
    memory cap; no A=24 T=2^23 here), plus instance count. Raw committed bits/
    cycle should be 2,048; record per-instance fixed costs and do not claim
    end-to-end memory neutrality until measured. Put initial numbers in
    `spec/notes/rv64im-c7.md` draft/F-26 notes.
  - **Acceptance:** focused `om-circuit`, `om-format`, `om-protocol`,
    `om-prover` suites + layout test + c7 fixture/proof smoke pass; no M
    opcodes, no 64–80-row claim, no old `mul64` retention work. Tick only
    F-26.1; leave F-26.2…F-26.7 unchecked.
- [ ] **F-26.2 — RV64IM toolchain + decoder identity.** Accept the eight M
  opcodes in the assembler/decoder and ELF path; build the runtime target for
  RV64IM (no soft-int fallback for ordinary `*`/`/`); set new manifest
  `backend.id="rv64im"` with its own version. Confirm the compiler emits M
  instructions instead of `__muldi3`/`mul128`/`__udivdi3` calls. Add decode/
  round-trip tests and negative tests for reserved/unsupported encodings.
- [ ] **F-26.3 — M macro expansion baseline (functional).** Expand all eight
  M instructions to RV64IM architectural semantics, one 64-bit `rd` per
  instruction. Build the new macro baseline (the old 230-row macro is
  reference material only, not a compatibility target). Signed high multiplies
  (`mulh`/`mulhsu`) and `div/rem` signed/unsigned, divide-by-zero, and
  `MIN_INT / -1` must match the RISC-V M spec exactly. Add exhaustive edge
  KATs plus proof smoke; measure rows per op. No claim of 64–80 yet.
- [ ] **F-26.4 — row-level multiply optimization (the target).** Design and
  build the new ≤128-row (goal 64–80) 64×64→128 multiply macro using the
  120-bit/cycle reserve only (fused product+accumulate and/or Karatsuba
  schedule; one 8×8 tile per 120-bit slot; no width expansion). Prove row-level
  KATs and corrupted-witness rejection; measure `mul` and `mulh*` rows; record
  T/proof/RSS effect on hello-like, float-math and numberToString workloads.
  If ≤128 is not met, record the measured shortfall and do not claim the
  target. Do not keep the old `mul64` macro as a compatibility path.
- [ ] **F-26.5 — fused pair precompile ("glue mul") + compiler lowering.**
  Build the approved new accelerator: one macro returns both halves (`lo,hi`)
  for a matching `mul`+`mulh*` pair (and optionally quotient+remainder for
  div/rem) so 128-bit operations do not run the multiply macro twice. This is
  a new image-pinned precompile/ECALL selector contract (define name/selectors
  in spec/ABI) or decoder peephole with one fixed result contract; add KATs,
  cost, and no-double-write/no-aliasing tests. Ordinary M instructions remain
  valid without it; old `mul64`/`divrem64` names/ABI are retired and not
  reused as a compatibility layer.
- [ ] **F-26.6 — runtime/softfloat integration.** Replace soft-int helpers
  (`__muldi3`, `mul128`, `__udivdi3`, `__umoddi3`, etc.) and softfloat's
  multiply/divide paths with M (or the new fused precompile where declared);
  rebuild a new RV64IM/c7 runtime image + new keys/manifest/image_id. Run
  vector/integration gates (102/102 and relevant runtime/fuzz/release gates)
  and record real proof evidence at A=24 for the new image. Do not add old c6
  backend compatibility branches; registry/tests should exercise the new
  `rv64im` image cleanly.
- [ ] **F-26.7 — evidence + close.** Add `spec/notes/rv64im-c7.md` (ruling,
  layout arithmetic, c7 measurements, M KATs, multiply row count/proof
  measurements, new fused-pair cost/ABI, new image id, acceptance results).
  Tick F-26 in `TASKS.md`/`tasks/PLAN.md` only when all gates pass; explicitly
  state any unmet target instead of narrowing acceptance silently.
