# F-26 — RV64IM M extension and production layout (c=6; c7 historical)

Status: **CLOSED / DONE 2026-12-21 — RV64IM architecture ruled 2026-12-20; production layout c=6 by owner ruling 2026-12-20(g); F-26.8 DONE (c6 migration complete); F-26.4 CLOSED by owner ruling 2026-12-21(f) (≤128 target withdrawn; c6 counts accepted); F-26.5 DONE (fresh `mulpair` fused-pair precompile + peephole, evidence `spec/notes/f26.5-glue-mul.md`, renamed in F-26.9); F-26.9 DONE (rename + legacy cleanup); F-26.10 DONE (fresh `divrempair` fused div/rem precompile + peephole, evidence `spec/notes/f26.9-f26.10-pairs.md`); F-26.11 DONE (P-09/P-10 probe features/code/tests/examples archived to `probes/f26.11-p09-p10-circuit/`, evidence `spec/notes/f26.11-probe-extraction.md`); F-26.6 DONE (RV64IM M softfloat/softint, rebuilt A=24 production + A=20 low-A images, real A=24 hello/heavy JS proofs, evidence `spec/notes/f26.6-rv64im-image.md`); F-26.7 DONE (full close evidence `spec/notes/rv64im-c6.md`).**
Normative references: `spec/zksandbox.md` §2, §3.1, §3.6, §4.3; changelog
2026-12-20 (c)/(d)/(g); `spec/notes/layout-instance-comparison.md`. This brief
is instructions; the spec is the contract.

**Owner update 2026-12-20(g) — layout c=6, supersedes c7 production ruling:**
P-07–P-10 measured c5–c7 × W=2,048–8,192. c6@2,048 matches c7's multiply slot
counts (93/29/174–180) with half NW and lower rho and measured faster/lower
RSS at comparable proof bytes; W=4,096/8,192 lose globally outside
multiply-only. Production layout is therefore **c6**: 64 cycles/instance,
`NW=131,072`, ordinary 1,920 + reserve 120 = 2,040/cycle (`2,040×64=130,560`)
+ 512-bit instance state = **131,072 used, 0 spare/instance**, committed
2,048 bits/cycle (`131,072/64`), reserve **7,680 bits/instance** (120/cycle),
minimum padded `T=64` cycles. c7 remains historical probe layout only; old
c6/RV64I precompiles and compatibility branches remain retired. Execute
**F-26.8** first to migrate production defaults/fixtures; do not treat the
completed F-26.1–3 c7 snapshots as current production layout.

**Owner ruling 2026-12-21(f) — ≤128 target withdrawn; F-26.4 closed:** the owner
withdrew the ≤128-slot (goal 64–80) multiply target after the measured c6 result
and accepted the production counts (`mul` 93, `mulw` 29, high `174/177/180`).
F-26.4 is closed (no further optimization required); no width/field/column/layout
change was made. F-26.5 `mulpair` and F-26.10 `divrempair` remain the fused-pair
path; no retired `mul64`/`divrem64` compatibility path is restored.

**Ruling summary (do not weaken):**
- Runtime ISA target is **RV64IM** — all 13 RV64M ops (`mul/mulh/mulhsu/mulhu/div/divu/rem/remu`
  plus `mulw/divw/divuw/remw/remuw`). RISC-V fixes instruction semantics; the
  circuit is ours. Every M instruction expands to a multi-row macro; latency is
  not architecturally fixed.
- **Multiply target:** one 64×64→128 product within **≤128 trace slots** (design
  goal **64–80 slots**), using the 120-bit/cycle reserve and **no per-cycle
  width widening**. Macros may cross the 64-slot c6 SIMD-instance boundary;
  one-instance containment is not required. Current narrow macro counts:
  `mul`93, `mulw`29, `mulhu`174, `mulhsu`177, `mulh`180; high ops still miss
  ≤128. 64–80 is a design goal, not a built result.
- **Terms:** a **cycle** (slot) is one VM step and its record is a **slot
  record** (avoid “row”); a **SIMD instance** is `2^c` consecutive cycles packed
  into one `NW`-bit witness vector; an **R1CS constraint row** is one equation.
  `c = log2(cycles/instance)` (c5=32, c6=64, c7=128 cycles). `W = NW / 2^c` is
  committed bits/cycle; `T` is padded total trace cycles. See
  `spec/notes/rv64im-c7.md` "Terminology" (historical note; c6 is current).
