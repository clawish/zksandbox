# P-10 — W=4,096 direct multi-slot RV64IM multiply circuit probe — report

**Status:** DONE 2026-12-20 — probe-only, opt-in feature
`p10_w4096_direct`; production c7@2,048 layout/fields/constants are unchanged.
**Scope:** actual `om-circuit` constraints + witness + `om prove`/`om verify`
for a direct multi-slot RV64M multiply circuit at c6@4,096.

## Verdicts

| op | actual VM trace slots | verdict |
|---|---:|---|
| `mul` | **4** | **`TWO_TO_FOUR_SLOTS`** |
| `mulw` | **1** | **`TWO_TO_FOUR_SLOTS`** (below the 2-slot lower bound because low32 needs only the 32×32 product) |
| `mulhu` | **14** | **`MIN_ROWS_ONLY`** (>4; exact built direct minimum, blocker below) |
| `mulhsu` | **17** | **`MIN_ROWS_ONLY`** (14 + 3 sign-correction rows) |
| `mulh` | **20** | **`MIN_ROWS_ONLY`** (14 + 6 sign-correction rows) |

All five multiply instructions are real direct probe macros: no DIAG8 byte
diagonals are used under this feature. `mul`/`mulw` meet the 2–4-slot target;
the high-half family does **not** and is reported as `MIN_ROWS_ONLY` with the
built 14/17/20-slot circuit and the exact interface/capacity blocker.

## Layout and fixed gadget

