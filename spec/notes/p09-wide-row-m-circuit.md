# P-09 — actual direct wide-row RV64IM M-instruction circuit probe — report

**Status:** DONE 2026-12-20 — probe-only, opt-in circuit features; no
production layout/field/spec/image-pin change in the default build.
**Scope:** actual `om-circuit` constraints + witness + `om prove`/`om verify`
for directly computed RV64M multiply rows at W=8,192/4,096.

## Verdicts

| layout / op family | built circuit | verdict |
|---|---|---|
| **c5@8,192, `mul`/`mulw`** | one trace row each, 4,033-bit low64 Dadda network | **`DIRECT_ROW_FITS`** |
| **c5@8,192, all five multiply ops** | one trace row each, 6,098-bit full Karatsuba network with shared signed-high correction | **`DIRECT_ROW_FITS`** (all five: `mul`, `mulw`, `mulhu`, `mulhsu`, `mulh`) |
| **c6@4,096, all five multiply ops** | one-row capacity blocked (4,033 / 8,128 > 2,168 usable row pw); built 8-lane `DIAG8` macro | **`MIN_ROWS_ONLY`** — actual rows **31 / 16 / 77 / 80 / 83**; no claim that `DIAG8` is the global algebraic minimum |
| **c5@8,192, 64-bit divider family** | direct unrolled restoring network needs 8,192 pw witness bits > 6,136 added / 6,256 total; existing macro left unchanged | **`BLOCKED`** (capacity/row-local rank-1 pw witness budget; existing macro 784/772/786/774 rows retained) |

Key result: a one-row full 64×64 product does **not** require the P-08
schoolbook 8,128 pw bits. A base-18-leaf Karatsuba network with every partial
product and adder carry constrained fits in 6,098 of the 6,136 added pw bits,
leaving 38 bits spare. It computes `mul`, `mulw`, `mulhu`, `mulhsu`, and `mulh`
in **one trace row each** at c5@8,192. The P-08 two-row blocker was therefore
specific to the schoolbook network, not to every one-row construction.

Global width still loses on mixed/divider/non-M workloads: at the same padded
`T`, W=4,096 and W=8,192 cost more proof bytes and RSS, and division is
unchanged (still the ~772–786-row macro). Keep production c7@2,048; these are
probe circuits behind opt-in features only.

## Layout arithmetic and field split

`W = NW / 2^c`; state is 512 bits/instance; ordinary fields are 1,920/cycle plus
the existing 120-bit `pw64/pw32/pw16/pw8` reserve = 2,040 existing field bits.

| layout | c | cycles | W | NW | state/cycle | added probe pw fields | total fields/cycle | used / NW | `FIELDS` |
|---|---:|---:|---:|---:|---:|---|---:|---:|---:|
| production c7@2,048 | 7 | 128 | 2,048 | 262,144 | 4 | none | 2,040 (+ state) | 261,632 / 262,144 | 41 |
| c6@2,048 baseline | 6 | 64 | 2,048 | 131,072 | 8 | none | 2,040 (+ state) | 131,072 / 131,072 | 41 |
| probe c6@4,096 | 6 | 64 | 4,096 | 262,144 | 8 | `pw_x2048` (2,048) | 4,088 (+ state) | 262,144 / 262,144 | 42 |
| probe c5@8,192 low | 5 | 32 | 8,192 | 262,144 | 16 | `pw_x4096 + pw_x1024 + pw_x512 + pw_x256 + pw_x128 + pw_x64 + pw_x32 + pw_x16 + pw_x8` = 6,136 | 8,176 (+ state) | 262,144 / 262,144 | 50 |
| probe c5@8,192 full | 5 | 32 | 8,192 | 262,144 | 16 | same split (6,136) | 8,176 (+ state) | 262,144 / 262,144 | 50 |