- **New structure only — no legacy accommodation.** The old c6/RV64I
  `mul64`/`divrem64` 230/779-row precompile structure and the 230-row macro
  are retired for the RV64IM target. Sharing the numeric c6 layout does not
  restore old c6 precompiles or compatibility branches. Old c6 artifacts
  remain historical pins under `backend.id="rv64i"`; new RV64IM images use
  `backend.id="rv64im"`.
- **Approved accelerator:** build a new fused lo/hi multiply-pair precompile
  ("glue mul") and optionally a fused div/rem pair so 128-bit operations do
  not run the multiply/divide macro twice. It is a new image-pinned entry with
  its own ABI/name; do not reuse the retired `mul64`/`divrem64` structures as a
  compatibility requirement.

**Non-claims until measured:** 64–80 slots is not achieved; F-26.8 c6
production layout/fixtures are complete (see `spec/notes/rv64im-c6.md`); c6
production A=24 image-scale proof/RSS is pending F-26.6; the optimized macro is
not built; no memory-neutral claim beyond raw committed-bit arithmetic.

Acceptance gates (each slice independently reviewable; one commit + tests
unless noted):

- [x] **F-26.8 — migrate RV64IM production layout c7→c6 (DONE; 2026-12-20(g)).**
  Make c6 the production default and refresh all layout-dependent fixtures/tests
  before any further F-26.4+ work; probe-only c5/c6/c7 wide features stay
  feature-gated and must keep working.
  - **Constants/defaults:** set `om-circuit::Params::default.log_cycles=6`,
    `om-protocol::keygen::LOG_CYCLES=6`, `om-format::LOG_CYCLES=6`; update all
    non-feature cfg branches from7→6. Preserve P-09/P-10 feature branches
    (`p09_w8192` c5, `p09_w4096`/`p10_w4096_direct` c6) and do not add old
    c6/RV64I compatibility branches. Verify `c6` production default has FIELDS=41
    (41 normal fields, no probe `pw_wide`), and P-09/P-10 feature builds still
    compile/test.
  - **Exact layout arithmetic:** 64 cycles/instance, NW=131,072, ordinary1,920
    + reserve120 =2,040/cycle (`2,040×64=130,560`) + 512 state =131,072 used,
    **0 spare/instance**; committed bits/cycle 2,048; reserve7,680/instance;
    min padded T=64 (2^6). Update layout assertions/stats/range checks to these
    exact values.
  - **Fixture/reference/test sweep:** grep all `log_cycles`/`LOG_CYCLES`,
    hardcoded minT=128, NW262,144/used261,632/spare512, cycles128 assumptions
    in backend crates/tests/examples/generators and reference vectors. Regenerate
    `backend/reference/vectors/10-cpu/cpu.json` and
    `backend/reference/vectors/11-12/fib_ligerito_test.json` with c6 generators;
    keep old c7 values only in historical notes/reports. Update verifier wasm
    deterministic build / F-08 fixtures if layout-dependent (do not silently
    change production image pins; new image keys remain F-26.6).
  - **Verification:** c6 layout/test proof smoke verifies; focused
    om-circuit/format/protocol/prover/verifier/sdk/CLI suites and deterministic
    verifier/F-08 checks green; existing P-09/P-10 feature tests still pass;
    default build has no P-09/P-10 fields/constraints. Record measured default
    c6 stats and proof smoke metrics in `spec/notes/rv64im-c6.md`.
  - **Deliverable:** one clear commit (plus evidence note); do not create new
    A24 image/artifact pins yet (F-26.6), do not change backend.id/version/wire
    format, do not reintroduce retired c6 precompiles. Mark F-26.8 done in this
    brief and TASKS/PLAN; report remaining c7 historical references.

