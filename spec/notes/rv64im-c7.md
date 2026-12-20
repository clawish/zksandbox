# F-26 evidence — c=7 layout, RV64IM identity and M macro baseline

**Historical notice (2026-12-20(g)):** The owner ruling changed production layout to **c6@2,048** (64 cycles/instance, NW=131,072, 7,680-bit reserve, 0 spare) after P-07–P-10 evidence (`spec/notes/layout-instance-comparison.md`). This c7 note remains historical evidence for the earlier F-26.1–F-26.3 layout work and P-09/P-10 probe features; production rollout is F-26.8.

Evidence for `tasks/feature/F-26-tasks.md` F-26.1, F-26.2 and F-26.3 and
`spec/zksandbox.md` §3.6 / changelog 2026-12-20(c)/(d). No 64–80-row multiply
claim is made yet (that is F-26.4); no legacy c6 precompile path is retained.
The old c6 constants are replaced cleanly with c7; no dual-layout or c6
compatibility branch is carried.

## Terminology (c, W, NW, T)

- A **cycle** (slot) is one VM execution step; its per-cycle record is a
  **trace row** (macro cost is counted in these cycles/trace rows).
- A **SIMD instance** is `2^c` consecutive cycles packed into one `NW`-bit
  witness vector — one row of the `W` matrix. One instance is not one cycle:
  c5 = 32 cycles, c6 = 64 cycles, c7 = 128 cycles.
- An **R1CS constraint row** is one equation in `s1`/`s2`; there are many per
  cycle. It is not a trace row and not a SIMD instance.
- `c` is **log2(cycles per SIMD instance)**, not total run cycles and not
  width. Name capacity in cycles: c6 is **64 cycles/instance**, c7 is **128
  cycles/instance** (not "64 rows").
- `NW` is the committed bits (columns) per instance; `W = NW / 2^c` is committed
  bits per cycle. Name a layout by `(c, W)`: c7 at W=2,048 is `NW=262,144`;
  doubling per-cycle width at c7 (W=4,096) gives `NW=524,288`.
- Holding `NW` fixed and doubling `W` halves cycles per instance: the old c6
  box (`NW=131,072`) at W=4,096 is `c=5` (32 cycles), not "c6 at 32 cycles".
- `T` is the public padded trace length in cycles (`T >= 2^c`). Witness cost
  scales with `T x W`, independent of the layout label.

## Layout arithmetic (c=7)

- `om-circuit::Params::default().log_cycles = 7` (128 cycles/instance),
  `om-protocol::keygen::LOG_CYCLES = 7`, `om-format::LOG_CYCLES = 7`.
- Per-cycle fields: ordinary fields **1,920** + `pw64/pw32/pw16/pw8` reserve
  **120** = **2,040**; fixed `S_in`/`S_out` state **512** bits/instance.
- `2,040 × 128 + 512 = 261,632` used bits; `NW = 262,144` bits (32 KiB);
  **spare = 512 bits/instance (4 bits/cycle)**.
- Committed bits/cycle: `262,144 / 128 = 2,048` (reserve 120 bits/cycle =
  15,360 bits/instance; `pw` field definitions unchanged).
- Minimum padded trace `T ≥ 2^7 = 128` cycles; `Derived::instance` rejects
  smaller/non-power-of-two T. `om-prover` padding uses
  `run_padded_with_min(max_cycles, cpu_params.cycles())` with 128 for c7.
- Asserted by `om-circuit/tests/circuit.rs::c7_layout_arithmetic` (and
  `stats_counts`), `om-circuit/tests/vectors.rs`, `om-format`/`om-protocol`/
  `om-prover` tests. Fixture stats (`backend/reference/vectors/10-cpu/cpu.json`):
  `cycles_per_instance=128`, `NW=262144`, `used_bits=261632`,
  `direct_bits_per_cycle=1228`, `virtual_bits_per_cycle=812`,
  `direct_bits_per_instance_state=512`.