At c6@4,096: `log_cycles = 6`, 64 slots/instance, `NW = 262,144`,
`W = 4,096`; ordinary fields 1,920 + state 8 = 1,928; **pw capacity 2,168
bits/slot**. The probe adds one `pw_x2048` field (`FIELDS` length 42, segment
layout identical to P-09's c6@4,096 layout). Existing 120-bit
`pw64/pw32/pw16/pw8` remain assigned to the existing `pmul8` control gadget;
the new P-10 gadget only needs the added `pw_x2048` field.

Measured `om-circuit` stats for the final probe build:

| property | P-10 direct probe | P-09 DIAG8 probe | production c7@2,048 |
|---|---:|---:|---:|
| `FIELDS` / cycles per instance | 42 / 64 | 42 / 64 | 41 / 128 |
| `NW` / used bits | 262,144 / 262,144 | 262,144 / 262,144 | 262,144 / 261,632 |
| `s1` rows/cycle | **2,510** | 1,543 | 399 |
| `s1` rows/instance | **160,642** | 98,754 | 51,074 |
| padded rho | **18** | 17 | 16 |
| `s1` nnz | **2,671,558** | 1,140,934 | 316,934 |
| `s2` nnz | 252,929 | 252,801 | 505,025 |

P-10 probe fixed rows/cycle = **2,111** on top of the 399-row base
(`2,111 = 1,855 gadget constraints + 4 × 64 result rows`): 64 selector-mux
rows + 1,760 selected-operand 32×32 Karatsuba product constraints + 31
internal 32-bit adder carry constraints + 256 result-gating rows.

### Single fixed gadget, reused across phases

The fixed gadget is one **selected-half 32×32 Karatsuba product network**
(base threshold 18) with two 32-bit selector muxes and one 32-bit modular
adder:

- Row `imm` bit 0 selects `high32(v1)` instead of `low32(v1)` for operand A;
  `imm` bit 1 selects `high32(v2)` instead of `low32(v2)` for operand B.
- Per-bit selection uses 64 pw mux witnesses: for `i=0..31`,
  `imm0 * (v1_i + v1_{i+32}) = dA_i`,
  `imm1 * (v2_i + v2_{i+32}) = dB_i`; the selected forms are
  `A_i = v1_i + dA_i`, `B_j = v2_j + dB_j`. (All additions here are XOR of
  bit-valued forms, i.e. characteristic-2 linear forms.)
- The 32×32 product network uses the same rank-1 partial/FA/HA identities as
  P-09: `A*B = pw_partial`, `(x+z)(y+z) = carry+z`, `x*y = carry`.
  It produces full 64-bit product forms (1,760 constraints).
- A fixed 32-bit ripple adder sums `product[0..31] + v1[0..31]` modulo 2^32
  using 31 carry witnesses (the top carry is discarded for low-32 modular
  addition).
- Total gadget witness/constraint rows: **64 + 1,760 + 31 = 1,855**, using
  1,855 of the 2,048 bits in `pw_x2048` (193 bits spare; within total 2,168
  pw capacity). Every slot computes these fixed gadget witness bits from its
  `v1`, `v2`, and low two `imm` bits, so ordinary rows also satisfy the fixed
  equations.

Row mode flags use free `rf` bits 58–61 (bits 48–50 remain
`pmul/pmul_hi/pmul8`; P-09 flags are cfg-gated off in this build):

| bit | flag | result mapping (gated by the flag) |
|---:|---|---|
| 58 | `p10_prod` | `rdv = product[0..63]` (full selected 32×32 product) |
| 59 | `p10_mulw` | `rdv[0..31] = product[0..31]`, `rdv[32..63] = product[31]` (sext32) |
| 60 | `p10_low_lh_pack` | `rdv[0..31] = product[0..31]` (low of A0*B1), `rdv[32..63] = v1[32..63]` (A1) |
| 61 | `p10_low_hl_sum` | `rdv[0..31] = 0`, `rdv[32..63] = (product[0..31] + v1[0..31]) mod 2^32` |

As with the existing `pmul8`/P-09 modes, setting a mode flag cancels the
ordinary `s2` `rd-val` gate (`one_form + mode_flag = 0`), and each result bit
is enforced only by `flag * (result_form + rdv_bit) = 0`. `imm` bits 0–1 are
used only as selector bits when a P-10 mode flag is set; ordinary immediate
rows may have arbitrary `imm` bits because no P-10 result gate is active on
them.

## Direct macros

### `mul` — 4 slots (target met)

Split operands at 32 bits: `A = A1*2^32 + A0`, `B = B1*2^32 + B0`.
`low64 = A0*B0 + ((A0*B1 + A1*B0) mod 2^32) * 2^32 (mod 2^64)`.

1. `p10_prod` (`imm = 0`): compute `P0 = A0*B0` (full 64) into virtual `v32`.
2. `p10_low_lh_pack` (`imm = 2`, A low × B high): compute `T1 = A0*B1`; write
   virtual `v33 = low32(T1) | (A1 << 32)`.
3. `p10_low_hl_sum` (`imm = 1`, A high from `v33` × B low): product is
   `A1*B0`; the internal adder computes `S = low32(T1) + low32(A1*B0) mod 2^32`
   from `v1 = v33` low half plus product low half; write `v34 = S << 32`.
4. Ordinary RISC-V `add rd, v32, v34` produces
   `A0*B0 + (S << 32) mod 2^64 = low64(A*B)`.

The unpacked schedule is 4 trace slots; only two virtual registers and the
final architectural write are used, so `rd == 0` (one-row NOP convention) and
aliases `rd == rs1`/`rd == rs2` are preserved.

### `mulw` — 1 slot

One `p10_mulw` row (`imm = 0`) reads `rs1, rs2`, computes low32(A)*low32(B)
via the same fixed gadget, and sign-extends bit 31 into bits 32..63.

### `mulhu` / `mulhsu` / `mulh` — 14 / 17 / 20 slots (target >4; blocked)

`mulhu` uses four product slots + ten ordinary ALU combine rows:

- Four `p10_prod` rows with `imm = 0, 2, 1, 3` compute
  `P00=A0*B0`, `P01=A0*B1`, `P10=A1*B0`, `P11=A1*B1`.
- With 32-bit word carries:
  `C = P01 + P10 (mod 2^64)`, `c64 = (C < P01)` captures the carry into
  `C>>32`; `t2 = P11 + (C>>32) + (c64<<32)`; the low 64-bit sum is
  `P00 + ((C & 0xffffffff)<<32)` with overflow `carry = (lowsum < P00)`;
  final `rd = t2 + carry`. This implements
  `high64 = P11 + floor((P00 + (P01+P10)<<32)/2^64) (mod 2^64)` exactly.
- `mulhsu` computes the unsigned high into a virtual register and applies
  `high -= (sign(rs1) ? rs2 : 0)` in 3 ordinary rows: `srai`, `and`, `sub`.
- `mulh` applies both sign corrections in 6 rows:
  `-= sign(rs1)?rs2` and `-= sign(rs2)?rs1`, plus final write.

**Why 2–4 slots is blocked for the high family under this circuit:**
- The fixed 32×32 product gadget already uses 1,855 of the 2,168 pw bits
  (1,761 of the added `pw_x2048` field bits including mux/adders). There is
  no room in the 193 spare `pw_x2048` bits for a second full 32×32 product
  network or a 33×33 Karatsuba term.
- A 64×64 high product needs four 32-bit half-products in schoolbook
  decomposition (already 4 product slots, leaving zero slots for carries/
  combine), or three Karatsuba products with 33-bit sums whose middle product
  is 66 bits and cannot be represented in one 64-bit result write or by the
  32×32 gadget. Because each slot can read only two registers and write one,
  3–4 partials cannot be folded into one final combine slot either.
- The signed high instructions additionally require sign-correction rows; the
  built direct minimum is therefore **14 (`mulhu`), 17 (`mulhsu`), 20
  (`mulh`)** slots, versus P-09 DIAG8's 77/80/83. These are the exact
  measured slot counts of the built direct register-relay circuit; no
  unsupported claim of a global algebraic lower bound over all possible
  gadgets is made.
- Cross-slot pw sharing cannot remove the fixed-gadget witness budget and has
  the SIMD-instance boundary problem (c6 = 64 slots; no alignment rule). The
  implemented register-relay circuit uses no cross-slot pw sharing and was
  tested starting at slot 63 so that its 4-slot `mul` macro crosses the c6
  slot 63→0 instance boundary; `om-circuit::check` accepted that boundary
  witness and semantics matched.

## KAT / corruption / boundary evidence

- All 13 RV64M instructions were exercised against the independent
  `u64/u128/i64/i128` reference under `p10_w4096_direct`; divide/remainder
  rows remain unchanged (`div/rem` 784, `divu/remu` 772, `divw/remw` 786,
  `divuw/remuw` 774).
- Multiply KAT edge values: `0, 1, 2, 7, 0xff, 0x80000000, 0x7fffffff,
  0xffffffff, u64::MAX, u64::MAX-1, 0x8000000000000000,
  0x7fffffffffffffff, 0xfffffffffffffffe, 0x0123456789abcdef,
  0xfedcba9876543210, 0x123456789abcdef0, 0xdeadbeefcafebabe`, plus 8 seeded
  random values; signed `MIN/UMAX`, `MIN/1`, `MIN/MIN`, low-32 sign edges,
  and divider zero/`MIN/-1` edges also matched.
- `rd == 0` is a one-row NOP (x0 unchanged); `rd == rs1` and `rd == rs2`
  aliases plus preservation of non-destination registers are tested for all
  five multiply ops.
- Honest `om-circuit::check` accepted witnesses for `mul` (4-row direct
  macro) and signed `mulh` (20-row direct macro); W=4,096 P-10 witness
  corruption tests rejected flips of selector-mux bits, product partial/
  carry witness bits (`pw_x2048[0,32,64,512,1500]`), result `rdv` bits at
  each of the three gadget phases (product, packed, shifted sum), the final
  ordinary add, the high product phase, a high combine intermediate, and the
  final `mulh` `rdv`.
- Boundary test: a `mul` expanded with its product phase at c6 slot 63 spans
  slots 63, 0, 1, 2 across two SIMD instances; honest witness/check passed
  and the result was correct.

## Production proof measurements

Profile: `provable-120`, sha384, ligerito, `A=11`, `I=8`, `O=8`,
`max-code-words=1048576`; every proof verified `om verify OK`.
Workloads are the same custom RV64IM C guests from P-09:
`mul` = one `mul` + one `mulhu`; `div` = one `mul` + one `divu`;
`alu` = ALU/text loop with no M; `guest_low` = direct `mul`+`mulw`;
`guest_full` = all five multiply ops + checksum (exit code 2465601950545873235).

| layout / circuit | workload | T | proof bytes | wall | RSS KiB | verify |
|---|---|---:|---:|---:|---:|---|
| **P-10 c6@4,096 direct** | `mul` (`mul+mulhu`) | **64** | **89,966** | 30.78 s | 546,680 | OK |
| **P-10 c6@4,096 direct** | `div` (`mul+divu`) | **1024** | **192,566** | 32.01 s | 635,268 | OK |
| **P-10 c6@4,096 direct** | `alu` (text/ALU) | **128** | **96,326** | 30.72 s | 554,292 | OK |
| **P-10 c6@4,096 direct** | `guest_low` (`mul+mulw`) | **64** | **91,502** | 31.12 s | 546,688 | OK |
| **P-10 c6@4,096 direct** | `guest_full` (all 5) | **128** | **93,990** | 31.33 s | 554,428 | OK |
| P-09 c6@4,096 DIAG8 | `mul` | 128 | 94,326 | 13.90 s | 301,016 | OK |
| P-09 c6@4,096 DIAG8 | `div` | 1024 | 189,990 | 14.58 s | 364,848 | OK |
| P-09 c6@4,096 DIAG8 | `alu` | 128 | 93,046 | 15.81 s | 301,184 | OK |
| c6@2,048 baseline | `mul` | 512 | 118,726 | 2.24 s | 111,088 | OK |
| c6@2,048 baseline | `div` | 1024 | 146,054 | 2.39 s | 132,444 | OK |
| c6@2,048 baseline | `alu` | 128 | 88,558 | 2.26 s | 87,880 | OK |
| c7@2,048 production | `mul` | 512 | 118,662 | 7.40 s | 190,948 | OK |
| c7@2,048 production | `div` | 1024 | 147,286 | 6.77 s | 210,584 | OK |
| c7@2,048 production | `alu` | 128 | 86,878 | 6.80 s | 166,000 | OK |
| c5@8,192 low P-09 | `mul` | 256 | 147,846 | 36.46 s | 513,604 | OK |
| c5@8,192 full P-09 | `mul` | 32 | 88,174 | 86.10 s | 1,029,164 | OK |
| c5@8,192 full P-09 | `div` | 1024 | 241,206 | 94.49 s | 1,205,184 | OK |
| c5@8,192 full P-09 | `alu` | 128 | 118,118 | 91.79 s | 1,021,500 | OK |

### Per-op actual trace slots (VM measured)

| op | P-10 direct | P-09 DIAG8 | c7@2,048 | c6@2,048 |
|---|---:|---:|---:|---:|
| `mul` | **4** | 31 | 93 | 93 |
| `mulw` | **1** | 16 | 29 | 29 |
| `mulhu` | **14** | 77 | 174 | 174 |
| `mulhsu` | **17** | 80 | 177 | 177 |
| `mulh` | **20** | 83 | 180 | 180 |
| `div/rem` | 784 | 784 | 784 | 784 |
| `divu/remu` | 772 | 772 | 772 | 772 |
| `divw/remw` | 786 | 786 | 786 | 786 |
| `divuw/remuw` | 774 | 774 | 774 | 774 |

### Comparison and recommendation

- **Versus P-09 DIAG8**: direct slots drop sharply (mul 31→4, mulw 16→1,
  mulhu 77→14, mulhsu 80→17, mulh 83→20). On `mul+mulhu`, the slot reduction
  crosses the c6 padding boundary: `T` halves **128→64** and proof bytes drop
  **94,326→89,966 (-4.6%)**, but wall/RSS rise (13.90→30.78 s,
  301→547 MiB) because the fixed gadget cost is higher:
  P-10 rows/cycle 2,510 vs 1,543 and rho 18 vs 17.
- **Same-T non-M / divider**: at `T=128` (`alu`) P-10 is 96,326 B vs DIAG8
  93,046 B (+3.5%), c6@2,048 88,558 B (+8.8%), c7@2,048 86,878 B (+10.9%);
  at `T=1024` (`div`) P-10 is 192,566 B vs DIAG8 189,990 B (+1.4%), c6n
  146,054 B (+31.9%), c7 147,286 B (+30.7%). `div` has no M T gain, so the
  extra width/fixed gadget cost is pure overhead.
- **Versus c5@8,192 full**: on `mul+mulhu`, c5 full pads at `T=32` and
  88,174 B (slightly fewer bytes than P-10's 89,966) but costs 86.10 s wall
  and 1.03 GiB RSS versus P-10's 30.78 s and 547 MiB; c6@4,096 is the better
  wide proof point. On non-M/divider cases c6@4,096 P-10 is still slightly
  worse than P-09 DIAG8 in bytes/RSS and far worse than narrow c7/c6.
- **Recommendation**: direct multi-slot `mul`/`mulw` succeeds at 4/1 slots
  and improves multiply-heavy padding, but the 14/17/20-slot high family does
  not meet 2–4 slots and the fixed 1,855-bit gadget raises fixed constraint
  rows/rho. Do not adopt a global W=4,096 backend; keep production c7@2,048.
  If width is revisited, the direct 4/1-slot low macros plus the blocked
  high-half path are the measured probe baseline to beat.

## Evidence / reproducibility

- Probe gadget/constraints/witness: `backend/crates/om-circuit/src/circuit.rs`
  (`p10_gadget`), feature `p10_w4096_direct`; bytecode macro expansion:
  `backend/crates/om-isa/src/bytecode.rs` (`expand_p10_*`);
  tests: `backend/crates/om-circuit/tests/p10_probe.rs`.
- Metrics: `probes/p10/results.json`; guest/workload sources:
  `probes/p09/{bench_mul.c,bench_div.c,bench_alu.c,guest_low.S,guest_full.S}`.
- All probe layout/field/constant changes are cfg-gated; production default
  c7@2,048 stats remain baseline-identical and P-09 feature builds remain
  available. No c8, legacy precompile, metering, or image-pin/spec change.