- [x] **F-26.1 — c=7 layout + fixtures (DONE historical; superseded by F-26.8 c6 migration; layout only — no M opcode semantics yet).** Make the clean c7 layout real; nothing from c6 is carried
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
- [x] **F-26.2 — RV64IM ISA/toolchain identity + decoder (DONE; no M semantics in
  the VM yet).** Make the machine accept and emit the full **RV64M** instruction
  set. This is all 13 RV64M ops, not just eight: `mul`, `mulh`, `mulhsu`,
  `mulhu`, `div`, `divu`, `rem`, `remu`, plus `mulw`, `divw`, `divuw`, `remw`,
  `remuw` (RV64-only W forms). Keep RV64I; no A/F/D/C.
  - **Decoder/reference:** `om-isa/riscv.rs` add `Op` variants and decode
    `opcode=0x33`, `funct7=0000001` (`funct3` 000…111) and `opcode=0x3B`,
    `funct7=0000001` (`funct3` 000/100/101/110/111); every other funct3/funct7
    stays `Illegal`. Add `name()` and reference interpreter semantics in the
    same file (or a helper) for all 13, including signed high halves and W
    32-bit sign-extension. Decode/round-trip/negative tests (illegal encodings
    still reject).
  - **Toolchain/targets:** build/compile target becomes `rv64im`:
    `compiler/crates/zkvm-bridge` mapping/emitter accepts M mnemonics;
    `compiler/crates/zkvm-bridge/mapping.toml` maps `i32.mul` → `mulw`,
    `i32.div_s/div_u/rem_s/rem_u` → `divw/divuw/remw/remuw`,
    `i64.mul` → `mul`, `i64.div_s/div_u/rem_s/rem_u` → `div/divu/rem/remu`
    with the existing ABI masking/sign-extension rules preserved; update the
    totality/emitter tests and expected assembly goldens. Toolchain flags/target
    configs: change the runtime custom target to M (features metadata `+m`) and
    build scripts to `-march=rv64im` where the RV64IM image is built.
  - **Identity:** new manifest `backend.id = "rv64im"` with its own version;
    registry/backend/receipt checks use the new id for new images. Do not add
    dual `rv64i`/c6 compatibility paths; old c6 ids/fixtures are historical, not
    an acceptance requirement for the new backend.
  - **Acceptance:** decoder/reference tests + mapping/emitter tests pass; no
    end-to-end execution is required until F-26.3 macro rows exist. No old
    ECALL precompile selectors in new mappings; do not touch F-26.1 layout math.
- [x] **F-26.3 — M macro expansion baseline (DONE; functional semantics).** Implement
  all 13 M instructions as new c7 multi-row macros writing exactly one
  architectural `rd` per instruction; build the functional baseline before
  optimizing. The retired 230-row `mul64`/779-row `divrem64` precompile
  structures are reference notes only, not compatibility targets.
  - **Multiply family (`mul/mulh/mulhsu/mulhu/mulw`):** compute the 64×64→128
    product core; write `lo` (mul), unsigned high (mulhu), signed×signed high
    (mulh), signed×unsigned high (mulhsu, rs1 signed) with exact correction;
    `mulw` writes `sext32(low32)` of the product. No trap for multiply.
  - **Divide/remainder family (`div/divu/rem/remu/divw/divuw/remw/remuw`):**
    match RISC-V M v2.0 exactly: truncate toward zero, quot/rem sign rules,
    divide-by-zero returns all-ones quotient and dividend remainder, signed
    `MIN_INT / -1` returns `MIN_INT` quotient and 0 remainder; W forms operate on
    low 32 bits and sign-extend the 32-bit result. Only `div/rem` family may be
    longer than multiply; record every row count.
  - **Microcode/KATs:** emit through the normal `expand` path (not old ECALL
    selectors), use virtual registers/temp rows as needed, preserve
    architectural registers except `rd`; add exhaustive edge KATs plus seeded
    random differential vs Rust `u64/u128/i64/i128` reference for every op and
    both halves; corrupted-witness rejection tests and a tiny proof smoke.
    Measure rows per op via VM/KAT (no prover needed for counts).
  - **Acceptance:** all 13 semantics KATs green, `om-circuit::check` accepts
    honest witness/rejects corrupt, tiny proof smoke verifies; record baseline
    row counts. Do not claim 64–80 yet; do not retain old `mul64` macro path.