The c5 split is exact: `4096+1024+512+256+128+64+32+16+8 = 6,136`; do not
use `4096+2048` at c5 because it would overshoot the row. The added witness
segments are read through a logical `ppw_full` index (`0..4095` in `pw_x4096`,
`4096..5119` in `pw_x1024`, ..., `6128..6135` in `pw_x8`) so a network can span
all nine fields without requiring them to be physically contiguous.

Layout stats from `om-circuit/examples/p09_stats.rs`:

| build | `s1` rows / cycle | `s1` rows / instance | rho | `s1` nnz | `s2` nnz |
|---|---:|---:|---:|---:|---:|
| production c7@2,048 (baseline-identical) | 399 | 51,074 | 16 | 316,934 | 505,025 |
| c6@2,048 baseline | 399 | 25,538 | 15 | — | — |
| c6@4,096 DIAG8 probe | 1,543 | 98,754 | 17 | 1,140,934 | 252,801 |
| c5@8,192 low probe | 4,560 | 145,922 | 18 | 2,281,414 | 126,561 |
| c5@8,192 full probe | 6,817 | 218,146 | 18 | 6,026,822 | 126,657 |

Production default stats are identical to commit `b4995ce` (checked by running
the same `p09_stats` example in a clean worktree; JSON diff empty). The c6@2,048
baseline was measured with a temporary `log_cycles=6` edit, then reverted.

## Circuit overview

### Row mode / flag interface

Existing `rf` bits 48–50 remain `pmul/pmul_hi/pmul8`. Opt-in probe mode bits are:

| bit | flag | meaning |
|---:|---|---|
| 51 | `p09_mul_lo` | direct low 64-bit product row |
| 52 | `p09_mulw` | direct low 32-bit sign-extended product row |
| 53 | `p09_diag8` | W=4,096 8-lane diagonal gadget row |
| 54 | `p09_bswap` | W=4,096 byte-reverse alignment row |
| 55 | `p09_mulhu` | direct unsigned high 64-bit product row |
| 56 | `p09_mulhsu` | direct signed×unsigned high row |
| 57 | `p09_mulh` | direct signed×signed high row |

As with `pmul8`, ordinary `s_2` `rd-val` is bypassed when a mode flag is set
(the `one_form + mode_flag` gate cancels in characteristic 2), and every
result-to-`rdv` row is gated by its mode flag:
`flag * (result_form + rdv_bit) = 0`. All gadget internal constraints are fixed
per-cycle rows (paid every cycle), independent of which row uses them. Witness
bits are generated for every row from that row's `v1/v2` values, so ordinary
rows still satisfy the fixed gadget equations. This mirrors the existing
`pmul8` design; no new rank-1 flag-gating shape is required.

`rd == 0` keeps the one-row NOP expansion at the bytecode level; source/dest
aliases are safe because direct rows read both sources before writing `rd` and
the W=4,096 macro writes only virtual registers until its final row. All are
covered by the probe KATs below.

### c5@8,192 low64 network (`p09_mul_lo`, `p09_mulw`)

- Byte-schoolbook 64×64 low-mod-2^64 Dadda network: **2,080 partial-product**
  bits (only weights `< 64`) + **1,953 carry witness bits** = **4,033 pw bits**
  (uses `pw_x4096` bits 0..4,032; 63 bits spare there).
- Partial product constraint: `v1_i * v2_j = pw_partial`.
- Full adder: `(x + z) * (y + z) = carry + z`; half adder:
  `x * y = carry`; sum bits are linear XOR forms. Final columns 0..63 are
  reduced to one output form each; the carry out of bit 63 is deliberately
  discarded modulo 2^64 (parity only, no carry witness needed).
- 64 result rows gated by `p09_mul_lo` set `rdv_k = product_k`.
- 64 result rows gated by `p09_mulw` set `rdv_k = product_k` for `k < 32` and
  `rdv_k = product_31` for `k >= 32` (sign extension).
- Fixed probe cost: partial 2,080 + adder 1,953 + result 128 = **4,161 rows /
  cycle** on top of the existing 399-row baseline (which still includes the
  ordinary `pmul8` gadget); total 4,560 rows/cycle.

