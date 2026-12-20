# F-26 — RV64IM M extension and c=7 layout (task brief)

Status: **OPEN — architecture ruled 2026-12-20; implementation pending.**
Normative references: `spec/zksandbox.md` §2, §3.1, §3.6, §4.3; changelog
2026-12-20 (c). This brief is instructions; the spec is the contract.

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
  120-bit/cycle reserve and **no per-cycle width widening**. This is a target,
  not a built result: current 230-row `mul64` (c6/RV64I) stands until a
  replacement passes KATs and proof measurement. Macros may cross instance
  boundaries; the target is a row bound, not an alignment rule.
- Existing c6/RV64I images, keys, receipts and their `backend.id="rv64i"`
  stay pinned and verifiable. RV64IM images use `backend.id="rv64im"` and
  their own version/image_id. Fused lo/hi multiply and div/rem precompiles
  are permitted optional, separately accepted image-pinned accelerators
  (needed to avoid running `mul`+`mulhu` twice for one 128-bit product).

**Non-claims until measured:** 64–80 rows is not achieved yet; c7 prover
RSS/proof-byte behavior is not yet measured; 230-row cost is not replaced;
no "memory-neutral" claim beyond the raw committed-bit arithmetic.

Acceptance gates (each slice independently reviewable; one commit + tests
unless noted):

- [ ] **F-26.1 — c=7 layout + fixtures.** Backend `log_cycles=7`/`LOG_CYCLES=7`,
  `NW=262,144`; keep `pw64/pw32/pw16/pw8` =120 bits/cycle; min instance/cycle
  padding 128; update keygen/prover/pad paths and circuit layout assertions;
  regenerate c7 vectors (e.g. cpu/fib) and add a layout test asserting
  `(ordinary 1,920 + pw 120)×128 + state 512 = 261,632`, NW 262,144, spare
  512/instance. Add a proof smoke at c7. **Measure and record** c7 vs c6 raw
  witness/proof/RSS at comparable T; expose any per-instance fixed cost before
  claiming memory neutrality end-to-end. Do not break old c6 verification:
  keep the old layout path/verifier behavior under its pinned `rv64i` id.
- [ ] **F-26.2 — RV64IM toolchain + decoder identity.** Accept the eight M
  opcodes in the assembler/decoder and ELF path; build the runtime target for
  RV64IM (no soft-int fallback for normal `*`/`/`); set new manifest
  `backend.id="rv64im"` with its own version and keep `rv64i` registry support
  for old images. Confirm compiler emits M instructions instead of
  `__muldi3`/`mul128`/`__udivdi3` calls for ordinary arithmetic. Add decode/
  round-trip tests and negative tests for reserved/unsupported encodings.
- [ ] **F-26.3 — M macro expansion baseline (functional).** Expand all eight
  M instructions to RV64IM architectural semantics, one 64-bit `rd` per
  instruction. Start with the existing macro shapes if useful (`mul64`
  two-result core selected for low/high; `divrem64` shape for div/rem) so the
  baseline is end-to-end correct before optimizing. Signed high multiplies
  (`mulh`/`mulhsu`) and `div/rem` signed/unsigned, divide-by-zero, and
  `MIN_INT / -1` must match the RISC-V M spec exactly. Add exhaustive edge
  KATs plus proof smoke; measure rows per op. No claim of 64–80 yet.
- [ ] **F-26.4 — row-level multiply optimization (the target).** Design and
  build the new multiply macro that covers 64×64→128 ≤128 rows (goal 64–80),
  using the 120-bit/cycle reserve only (fused product+accumulate and/or
  Karatsuba schedule; one 8×8 tile per 120-bit slot; no width expansion).
  Prove row-level KATs and corrupted-witness rejection; measure `mul` and
  `mulh*` rows; record T/proof/RSS effect on hello-like, float-math and
  numberToString workloads. If ≤128 is not met, record the measured shortfall
  and do not claim the target. Existing `mul64` remains available for pinned
  c6 images; do not silently retire it.
- [ ] **F-26.5 — fused pair precompile / compiler gluing.** Permitted optional
  accelerator: one macro returns both halves (`lo,hi`) for a matching
  `mul`+`mulh*` pair (and optionally quotient+remainder for div/rem) so common
  128-bit operations do not run the multiply macro twice. Implement via an
  image-pinned precompile/ECALL ABI (extend the closed selector menu/spec) or
  a decoder peephole with one fixed result contract; add KATs, cost, and
  no-double-write/no aliasing tests. Must remain optional; ordinary M
  instructions stay valid without it.
- [ ] **F-26.6 — runtime/softfloat integration.** Replace soft-int helpers
  (`__muldi3`, `mul128`, `__udivdi3`, `__umoddi3`, etc.) and softfloat's
  multiply/divide paths with M (or fused precompile where declared); rebuild
  the runtime image with RV64IM and new c7 keys/manifest/image_id. Run the
  vector/integration gates (102/102 and relevant runtime/fuzz/release gates),
  and record real proof evidence at A=24 for the new image. Keep old image
  pins and receipts valid; update registry tests to accept both backend ids
  with correct pairing. No host calls/private inputs added.
- [ ] **F-26.7 — evidence + close.** Add `spec/notes/rv64im-c7.md` (ruling,
  layout arithmetic, c6→c7 measurement, M KATs, multiply row count/proof
  measurements, fused-pair cost, old/new image ids, acceptance results).
  Tick F-26 in `TASKS.md`/`tasks/PLAN.md` only when all gates pass. Explicitly
  state any unmet target instead of narrowing the acceptance silently.