- [x] **F-26.4 — row-level multiply optimization — CLOSED: target withdrawn by owner ruling 2026-12-21(f); production c6 counts accepted.**
  **Close note (2026-12-21(f)):** owner withdrew the ≤128-slot/64–80 multiply target after the measured c6 result; `mul`93, `mulw`29, `mulhu`174, `mulhsu`177, `mulh`180 trace slots stand as the production counts (no width/field/column/layout change). F-26.5/F-26.10 fused pair accelerators remain the pair path; no further F-26.4 work required.
  **Layout update 2026-12-20(g):** production default is c6@2,048; target is ≤128 trace slots (goal64–80) across 64-slot instances, no one-instance containment and no width widening. Current c6 macro counts remain mul93/mulw29/high174–180; P-09/P-10 wide experiments (c6@4096 DIAG8/P10, c5@8192) are probe evidence only, not production. Do not resume F-26.4 until F-26.8 lands and owner confirms the multiplier target for c6.
  **Owner-authorized width probe DONE:** `spec/notes/p07-width-layout-probe.md` — `WIDTH_LOSES`; do not adopt W=4,096; width costs 17–24% proof bytes / 17–35% RSS at fixed T, wide prototype is 77–83 high-multiply rows (not ≤2) and added gadget rows worsen it. F-26.4 stays stopped pending owner ruling on its round-2 blocker; no width expansion.
  **Round 1 result (3389a7d) — accepted partial:** low schedules meet ≤128
  (`mul` 93, `mulw` 31 vs 203 baseline; `mulw` should be **29** after fixing the
  extraction bound below). High paths improved but still miss: `mulhu` 174,
  `mulhsu` 177, `mulh` 180; current high floor is 14 extraction + 64 `pmul8`
  tiles + 49 adds =127 rows before any combine. The 46-row optimized combine
  is not the main problem; do not spend round 2 only shaving it.
  - **Cleanup first:** `expand_mul_diagonals` extracts `1..=n.min(7)` bytes; for
    `mulw` `n=4` this extracts unused byte 4 in both operands → two wasted rows
    (31→29). Bound extraction to `1..=(n-1).min(7)` (for n=8 still 1..7) and
    update row-count evidence/KAT expectation; keep correctness for `mulw`.
  - **High target:** all high half ops `mulhu`/`mulhsu`/`mulh` must be ≤128
    (leave sign-correction headroom: core `mulhu` ≤122 if 3/6 sign rows cannot
    be fused). Existing row-interface evidence says simple carry/combine tweaks
    cannot; round 2 must test an actual different schedule, record exact row
    and pw-witness tables, and not merely assert impossibility.
  - **Required design candidates (time-boxed, measure prototypes):**
    1. **Fused product+accumulate / fewer add rows:** cut the 49 accumulation
       adds. Investigate using existing ordinary ALU/adder fields gated on a new
       pmul8 row flag (no added columns/fields), packing accumulator into spare
       high bits of an operand register (operands only use low 8, leaving 56), or
       another legal second-source mechanism. Count every carry witness and keep
       per-row new pw ≤120; if a third register read or >120 new bits is truly
       required, stop and report the exact interface request for owner ruling.
    2. **Extraction elimination:** avoid 14 `srli` byte-extract rows (e.g. new
       lane-select pmul8 row using existing `rf` free bits/unused flags, or packed
       byte operands), with constraints costing no added columns; even if it
       alone does not hit 128, combine savings with another candidate.
    3. **Smaller/packed tiles or real Karatsuba/Toom schedule:** test whether
       packing multiple smaller tiles (e.g. 4×4 tile witness ~28 bits, 4 tiles
       ≤120) or a width-correct Karatsuba/Toom tree reduces the 64-tile/49-add
       cost under the row interface. Produce a concrete schedule table/prototype
       or a bounded blocker; do not repeat the unsupported assertion.
    4. **Other low-path savings:** `mul` 93 is near the floor with 8×8 tiles
       (36 tiles +28 adds+14 extract+14 combine+1); only lane-select/packed
       tiles can reduce it further. Optimize only if shared with high path.
  - **Deliver/acceptance:** implement best valid schedule(s); preserve F-26.3
    KATs/all-13 edge semantics and corrupted-witness/proof smoke; measure row
    counts and per-row pw usage. Success = `mul`, `mulw`, `mulhu`, `mulhsu`,
    `mulh` all ≤128 (goal 64–80; if only `mulhu`≤128 and signed high >128 due
    to sign rows, report exact numbers for owner ruling, do not silently redefine
    target). If no candidate reaches target after the prototype/bounded search,
    report measured best + blockers; do not widen layout (c8), add columns, or
    retain old macro purely to hide a miss.
  - **After success:** workload row-count/T measurements at small comparable T
    (no A=24 T=2^23 locally), update `spec/notes/rv64im-c7.md`, then unblock
    F-26.5. No old `mul64` compatibility retained; F-26.5 is separate.