## Fixtures and proof smoke

- Regenerated in place for c7: `backend/reference/vectors/10-cpu/cpu.json`
  (`cycles=128`, `NW=262144`, c7 layout/witness rows) and
  `backend/reference/vectors/11-12/fib_ligerito_test.json`
  (`T=128`, proof 21,726 B, `ell=18`, components 39 at F-26.1; F-26.3
  regenerated this vector to **20,990 B**, `ell=18`, components **36** after
  the clean M-macro/ECALL expansion).
  Generators `om-circuit/examples/regen_cpu_vector.rs` and
  `om-prover/examples/regen_fib_vector.rs` now emit c7; old c6 numbers remain
  historical in notes only.
- c7 proof smoke: the fib Ligerito test-profile vector proves and verifies
  byte-for-byte (`om-prover/tests/vectors.rs`, `om-verifier/tests/vectors.rs`),
  `om-verifier/tests/protocol.rs::c7_layout_and_proof_smoke` checks keygen
  c7/`T=128`/single 128-cycle instance verifies, SDK/CLI c7 keygen→prove→verify
  roundtrips pass (`instance.t=128`), and the fixture guest proof below is a
  real `provable-120` c7 proof.
- `verifier.wasm` was rebuilt for the c7 `om-format/om-verifier` closure:
  sha256 `ab7eed2b58cf7c8124dc563956c36aa6d3f4baaada98c32707bdd0112843b320`
  (724,215 B; sha384
  `0a197bf9a89f84f696ff9896ee8bc73384ed7986067d9b67a8c3fa6b9acc9f84d4a766321327340c5096ec39d85cdb73`).
  F-08 fixtures `ok`/`internal_fault` were regenerated as c7 proofs
  (`ok` T=256 / 96,214 B; `internal_fault` T=1024 / 149,286 B); Node/browser
  F-08 harnesses pass 20/20 with the refreshed wasm.

## Measurement — c7 vs historical c6 (same guest/proof profile)

Historical c6 baseline was measured with the pre-change `om` binary (saved
before F-26.1) on the same `verifier/fixtures/ok` guest ELF and bound region
(`A=11,I=8,O=8`, `ligerito/provable-120/sha384`, T=256, 4 instances at
T/64):

| metric (T=256) | historical c6 | c7 | delta |
|---|---:|---:|---:|
| instances | 4 | **2** | −2 |
| proof bytes | 95,734 | **93,094** | −2,640 (−2.8%) |
| prover peak RSS (`time -v`) | 95,880 KiB (~93.6 MiB) | **169,080 KiB (~165.1 MiB)** | +73,200 KiB (+76.3%) |
| prove wall time | 1.60 s | **2.62 s** | +1.02 s (+63.8%) |
| committed bits/cycle | 2,048 | 2,048 | raw neutral |

(The historical c6 fib vector was T=64 / 18,734 B / ell 17; at F-26.1 c7 fib
was T=128 / 21,726 B / ell 18, now 20,990 B / ell 18 / components 36 after
F-26.3. Raw committed bits/cycle remains 2,048 and each c7 instance
has 512 spare bits, but **c7 is not memory-neutral end-to-end at this small T**:
peak RSS and wall increased materially while proof bytes shrank slightly. No
end-to-end memory-neutrality claim is made.)

## F-26.2 — RV64IM ISA/toolchain identity + decoder

- **Decoder/reference (`om-isa`):** all 13 RV64M ops are now first-class `Op`
  variants with names and M v2.0 reference semantics in `riscv::alu` (used by
  the plain `Machine` oracle): `mul/mulh/mulhsu/mulhu`, `div/divu/rem/remu`,
  and RV64-only W forms `mulw/divw/divuw/remw/remuw`. Decode accepts
  `opcode=0x33`/`funct7=1` for `funct3=000..111` and `opcode=0x3B`/`funct7=1`
  for `funct3=000,100,101,110,111`; reserved funct3/funct7 encodings stay
  `Illegal`. Edge semantics cover signed/unsigned high halves, divide-by-zero,
  signed `MIN/-1`, truncation toward zero, and W-result sign-extension.