### c5@8,192 full Karatsuba network (`p09_w8192_full`, all five multiply ops)

- Recursive Karatsuba with base threshold **18 bits**, using schoolbook
  partial products at leaves (symmetric split rounded up to even width at each
  recursion; input forms can refer to `v1`, `v2`, field constant `1`, or
  earlier pw witness bits).
- Every leaf partial product is one rank-1 constraint
  `A * B = pw_bit` where `A/B` are linear forms; a product containing the
  constant term and an AND is avoided by construction. Additions use
  full/half-adder constraints on linear forms with the same carry identities;
  subtraction uses two's complement addition (`~p0 + ~p1 + 2` in the Karatsuba
  recombination, and `~c + 1` for each signed correction). The constant `1` is
  the circuit's existing constant column, not a solver shortcut.
- The network creates **2,599** AND constraints (2,471 Karatsuba leaf partials
  plus 128 signed conditional-AND bits) and **3,499** FA/HA carry constraints =
  **6,098 pw witness bits** total, within the 6,136-bit added fill (38 spare).
- Unsigned full product is constrained bit-for-bit as linear forms over pw
  witness/input bits. Signed high corrections share witnesses:
  - `c1_j = sign_a & b_j`, `c2_j = sign_b & a_j` (64 AND constraints each);
  - `high_hsu = high - c1` (64-bit subtract);
  - `high_h = high_hsu - c2` (another 64-bit subtract).
- Result mapping (five flags × 64 rows = **320 result rows/cycle**):
  - `p09_mul_lo`: `rdv_k = product_k` (bits 0..63);
  - `p09_mulw`: `rdv_k = product_k` for `k < 32`, `product_31` for `k >= 32`;
  - `p09_mulhu`: `rdv_k = high_k`;
  - `p09_mulhsu`: `rdv_k = high_hsu_k`;
  - `p09_mulh`: `rdv_k = high_h_k`.
- Fixed probe cost: **6,098 network constraints + 320 result rows = 6,418
  rows/cycle** on top of the 399-row base = **6,817 rows/cycle** (`s1` rows
  218,146 per c5 instance, rho 18). The existing `pmul8` control gadget remains
  in place; no production gadget was removed.
- Witness generation evaluates constraints in creation order with the two
  input operands and constant one, then writes logical pw bits across the nine
  split fields. KATs verified all 128 product bits and all three high outputs.

### c6@4,096 `DIAG8` macro (all five multiply ops)

- One fixed 8-lane diagonal gadget: each lane multiplies an 8-bit lane of
  `v1` by the aligned 8-bit lane of `v2`, producing 8×8=64 partials per lane;
  eight lanes give **512 partial-product bits + 504 Dadda carry bits = 1,016
  pw bits**, reduced to a **19-bit diagonal sum** (`8*255*255 < 2^19`).
- Constraint rows: 512 partial rows + 504 FA/HA rows + 64 result rows for
  `p09_diag8` (19 sum bits plus 45 zero high bits) = 1,080 rows; plus 64
  `p09_bswap` rows enforcing `rdv_i = v1_byte_reverse(i)` = **1,144 probe rows/
  cycle**. Total `s1` 1,543 rows/cycle (base 399 + 1,144), rho 17.
- Real probe macro schedule (measured from VM, not copied from P-07 model):
  - one `bswap` row (reverse `rs2` bytes into virtual reg 33);
  - for each diagonal `k`: one byte-shift row `V >> 8*(7-k)` for `k<7` or
    `V << 8*(k-7)` for `k>7` (`k=7` uses `V` directly), then one `p09_diag8`
    row writing `S_k`;
  - `mul`: diagonals `0..7` (7 shifts + 8 diag), 14 low-combine rows, final
    `addi` → **31 rows**;
  - `mulw`: diagonals `0..3` (3 shifts + 4 diag), 6 combine rows, `addiw` →
    **16 rows**;
  - `mulhu`: diagonals `0..14` (14 shifts + 15 diag), existing 46-row
    full-combine, final `addi` → **77 rows**;
  - `mulhsu`: 77 + 3 sign/combine rows + final copy → **80 rows**;
  - `mulh`: 77 + 6 sign/combine rows + final copy → **83 rows**.