- [x] **F-26.5 — new fused-pair precompile (`mulpair`, originally "glue mul") + compiler lowering (DONE 2026-12-20; renamed in F-26.9; evidence `spec/notes/f26.5-glue-mul.md`).**
  **Done summary:** spec §3.6 ABI entry `mulpair` (originally `glue_mul`) with fresh selectors
  `a7=7` unsigned×unsigned, `a7=8` signed×unsigned, `a7=9` signed×signed;
  `a0=x,a1=y -> a0=lo64,a1=high64`; `a2–a6` and original `a7` preserved;
  unknown/retired/reserved selectors trap; fused div/rem explicitly deferred.
  Implementation reuses existing rows only: 194 static ECALL ROM rows / 192
  executed trace slots (5 dispatch + 173 full-product core + 12 branchless
  sign-correction + 2 copy rows), no new fields/columns/layout/width. Reference
  oracle `riscv::mulpair` matches all three modes. Compiler peephole
  `peephole_mulpair` rewrites only exact hazard-free canonical
  `mul t,a0,a1; mulh{u,su,h} a1,a0,a1; mv a0,t` triples, preserving original
  `a7`/temporary; everything else remains baseline M ops. Manifest menu admits
  only `mulpair` on RV64IM (existing fixtures stay empty; historical RV64I
  manifests parse-only). KATs for every mode/edge/selector trap/preservation,
  corrupted-witness rejection, c6 default proof smoke, CPU/fib/F-08/verifier
  refresh, Node 20/20 and deterministic gate PASS. Measured mulpair 192 slots
  vs two M macros 267/270/273 (−75/−78/−81); production small guest signed×signed
  T=256/95,830 B/1.57 s/96,816 KiB vs T=512/119,510 B/1.55 s/108,804 KiB. No
  guest cycle meter/cost table, no new A24 image pin, no backend.id/wire change.
  Define and build the approved fresh accelerator so 128-bit/signed-high pairs
  do not execute the multiply macro twice. Old `mul64`/`divrem64` names/ABIs
  are retired and not reused as compatibility layers.
  - **ABI first:** add a short spec subsection fixing the new closed menu entry
    name, selector(s), operand/result registers, signed modes and whether div/rem
    is included. Choose a fresh selector allocation avoiding `a7=0` (HALT) and
    the Tier-2 reserved `a7=3/4/5`; do not reuse the retired `mul64`/`divrem64`
    ABI. Image-pinned manifest `precompiles` lists only the new accepted entry
    (or empty until accepted). Define exact semantics for `lo,hi` (including
    signed high corrections or a mode argument) and optional `q,r`.
  - **Implementation:** implement the new precompile macro/entry returning both
    results in the defined registers in one call/macro; compiler lowering (or a
    tightly-tested peephole on matching `mul`+`mulh*`/div+rem pairs) must emit it
    only when semantics match; ordinary M instructions remain valid without it.
    No double-write/alias/partial-result hazards when `rd` equals an operand.
  - **Tests/evidence:** KATs for every supported mode and edge, selector/unknown
    -selector traps, no-change to unrelated registers, proof smoke, measured
    row/cost versus two separate M macros. No guest cycle meter is introduced;
    cost is public padded `T` (2026-12-20(e), F-27). Old names absent from the
    new manifest and active code.
