# F-04p — `mul64` / `divrem64` precompiles: task breakdown

Status snapshot: 2026-12-17. This is the agent-facing work breakdown for the
remaining F-04p implementation.

**Status update 2026-12-18:** `F-04p.4` (`divrem64`, a7=2) is implemented in vendored `backend/crates/om-isa/src/bytecode.rs`: 64-iteration branchless restoring division using only RV64I/virtual rows (no new columns), divisor-zero traps, inclusive KATs + proof smoke (`om-verifier divrem64_precompile_proof_smoke`), measured **779 cycles/call** (ecall path). `F-04p.6` ABI/menu wording is aligned in `spec/notes/mul64-design.md` and `compiler/crates/zkvm-bridge/README.md` (selectors `0`/`1`/`2`, unknown traps, closed image-pinned menu). `F-04p.7` regenerated `reference/vectors/10-cpu/cpu.json` and `reference/vectors/11-12/fib_ligerito_test.json` for c=6 using the Rust generators `backend/crates/om-circuit/examples/regen_cpu_vector.rs` and `backend/crates/om-prover/examples/regen_fib_vector.rs`; the 4 legacy tests are unignored and green. Each numbered task is independently reviewable
and should be one commit (plus tests) unless noted.

## Current state (do not redo)

Done in the vendored fork (`backend/`, branch `harden` snapshot `f0d2e5c` on top of upstream `ed123f2`):

- `2d65615` — **c=6 layout**: `Params::default.log_cycles = 6`, keygen
  `LOG_CYCLES = 6` (64 cycles/instance), four new Direct/Mosaic witness fields
  `pw64` (64), `pw32` (32), `pw16` (16), `pw8` (8) = **120 bits/cycle =
  7,680 bits/instance**; `used_bits = 1,920×64 + 512 + 120×64 = 131,072`;
  `NW = 131,072`; committed bits/cycle stays 2,048 (memory-neutral).
  `run_padded_with_min` added; prover pads to at least 64 cycles.
- `26ad74e` — `decode_proof` uses `LOG_CYCLES = 6` (`s = n − 6`).
- `907bdf9` — min padded `T = 64` enforced in `Derived::instance` and
  `decode_proof`; `keygen_derived_shape` updated `(rho,nu)=(14,18)`, 41 segments.
- `4929e65` — circuit layout tests updated for c=6 (10/10 circuit tests green).
- `ea06197` — **`pmul8` 8×8 tile gadget implemented**:
  - `Row.pmul8` (flag `rf` bit 50); `flag_pos("pmul8") = 50`.
  - `mul8_net()` / `mul8_witness(a,b)` in `crates/om-circuit/src/circuit.rs`:
    Dadda reduction, **64 partial-product bits + 48 FA + 8 HA = 120 witness
    bits** (`pw64[0..64]`, `pw32[64..96]`, `pw16[96..112]`, `pw8[112..120]`),
    16 product linear forms. Full-adder row is
    `(A+C)(B+C) = carry + C` over bit-valued linear forms; HA `A·B = carry`.
  - Constraints are ungated over every cycle (partial products of low bytes of
    `v1,v2`; witness generator fills `pw` every cycle); `rdv[0..16] = product`
    and `rdv[16..64] = 0` are gated by `pmul8`; the K write-back row is gated
    `(1+pmul8)·(rdv+T2+Gs+L+rdslt+kc)=0`.
  - Exhaustive unit test: all `a,b ∈ 0..255` give `a*b`; adders = 56 carries.
  - Ordinary tiny proof smoke (no pmul8 row yet) still verifies: T=64, 19,390 B.

Known failures/cleanup not part of the core gadget: old `c=2` fixtures
(`cpu_vector_replay`, `T=32` proof expectations, om-format vectors) still need
regenerating (task F-04p.7).

---

## F-04p.2 — `pmul8` execution semantics + row-level KATs

**Objective.** A trace containing real `pmul8` rows proves and verifies, with
the gadget constraints accepting the honest product and rejecting corrupted
witness.

**Implement**
1. In `crates/om-isa/src/bytecode.rs` `VirtualMachine::step`: when
   `row.pmul8` is set, compute `prod = (v1 & 0xff) * (v2 & 0xff)` (u64),
   write `rdv = prod` to `rd`, and produce a `TraceRecord` whose `rd_val=prod`
   and other `dp` fields are zero/default (no ALU/flags). Do not run the normal
   ALU result mux for this row. Keep `rs1/rs2/rd` normal read/write semantics
   (operands are `regs[rs1]`, `regs[rs2]`; result goes to `regs[rd]`; rd≠0).
   `rs1/rs2` values may be full 64-bit; only low 8 bits are used.