- The byte-reversed alignment matches the diagonal convention
  `lane i uses b_{k-i}`; all five ops match RV64M reference values across the
  edge/random KAT matrix below. One-row W=4,096 low/full networks are over
  capacity (`4,033`/`8,128` pw bits vs `2,168` available at c6@4,096), so this
  is the built multi-row fallback, not a one-row claim.

## KAT and corruption evidence

- All-13 RV64M semantics were exercised under the production build, c6@4,096,
  c5@8,192 low, and c5@8,192 full via `om-isa` VM KATs; values matched the
  independent `u64/u128/i64/i128` reference (`alu`/machine) for all 13 ops.
- Edge values included `0, 1, 2, 7, 0xff, 0x80000000, 0x7fffffff,
  0xffffffff, u64::MAX, u64::MAX-1, 0x8000000000000000,
  0x7fffffffffffffff, 0xfffffffffffffffe, 0x0123456789abcdef,
  0xfedcba9876543210, 0x123456789abcdef0, 0xdeadbeefcafebabe`, plus seeded
  random values; signed `MIN / UMAX`, `MIN / 1`, `MIN / MIN`, low-32 sign
  boundaries, and divide-by-zero / `MIN/-1` edges were covered for the divider
  baseline as well.
- `rd == 0` stays a one-row NOP (x0 unchanged); aliases `rd == rs1`, `rd == rs2`
  were tested for every multiply op under c5 low/full and c6@4,096; inputs are
  preserved when not overwritten.
- `om-circuit::check` accepted honest witnesses for W=4,096 `DIAG8` rows,
  c5 low rows, and c5 full rows; `violations` rejected representative
  corruption flips:
  - c5 low: `pw_x4096[0]` (partial), `pw_x4096[2080]`, `pw_x4096[4032]`
    (carry/network), and `rdv[0]` (result);
  - c5 full: `pw_x4096[0]` (partial AND), `pw_x1024[0]` (logical pw bit 4096,
    FA carry), `pw_x4096[4095]`/`pw_x64[0]` (network), `rdv[0]` on both low
    and signed-high rows;
  - c6@4,096: `pw_x2048[0]` (partial), `pw_x2048[512]`, `pw_x2048[1015]`
    (adder carries), `rdv[0]` on `p09_diag8`, and `rdv[0]` on `p09_bswap`.
- Probe tests are behind Cargo features:
  `backend/crates/om-circuit/tests/p09_probe.rs` (`p09_w8192`),
  `p09_probe_w8192_full.rs` (`p09_w8192_full`), and
  `p09_probe_w4096.rs` (`p09_w4096`).

## Actual proof / workload measurements

Profile: `provable-120`, `--hash sha384`, `--pcs ligerito`, `A=11`,
`I=8`, `O=8`, `max-code-words=1048576`; every `om verify` below returned `OK`.
Times are single-process wall clock on the probe host; RSS is peak KiB.
`guest_low` executes direct `mul` + `mulw`; `guest_full` executes all five
multiply ops and returns a checksum (`exit_code 2465601950545873235`).
Custom C probes (`probes/p09/bench_*.c`) are compiled RV64IM freestanding:
`mul` = one `mul` + one `mulhu`, `div` = one `mul` + one `divu`, `alu` = ALU
loop with no M instructions.

### Layout proof results (same profile)