- [x] **F-26.6 — RV64IM/c6 runtime + softfloat integration and new image.** **DONE 2026-12-21** (`spec/notes/f26.6-rv64im-image.md`): M `mul`/`mulhu`/`divu`/`remu` softint/softfloat paths, refreshed softfloat hash, rebuilt `images/js-v1` (`rv64im` 0.2.0, A=24, `["mulpair","divrempair"]`, `image_id=f7bd2387…e0ce`, `artifact_hash=fcd900df…c0dd`) and `images/js-v1-a20` (`image_id=c0fc137c…ad53`), V-01 fixtures/evidence refreshed; real A=24 hello proof T=8192/250,910 B/9.279 s/2,161,512 KiB and heavy JS text+mul/div proof T=1,048,576/570,758 B/63.28 s/2,937,916 KiB verify OK, output matches Node; F-07 100/100, V-03 39/39+77/81, V-04a 2,416/V-04b 14,968, V-05a/V-05b PASS; F-26.4 stays parked; no layout/wire/`backend.id` change.
  Rebuild the product runtime cleanly on the new structure (no c6 branches).
  - **Codegen/runtime:** replace soft-int helpers (`__muldi3`, `mul128`,
    `__udivdi3`, `__umoddi3`, etc.) and softfloat's multiply/divide paths with M
    instructions (or the new F-26.5 precompile where appropriate), e.g. rewrite
    `mul128` using `mul`/`mulhu` or the fused entry; build `images/js-v1` and
    `runtime-abi` with `-march=rv64im` / target features `+m`; make sure mapping
    and linker don't pull hand-written RV64I multiply/divide loops for normal
    arithmetic. Do not update/create a guest cycle-cost table or `max_cycles`
    (removed by 2026-12-20(e); see F-27); cost is measured from real trace rows/T.
  - **Image/manifest:** new c6/RV64IM manifest with `backend.id="rv64im"`,
    new version, new precompile menu only (legacy c6 names gone), new ELF/vk/
    image_id/artifact packaging; package scripts/build docs updated. Old c6
    artifacts are historical only; do not add compatibility branches.
  - **Gates:** F-07 strict vector runner 100/100 (F-27 removed the two retired limit vectors), runtime integration,
    section-4.3 execution/limits, negative/fuzz/release gates; proof smoke on the
    new image; record real A=24 proof evidence (or a named host-memory blocker
    with exact command/size and no fabricated success). Coordinate with F-27:
    no guest `cycle_cost`/`zkrt_op` meter or `step_limit`/`max_cycles` fields.
    Registry tests exercise the new `rv64im` image cleanly; no old
    `mul64`/`divrem64` active selector.
  - **Acceptance:** new image runs real workload paths, all gates pass, real
    proof evidence/blocker recorded. Record a JS-level heavy workload (text-heavy
    and integer multiply/divide loop) through full JS→Wasm→RV64IM compile, prove
    and verify on the new image, complementing the C layout probes (same guest/
    input provenance; note T, proof bytes, wall/RSS). Do not alter layout
    arithmetic or claim 64–80 unless F-26.4 measured it.

- [x] **F-26.11 — move probe-only P-09/P-10 code out of production crates (owner direction 2026-12-20; before F-26.7 close).** **DONE 2026-12-21** (`spec/notes/f26.11-probe-extraction.md`): removed all four probe features/cfg sites and probe fields/gadgets/tests/`p09_stats` from production; archived patch/copies/reproduction notes in `probes/f26.11-p09-p10-circuit/` (base `e5bc3f9`); default c6 FIELDS=41/NW131,072/used131,072/spare0/reserve7,680/rho15/s1_rows25,538 unchanged; backend workspace tests green; P-07–P-10 evidence/results untouched.
  Extract probe-only features and code from production crates into `probes/` (separate non-production crate or archived patch/source tree with reproduction notes):
  - remove feature flags `p09_w8192`, `p09_w8192_full`, `p09_w4096`, `p10_w4096_direct` from production Cargo manifests (om-isa, om-format, om-circuit, om-protocol, om-prover, om-sdk, om-verifier, om) and all ~94 cfg sites;
  - move probe-only witness fields/helpers (`pw_x2048`/`pw_x4096` etc.), probe opcodes/instruction variants, probe circuit gadgets/constraints, probe tests (`p09_probe*`, `p10_probe`, feature-gated blocks in tests/circuit.rs) and probe-only examples (`p09_stats` if not kept as a neutral layout-stats tool) out of production code;
  - production crates must compile/test with no probe feature symbols and default `FIELDS=41`, c6 layout unchanged (NW=131,072, used=131,072, 0 spare, rho=15, s1_rows=25,538);
  - preserve P-07–P-10 reports/results as historical evidence; archived probe code must be reproducible (document exact patch/commit/base and commands) but must not be compiled into production builds; do not delete probe results or rewrite evidence;
  - keep the existing P-09/P-10 evidence claims as historical; update TASKS/PLAN and note in `spec/notes/`.