- **Bridge mapping/emitter:** `mapping.toml` now maps `i32.mul`→`mulw`,
  `i32.div_s/div_u/rem_s/rem_u`→`divw/divuw/remw/remuw`, `i64.mul`→`mul`, and
  `i64.div_s/div_u/rem_s/rem_u`→`div/divu/rem/remu`; all retired c6 ECALL
  selectors are gone (validator rejects them). The generic/fast emitters emit
  those M instructions with existing i32 canonical masking/sign-extension and
  explicit Wasm divide-by-zero/signed-overflow traps preserved. No end-to-end
  M execution is claimed yet — VM macro rows are F-26.3; ELF execution legs in
  bridge differential tests were skipped at F-26.2 and re-enabled/passed in
  F-26.3.
- **Targets:** runtime custom targets (`images/*/runtime-abi/riscv64-none.json`)
  set LLVM features `+m`; active image/hello/fixture build scripts compile with
  `-march=rv64im`.
- **F-08 fixture refresh after identity:** `verifier/fixtures/ok/` and
  `internal_fault/` were regenerated with `backend.id="rv64im"`, version
  `0.2.0`, `precompiles:[]` (including artifact meta backend `rv64im`). Current
  c7 proofs at F-26.2 time were `ok` T=256 / **96,214 B** (receipt 193,111 B)
  and `internal_fault` T=1024 / **149,286 B** (receipt 299,267 B); F-26.3
  later rebuilt the closure/fixtures after clean ECALL/M expansion (current
  numbers above). `verifier.wasm` was unchanged from F-26.1 at F-26.2
  (`ab7eed2b…b320`), and Node/browser F-08 harnesses pass 20/20.
- **Identity:** `zkvm-backend::BACKEND_ID="rv64im"` /
  `BACKEND_VERSION="0.2.0"`; current image build scripts emit manifest
  `backend.id="rv64im"`, version `0.2.0`, `precompiles: []` (no legacy c6
  precompile entries). `zkvm-registry` accepts the new id for new images while
  retaining `rv64i` only for historical pinned 0.1.0 manifests; old c6
  manifests/artifacts remain historical pins, not rebuilt by F-26.2.
- **Tests run:** `om-isa` 24/24 (incl. new 13-op decode/roundtrip/illegal and
  exhaustive edge semantics tests), `zkvm-bridge` all suites (mapping totality,
  emitter goldens/width rules, differential compile), `zkvm-backend` boundary
  identity test, `zkvm-registry` all suites (incl. rv64im manifest identity);
  backend `cargo check --workspace --tests` clean. F-26.1 layout arithmetic is
  untouched.

## F-26.3 — RV64M functional macro baseline

All 13 RV64M ops now expand through the normal `expand` path (no old ECALL
selector dispatch and no `mul64`/`divrem64` macro path). The only surviving
ECALL behavior is `a7 == 0` HALT; any nonzero selector traps.

- **Multiply family (`mul/mulh/mulhsu/mulhu/mulw`)** — new 8x8 `pmul8`-tile
  baseline: extract eight bytes of each operand (`A_i`/`B_j`), compute the 64
  byte-tile products over the existing 120-bit/cycle pw reserve, sum the 15
  byte-convolution diagonals, then carry-normalize into low/high 64-bit halves.
  Signed-high corrections use sign masks (`mulh`: subtract `s_a*b + s_b*a`;
  `mulhsu`: subtract `s_a*b`; `mulhu`: high directly; `mul`: low directly;
  `mulw`: `ADDIW` sign-extension of low32). `rd` is written once; `rd == 0`
  follows the one-row NOP convention.