2. Do not add an RV64I instruction for `pmul8`; it is a virtual row emitted
   only by the macro expansion (F-04p.3). `riscv.rs` decoding stays strict
   RV64I.
3. Tests (`om-isa` + `om-circuit`): construct a small Program/ROM with a
   `pmul8` row and registers, run VM, run `witness` + `check`:
   - values: `(0,0)`, `(1,1)`, `(0xff,0xff)=0xfe01`, `(0x80,0x02)=0x0100`,
     `(0x12,0x34)=0x03a8`; high bits of operands included (`v1=0xabcd…`).
   - corrupt witness: flip a `pw` partial bit, one carry bit, one `rdv` bit,
     set a high `rdv` bit → `check` rejects each.
   - proof smoke: keygen/prove/verify a tiny program whose ROM includes one
     manual `pmul8` row (test profile) → OK.

**Acceptance.** Row-level KATs green; corrupted witness rejected; one proof
containing a `pmul8` row verifies. No wire/layout changes.

---

## F-04p.3 — `mul64` macro expansion + ECALL dispatch

**Objective.** `ecall` with `a7 = 1` computes `a0 × a1 → (a0 = lo, a1 = hi)`
in a fixed multi-row macro; `a7 = 0` keeps HALT semantics; other `a7` trap.

**ABI (design):** inputs `x10 = a0`, `x11 = a1`; outputs `x10 = lo`,
`x11 = hi`; `a7` (x17) is the selector and left unchanged. Macro occupies
virtual registers `x32..x63`; it must not clobber other architectural regs.

**Macro algorithm (~230 rows, target)**
- Virtual regs: `x33..x47` = 15 column accumulators (bytes 0..14);
  `x49..x55` + source `x10` = 8 a-limbs (low byte of `x10 >> 8i`); `x56..x62` +
  source `x11` = 8 b-limbs; `x32` = tile product temp; `x48`, `x63`, plus a
  spare = lo/hi/temp for final combine.
- Extract limbs: `srli x(49+i), x10, 8i` for i=1..7 (i=0 uses `x10` directly);
  same for `x11` → `x(56+j)` for j=1..7. Low byte only matters to `pmul8`.
- 64 pairs `(i,j)`, column `k=i+j`: first pair of each of the 15 columns uses
  `pmul8 rd=x33+k, rs1=a_limb_i, rs2=b_limb_j` (writes product directly, no
  zero-init needed); all later pairs use `pmul8 rd=x32` then
  `add x33+k, x33+k, x32`. Rows = 64 tile + 49 add = 113.
- Final combine: Horner from column 14 down to 0. Set `lo = col14`, `hi = 0`;
  for k=13..0: `acc = acc*256 + col_k` on the 128-bit pair (lo,hi):
  `slli hi,hi,8`; `srli tmp,lo,56`; `or hi,hi,tmp`; `slli lo,lo,8`;
  `add lo,lo,col`; `sltu carry,lo,col`; `add hi,hi,carry`. 7 rows ×14 + 2 ≈ 100.
  At end `x10 = lo`, `x11 = hi` (move if needed).
- Total estimate ~230 cycles → P-01 conversion ~229k cycles, inside baseline
  T = 2^18 (262,144).

**Expansion / dispatch**
1. `expand_instr_inner` must emit the ECALL dispatch sequence and macro rows,
   with **local target labels inside one instruction's expansion** (the macro
   has no data branches; only `a7` dispatch: `beq a7,x0 → HALT row`;
   `beq a7,1` → macro block; else `TRAP`). Add symbolic row-target support in
   `expand` and resolve after this instruction's rows are allocated
   (`upc_of_pc` unchanged). Every ECALL expansion now includes the macro rows
   (static ROM growth ~230 rows per ECALL site; this is expected).
2. Build ordinary rows by emitting RV64I instruction encodings through the
   existing decoder/expander (`addi/slli/srli/or/add/sltu/beq`) so semantics
   and flags stay exactly the existing ALU classes; emit `pmul8` rows directly.
   Do not hand-construct Row flag combinations for ordinary ops.
3. `pmul8` rows need `rs1/rs2/rd` values per operand; all other flags zero;
   `Rd` values per macro. No `head` except first row of the instruction
   (existing expand sets `head = k==0`).
4. Reference `Machine` (`riscv.rs`) need not execute ECALL a7=1 (it is the
   straight-line RV64I oracle); no change unless tests need it.