- [x] **F-26.7 — evidence + close.** **DONE 2026-12-21** — `spec/notes/rv64im-c6.md` finalized as the single F-26 close record (F-26.8 c6 layout note merged): c6 layout arithmetic, all-13 M KAT matrix/row costs with ≤128 unmet/parked F-26.4, `mulpair`/`divrempair` ABIs/costs/peepholes, F-27 receipt-v2/no-guest-meter/host-(A,T) state, new A24 image `f7bd2387…`/artifact `fcd900df…`/payload 13,608 B/`["mulpair","divrempair"]`, low-A `c0fc137c…`, real A24 hello T8192/250,910 B/9.279 s/2,161,512 KiB, heavy JS T1,048,576/570,758 B/63.28 s/2,937,916 KiB, final gates (vectors 100/100, V-03 39/39+77/81+4 skips, V-04a 2,416/V-04b 14,968, V-05a/b PASS, Node/browser 20/20, deterministic verifier 756,056 B sha256 `d0167e75…`), no active probe/legacy names; TASKS/PLAN F-26 ticked DONE; F-28/F-29 not started. Finalize `spec/notes/rv64im-c6.md`
  (currently the F-26.8 c6 layout note) with the full close evidence: c6
  ruling/layout arithmetic, M instruction KAT matrix, actual multiply/divide
  row counts and proof costs, `mulpair`/`divrempair` ABIs/costs and compiler
  lowering, receipt-v2/F-27 state (no guest meter; host `(A,T)` admission),
  new RV64IM image id/artifact hashes, JS heavy-workload result, and every gate
  result (strict vectors 100/100, V-03/V-04/V-05, F-08, Node/browser,
  deterministic verifier). Confirm no legacy precompile names or probe
  features remain active in new manifests/code (historical notes/changelog
  only). Tick F-26 in `TASKS.md`/`tasks/PLAN.md` only when all gates pass;
  explicitly report any unmet target instead of narrowing acceptance silently.


  **F-26.7 close summary:** `spec/notes/rv64im-c6.md` is the full F-26 close evidence (status CLOSED; F-26.4 target withdrawn by owner 2026-12-21(f), production counts accepted); production code/new manifests confirmed free of active legacy/probe symbols; F-26 ticked DONE in `TASKS.md`/`tasks/PLAN.md`; final docs-only close commit reran release gate PASS (mandatory 10/10).

- [x] **F-26.9 — legacy precompile cleanup + `mulpair` rename (DONE 2026-12-20; evidence `spec/notes/f26.9-f26.10-pairs.md`).**
  **Done summary:** active `glue_mul` → `mulpair` everywhere in spec §3.6, om-isa
  oracle/expander, manifest/registry (`KNOWN_PRECOMPILES` now `mulpair`+`divrempair`),
  zkvm-bridge peephole (`peephole_mulpair`), tests/comments; selectors a7=7/8/9, ABI
  and 192-slot behavior unchanged; historical F-26.5 note keeps old name with rename
  note. Removed runtime aliases (`mul64_soft`/`mul64_precompile`/`divrem64_soft`/
  `divrem64_precompile`), stale runtime cycle-cost comments/lists, old `om-isa`/circuit
  `pmul`/`pmul_hi` rf fields/comments (bits 48/49 left unassigned; no layout/wire
  change), and retired-selector test strings; historical RV64I manifests remain
  parse-only and historical receipts/verifier behavior unchanged. No new ABI/selectors,
  layout/wire/backend.id change, or compatibility path.
  Rename the F-26.5 entry `glue_mul` → `mulpair` (selectors a7=7/8/9, ABI and 192-slot
  behavior unchanged) in spec §3.6, om-isa, manifest/registry, zkvm-bridge peephole
  names, tests and fixtures; historical evidence note may retain the old name with a
  rename note. Remove remaining retired `mul64`/`divrem64` active code and names outside
  historical pinned-image data/parsing: `zkvm-runtime` soft/precompile aliases
  (`mul64_soft`, `mul64_precompile`, `divrem64_soft`, `divrem64_precompile`),
  old cycle-cost comments/lists, stale `om-isa` `rf` precompile comments/flags,
  and active tests that exercise retired selectors. Keep historical RV64I
  pinned manifests parse-only, historical receipts verifying, and historical
  artifacts/intact pins unchanged. No new selector/ABI, no layout/wire/
  `backend.id` change, no compatibility path reintroduced.