| layout | workload | padded `T` | proof bytes | wall | RSS KiB | verify |
|---|---|---:|---:|---:|---:|---|
| c7@2,048 | `mul` (`mul+mulhu`) | 512 | 118,662 | 7.40 s | 190,948 | OK |
| c7@2,048 | `div` (`mul+divu`) | 1024 | 147,286 | 6.77 s | 210,584 | OK |
| c7@2,048 | `alu` (text/ALU) | 128 | 86,878 | 6.80 s | 166,000 | OK |
| c6@2,048 baseline | `mul` | 512 | 118,726 | 2.24 s | 111,088 | OK |
| c6@2,048 baseline | `div` | 1024 | 146,054 | 2.39 s | 132,444 | OK |
| c6@2,048 baseline | `alu` | 128 | 88,558 | 2.26 s | 87,880 | OK |
| c6@4,096 DIAG8 | `mul` | 128 | 94,326 | 13.90 s | 301,016 | OK |
| c6@4,096 DIAG8 | `div` | 1024 | 189,990 | 14.58 s | 364,848 | OK |
| c6@4,096 DIAG8 | `alu` | 128 | 93,046 | 15.81 s | 301,184 | OK |
| c5@8,192 low | `mul` | 256 | 147,846 | 36.46 s | 513,604 | OK |
| c5@8,192 low | `div` | 1024 | 237,382 | 38.35 s | 666,436 | OK |
| c5@8,192 low | `alu` | 128 | 117,798 | 34.99 s | 488,620 | OK |
| c5@8,192 full | `mul` | 32 | 88,174 | 86.10 s | 1,029,164 | OK |
| c5@8,192 full | `div` | 1024 | 241,206 | 94.49 s | 1,205,184 | OK |
| c5@8,192 full | `alu` | 128 | 118,118 | 91.79 s | 1,021,500 | OK |
| c5@8,192 low | `guest_low` (`mul+mulw`) | 64 | 95,670 | 41.96 s | 488,648 | OK |
| c5@8,192 full | `guest_full` (all 5) | 64 | 95,462 | 144.53 s | 1,021,640 | OK |

### Per-op trace rows (measured from VM/trace)

| op | production c7@2,048 | c6@4,096 `DIAG8` | c5@8,192 low | c5@8,192 full |
|---|---:|---:|---:|---:|
| `mul` | 93 | 31 | **1** | **1** |
| `mulw` | 29 | 16 | **1** | **1** |
| `mulhu` | 174 | 77 | 174 (macro retained) | **1** |
| `mulhsu` | 177 | 80 | 177 (macro retained) | **1** |
| `mulh` | 180 | 83 | 180 (macro retained) | **1** |
| `div` | 784 | 784 | 784 | 784 |
| `divu` | 772 | 772 | 772 | 772 |
| `rem` | 784 | 784 | 784 | 784 |
| `remu` | 772 | 772 | 772 | 772 |
| `divw` | 786 | 786 | 786 | 786 |
| `divuw` | 774 | 774 | 774 | 774 |
| `remw` | 786 | 786 | 786 | 786 |
| `remuw` | 774 | 774 | 774 | 774 |

### Interpretation / comparison

- **Same-T text/ALU (`T=128`)**: c7@2,048 is 86,878 B / 6.80 s / 166 MiB;
  c6@2,048 is 88,558 B / 2.26 s / 88 MiB; c6@4,096 is 93,046 B (+7.1% bytes,
  1.8× RSS), c5 low 117,798 B (+35.6%, 3.0× RSS), c5 full 118,118 B (+35.9%,
  6.2× RSS). Width buys no `T` on non-M code and pays the fixed gadget rows and
  width/RSS cost.
- **Same-T divider (`T=1024`, `mul+divu`)**: c7 147,286 B / 6.77 s / 211 MiB;
  c6@2,048 146,054 B / 2.39 s / 132 MiB; c6@4,096 189,990 B (+29% bytes, 1.7×
  RSS); c5 low 237,382 B (+61%, 3.2× RSS); c5 full 241,206 B (+64%, 5.7× RSS).
  Division remains the ~772-row macro, so `T` is unchanged and width strictly
  loses.