- **Divide/remainder family (`div/divu/rem/remu/divw/divuw/remw/remuw`)** —
  branchless 64-iteration restoring unsigned core (`q = a`, `r = 0`, per-bit
  shift/compare/subtract/mask), wrapped with abs/sign correction for signed
  forms, zero-extension/sign-extension for W forms, and branchless `b == 0`
  quotient override (remainder already returns dividend). RISC-V M v2.0 edge
  cases match the reference oracle: truncation toward zero, `MIN/-1`, and
  divide-by-zero.
- **Measured baseline row counts (via `expand`/VM KATs; no F-26.4 claim):**

| op | rows | op | rows |
|---|---:|---|---:|
| `mul` | 203 | `mulhu` | 203 |
| `mulh` | 209 | `mulhsu` | 206 |
| `mulw` | 203 | `div`/`rem` | 784 |
| `divu`/`remu` | 772 | `divw`/`remw` | 786 |
| `divuw`/`remuw` | 774 | | |

  Multiply baseline is **>128 rows**; the F-26.4 ≤128 (goal 64–80) target is
  not claimed.
- **KATs / circuit / proof:** `om-isa` lib KATs cover all 13 ops over an edge ×
  edge matrix plus seeded random values, rd=0 and rd/rs aliasing, architectural
  input preservation, divide-by-zero/MIN/-1/W sign-extension, and ECALL
  a7=1/2/3 traps; `om-circuit/tests/circuit.rs::rv64m_macro_witness_honest_and_corruption_rejected`
  accepts the honest `mul`+`divu`+`remw` witness and rejects flipped `pw64/
  pw32/pw16/pw8`, `pmul8` `rdv`, and architectural `rdv` bits;
  `om-verifier/tests/protocol.rs::rv64m_macro_proof_smoke` proves/verifies a
  real c7 program executing `mul` + `divu`.
- **Real bridge ELF/WASM differential (review follow-up):** bridge execution
  legs are re-enabled now that M macros exist; a new differential program covers
  all 11 bridge M mappings (`i32.mul/div_s/div_u/rem_s/rem_u`,
  `i64.mul/div_s/div_u/rem_s/rem_u`) with wrap/sign/unsigned edge operands,
  compiles via `clang-20 -march=rv64im`, and matches Node Wasm output through
  `om run`. Existing `i64div`/`f64add`/memory ELF differential legs also run.
- **Fixtures refreshed after clean expansion:** CPU/fib vectors regenerated
  (`fib` T=128 / 20,990 B / ell 18 / components 36; om-format non-PCS size
  14,774 B); F-08 `ok`/`internal_fault` fixtures regenerated for the new
  `verifier.wasm` closure, Node/browser 20/20.

## F-26.4 — multiply row optimization (round 2; ≤128 still blocked)

Round 1 (`3389a7d`) delivered low-path gains; round 2 added the bounded
prototype/witness measurements below.

- **Cleanup applied:** `expand_mul_diagonals` now extracts bytes
  `1..=(n-1).min(7)`, removing two unused `mulw` shift rows. Measured best
  schedules (KAT row counts locked in `m_macro_tests`):
  - `mul` **93** (203 baseline) — 36 `pmul8` tiles + 28 add + 14 extract + 14 combine + 1 copy.
  - `mulw` **29** (203 baseline) — 10 tiles + 6 add + 6 extract + 6 combine + 1 `ADDIW`.
  - `mulhu` **174**, `mulhsu` **177**, `mulh` **180** (203/206/209 baseline):
    14 extraction + 64 `pmul8` tiles + 49 accumulation adds + 46 carry/high
    combine + 1/4/7 final rows. Per-row pw: each tile uses the existing 120-bit
    reserve (64 partial + 56 Dadda carries); all other rows are ordinary ALU
    rows using no new product pw bits. No columns/fields added.