**Tests**
- VM macro tests: `mul64` for edges (`0×x`, `1×y`, max×max = `0xffff_fffe_0000_0001`,
  `2^63×2`, random 64-bit) equals Python big-int; registers outside
  `a0/a1` unchanged (virtual regs may be clobbered).
- `a7=0` still HALT with `a0`; `a7=3` traps (`UnsupportedEcall` or defined trap
  per expand); proof smoke containing `ecall a7=1` verifies.
- Row count assertion for the expansion length (record in commit message).

**Acceptance.** `ecall a7=1` KATs green; proof with macro verifies; VM cycle cost
of one macro ≤ ~260 cycles (measure with `om run`); no circuit column changes.

---

## F-04p.4 — `divrem64` macro (`a7 = 2`)

**Objective.** `a7=2`: `a0 ÷ a1 → a0 = q, a1 = r`, unsigned 64-bit; inputs
from `x10/x11`; `a1 = 0` is unprovable/defined trap (decide + document).
Implement as a second macro using the same virtual-row tools as F-04p.3 (likely
bit-serial restoring division with per-bit branchless masks or a short loop-free
sequence; may exceed 260 rows — measure and record). It may reuse `pmul8` tile
rows if a multiplication-check construction is cheaper. KATs: exact edge cases
(`0`, `1`, max/max, max/2, divisor > dividend, power-of-two divisors), proof
smoke, measured cycles. `a7=2` dispatch added to ECALL expansion.

**Acceptance.** KATs + proof verify; `%`/`/` runtime can call it; cycles/call
measured; no column changes.

---

## F-04p.5 — P-01 re-measurement with the precompile path

**Objective.** Replace soft-multiply primitive in the P-01 probe guest with the
`ecall a7=1` macro and re-measure.

**Implement**
1. In `probes/f00-numeric/` add an optional precompile `mul128` using inline
   asm / `.word` ECALL with `a7=1` (and/or a small Assembly wrapper); keep the
   soft path as fallback/knob.
2. Rebuild with clang-20, run `check_print.py` gate (**31/31 NAMED + 64/64
   sweep + round-trip**), then the 20-case cycle table.
3. Update `spec/notes/spike-numeric.md` §7 with precompile numbers + padded T/RSS
   columns; report whether typical conversions fit T=2^18 and worst case T=2^19
   (<1 GiB), and the measured cycles/call.

**Acceptance.** All gate checks pass on the precompile path; table records
cycles + T + RSS; headline target checked against baseline T=2^18 / ceiling
T=2^19.

---

## F-04p.6 — Menu/ABI/manifest integration + spec alignment

- ECALL selector map in spec: `a7=0` HALT, `1` mul64, `2` divrem64; unknown
  selector traps. Document the 128-bit ABI result (`a0=lo, a1=hi`).
- Manifest `precompiles` list matches implemented entries; script only reaches
  an entry if its image lists it (per §3.6 rule 4) — enforce at artifact/runtime
  level or state explicitly how image pinning gates it.
- Ensure `pmul8` flag is not user-reachable (virtual row only); ROM derivation
  stays deterministic.
- Update `spec/notes/mul64-design.md` with final macro row counts/cycles and mark
  F-04p checklist.

**Acceptance.** Spec/implementation agree; unknown a7 tested; manifest tests.

---

## F-04p.7 — Fixture/vector cleanup for c=6

Regenerate or update old `c=2` fixtures so the fork suite is green:
- `om-circuit/tests/vectors.rs::cpu_vector_replay` (old `NW=8192` JSON)
- `om-prover/tests/protocol.rs` T=32 expectations (`112/118/174`) and proof
  size tests
- `om-verifier/tests/protocol.rs` `inst.t, 32` / old proof bytes
- `om-format/tests/vectors.rs` log_cycles:2 fixture
- `om-prover/tests/vectors.rs` golden proof digest
Either update reference generator (`reference/openmagnetar` Params) to c=6 and
re-emit vectors, or freeze old vectors as historical with a version note. Do
not hand-edit expected proof bytes without a generator; state which route.

**Acceptance.** Full `cargo test` workspace green (or documented list of
intentionally skipped legacy c=2 vectors) + new F-04p KATs in suite.

---

## Ordering / dependencies

F-04p.2 → F-04p.3 → F-04p.4 → F-04p.5; F-04p.6 anytime after F-04p.3; F-04p.7
parallel. No further witness/column/layout change is authorized: all new rows
use the existing 120-bit/cycle `pw` reserve (or ordinary RV64I rows). If any
task needs >120 new bits on a row, stop and report instead of widening.