- **Multiply-heavy (`mul+mulhu`)**: c7/c6@2,048 pad at `T=512`;
  c6@4,096 drops to `T=128` and 94,326 B (−20.5% bytes vs c7 but wall 13.90 s
  vs 7.40 s and RSS 301 MiB vs 191 MiB). c5 low (only `mul` direct) pads at
  `T=256` and 147,846 B (+24.6% bytes vs c7, wall 36.46 s, RSS 514 MiB).
  c5 full (both ops direct one-row) drops to **`T=32`**, 88,174 B (−25.7% bytes
  vs c7), but the fixed Karatsuba gadget costs 86.10 s wall and 1.03 GiB RSS.
  Thus the one-row multiply win is real for padding-heavy multiply-only traces,
  but does not pay for width/RSS globally and does not help divider/non-M code.
- **P-07/P-08 layout-only comparison**: earlier layout-only probes omitted the
  gadget constraint rows; these measurements include the real fixed gadget
  rows and actual proof verification. The actual c5 Karatsuba gadget adds
  6,418 rows/cycle and raises rho to 18 (production rho 16; P-08's hypothetical
  schoolbook full gadget estimate was ~8,256 rows/cycle / rho ~19). The actual
  c6@4,096 DIAG8 adds 1,144 rows/cycle on top of the existing base (rho 17,
  versus P-07's model estimate that replaced the old `pmul8` gadget). The extra
  fixed rows make the actual wide proof bytes/RSS no better than the layout-only
  numbers, reinforcing the P-07/P-08 global-width rejection.

## Divider scope / blocker

The existing restoring macro is preserved for all eight divide/remainder
operations (rows table above) and all signed/word/zero-divisor/MIN÷−1 KATs
still pass under every probe feature. A direct one-row 64-bit divider is
**blocked** by the row-local pw witness budget:

- Supporting capacity model (`probes/p09/divider_capacity.py`, not a circuit
  proof): for each of 64 restoring quotient steps, a ripple borrow/compare
  stage needs 64 borrow witnesses and the conditional remainder selection
  (`ge ? diff : shifted_remainder`) needs 64 AND witnesses; quotient bits are
  linear. That is `64 × (64 + 64) = 8,192` pw witness bits, exceeding the
  c5@8,192 added capacity 6,136 by **2,056 bits** and even the total pw capacity
  6,256 by **1,936 bits** (before any extra control/word-form constraints).
- The 32-bit W-form alone would be ~`32 × (32 + 32) = 2,048` bits and could fit
  a row budget in isolation, but the target is all 13 RV64M ops including the
  64-bit divider family; no partial-only W-form gadget was built or claimed.
- Achieving one-row 64-bit division would need a larger pw reserve/row width or
  a different algebraic/interface construction (e.g. precompute/multi-row
  state); under the current two-read/one-write row interface and c5@8,192
  6,136-bit probe fill, it is capacity-blocked. Division remains the measured
  ~772–786-row macro baseline.

## Files / reproducibility

- Probe circuit/features: `backend/crates/om-circuit/src/circuit.rs`
  (`p09_low`, `p09_kara`, `p09_diag`; Cargo features `p09_w8192`,
  `p09_w8192_full` (implies `p09_w8192`), `p09_w4096`), with forwarding features
  in the workspace crates; all probe fields/constraint blocks are cfg-gated so
  the default build has unchanged FIELDS/Params/LOG_CYCLES and baseline-identical
  stats.
- Probe bytecode modes/schedules: `backend/crates/om-isa/src/bytecode.rs`.
- Probe tests: `backend/crates/om-circuit/tests/p09_probe*.rs`.
- Stats/example and workload/metrics: `backend/crates/om-circuit/examples/p09_stats.rs`,
  `probes/p09/bench_{mul,div,alu}.c`, `probes/p09/guest_{low,full}.S`,
  `probes/p09/results.json`, `probes/p09/divider_capacity.py`.
- No production `Params::default`, `LOG_CYCLES`, `FIELDS`, layout, spec, or
  verifier image pin was changed; the temporary c6@2,048 baseline override was
  reverted. No c8, legacy precompile, metering, or guest-metadata change.