### Round-2 candidate prototypes / bounded blockers

| Candidate | Measured prototype / row accounting | Verdict |
|---|---|---|
| **1. Fused product+accumulate** | Column-reduction prototype in `om-circuit/tests/circuit.rs::f264_round2_prototype_witness_counts`: an 8×8 Dadda product + 19-bit diagonal accumulator (max `8·255² = 520200 < 2^19`) needs **64 partial + 75 carry = 139 pw bits/row**, 19 over the 120-bit reserve. The row has only two 64-bit register reads; two tile bytes + accumulator need three sources. Gating the existing B1 `cin` carry chain on a new flag is not rank-1 (would require selector witness bits on top of the 120 used), and old B1 carries are already fixed to `v1+Bop`. | **Blocked**: needs owner decision on ≥19 extra pw bits/row (layout/width ruling) or an explicit accumulator second-source / third read or accumulator carry field. |
| **2. Extraction elimination (lane-select)** | Rewiring `pmul8` partial constraints to use existing shift-router `Y` bits for one operand saves its 7 extraction `srli` rows (14→7 total; 64 tiles + 49 adds + 7 extract =120 before combine). The second operand has no independent shift/lane selector; with 46-row combine the best high rows are **167/170/173**, still over 128. Low paths improve to ~86/26 but high target still fails. | Partial only; needs a second lane-select port/field or packed operands. |
| **3. Smaller/packed tiles (4×4) / Karatsuba** | Prototype counts: one 4×4 tile = **16 partial + 12 carry = 28 bits**; four independent packed products = 4×28 = **112 ≤120**, but summing four for one output needs **124 >120**. A 64×64 nibble decomposition still has 256 nibble products /4 = 64 tile rows minimum (no tile-row reduction), 76 grouped nibble-diagonal rows, +45 packed adds, plus nibble-dialg combine (worse than byte combine). 8-limb polynomial Karatsuba with a 2-row leaf prototype counts 27×2 leaves + 38 sum/split rows + 18 internal subs + 24/20 level combine + 46 base-256 combine + 14 extract = **214 rows** (>128). | **Blocked** under row interface/budget. |
| **4. Low-path cleanup** | `mul` 93, `mulw` 29; `mul` is near the 8×8-tile floor (36+28+14+14+1) and only packed/lane-select tiles would reduce further. | Applied only where shared/clean. |

**Round-2 conclusion:** best valid schedules remain **mul 93, mulw 29, mulhu 174,
mulhsu 177, mulh 180**; the complete multiply family does **not** reach ≤128
(goal 64–80 not reached). Per the brief, work stops here for owner ruling; no c8
widening, no added columns, no old macro retained as a compatibility path, and
no ≤128/64–80 claim is made. Workload row/T measurements are deferred until
success.

## Focused tests run / blockers

- Passed: `om-format` (lib 9 + vector 1), `om-circuit` (`circuit` 11 tests
  including c7 layout arithmetic and `c7_layout_arithmetic`/`stats_counts`;
  `vectors` c7 replay), `om-prover` (`vectors` c7 byte-for-byte proof;
  `protocol` focused c7 keygen/execution tests), `om-verifier` (`vectors` c7
  replay; `protocol` 18+2 tests including c7 proof smoke and wrong-public
  rejects), `om-sdk` SDK suite 5/5, `om` CLI suite 2/2, F-08 Node/browser
  20/20 after c7 fixture refresh.
- **Historical c6 blocker (expected under clean c7 replacement):** the
  checked-in old c6 `verifier/fixtures/v01` receipt/image pins and old c6
  A20/A24 image manifests remain historical; `V-05b` clean rebuild of
  `images/js-v1-a20/` (which invokes `om keygen` with the new c7 layout) and
  old c6 V-01/V-05 evidence tokens are not regenerated by F-26.1. Full
  release-gate refresh waits for new c7/RV64IM production image work (F-26.6).