- [x] **F-26.10 — fused div/rem precompile + lowering (DONE 2026-12-20; evidence `spec/notes/f26.9-f26.10-pairs.md`).**
  **Done summary:** spec §3.6 ABI entry `divrempair` selectors a7=10 unsigned64,
  11 signed64, 12 unsignedW, 13 signedW; `a0=x,a1=y -> a0=q,a1=r` matching RV64M
  edge semantics (divide-by-zero q=allones/r=dividend, signed INT_MIN/-1 q=INT_MIN/r=0,
  W sign-extended); a2–a6 and original a7 preserved; other selectors trap. One shared
  divider core on existing rows only: 840 executed trace slots (7 dispatch + 40
  branchless operand prep + 769 shared restoring core + 8 sign/zero correction + 10
  W-select/copies; combined inline ECALL expansion 1029 static rows), within 120-bit/
  cycle reserve, no new fields/columns/layout/width. Reference `riscv::divrempair`;
  `zkvm-bridge` adds `peephole_divrempair`/`peephole_pairs` for only exact hazard-free
  canonical matching div+rem / divw+remw etc triples, preserving a7/temp; everything
  else baseline. Manifest admits `mulpair` + `divrempair` on RV64IM (historical RV64I
  parse-only). KATs all modes/edges/traps/preservation, circuit corruption rejection,
  c6 proof smoke, measured 840 slots vs two-M 1544/1568/1548/1572 (saves 704–732);
  production signed64 guest T1024/146,774 B/1.98 s/130,240 KiB vs T2048/193,702 B/
  2.25 s/159,124 KiB. Refreshed fib vector (T64/18,638 B/ell17/components37; model
  14,182, Mosaic claims 73), F-08 fixtures (ok T256/95,158 B/190,999 receipt;
  internal_fault T1024/148,598 B/297,891), verifier wasm 756,915 B sha256
  `4c4acb7dcf854f8959f8ea79d5f58383bc4bace4dc908daaeecf125100dbf445`; Node/browser
  20/20, dep-check/scan and deterministic gate PASS. No retired divrem64 name/ABI, no
  new A24 image pin, no guest cycle meter/cost table; F-26.4 stays parked and F-26.6
  next.
  Fresh fused q+r entry named `divrempair` (owner ruling 2026-12-20(j)) with fresh selectors (not retired a7=1/2; avoid a7=0/3/4/5/6/7/8/9):
  operands `a0=x`, `a1=y`, results `a0=q`, `a1=r`, preserving unrelated regs.
  Modes cover unsigned 64 (`divu`+`remu`), signed 64 (`div`+`rem`), unsigned W
  (`divuw`+`remuw`), signed W (`divw`+`remw`), matching RV64M edge semantics
  (divide-by-zero: q=all ones, r=dividend; signed overflow INT_MIN/-1:
  q=INT_MIN, r=0; W sign-extension). Share one divider core on existing rows
  only (≤120 pw/cycle reserve, no width/columns/layout change); add reference
  oracle + branchless hazard-free lowering peephole for canonical matching
  `div`+`rem` (and W) pairs; KATs for all modes/edges/selector traps,
  corrupted-witness rejection, proof smoke, measured trace slots/cost vs two M
  macros. Manifest lists only accepted entries; no retired `divrem64` name/ABI
  reused; no guest cycle meter/cost table (cost is public padded `T`, F-27).
  Do not pin a new A24 image here; coordinate the new image/F-26.6 manifest.
