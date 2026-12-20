# P-06 — c=6 64-cycle multiply-fit probe (verdict: INCONCLUSIVE)

**Owner ruling (2026-12-20, after this probe): c7 is required; old c6 `mul64`/`divrem64` precompiles and the 230-row macro are retired and need not be accommodated in the new RV64IM backend.** The formal verdict below remains INCONCLUSIVE as a proof of impossibility; the ruling proceeds with c7.

**Verdict:** **INCONCLUSIVE** — no ≤64-row construction was found under the
strict c6 probe envelope (64 cycles × 120 new witness bits/cycle, no width
expansion, no new component/table), but c6 is **not proven impossible** for
all possible circuits. Schoolbook and straightforward Karatsuba designs are
shown unable to fit; a wider circuit-synthesis search was not done.

## Envelope

c6 is one SIMD instance = **64 cycles**, `NW = 131,072`, committed width
2,048 bits/cycle = 1,920 ordinary fields + 120-bit/cycle `pw` reserve
(`pw64+pw32+pw16+pw8`) + 8 amortized state bits. One full c6 row therefore
offers at most **64 × 120 = 7,680 new witness bits** and **64 register
writes** (64 bits each), with two 64-bit register reads per cycle. The 64
cycles are sequential slots, not parallel lanes.

Baseline measured with the repository VM KAT:

```
cargo test -q --release --manifest-path backend/Cargo.toml -p om-isa mul64 -- --nocapture
mul64 KAT trace cycles = 234   # 230-row macro + 4 setup rows; 5 passed
```

## Candidate accounting

| Candidate | Row / witness result | Fits ≤64? |
|---|---|---|
| Current 8×8-tile schoolbook macro | 230 rows: 14 extraction + 64 `pmul8` tiles + 49 add rows + 98 final-combine + ~5 dispatch. Each `pmul8` uses exactly 120 pw bits (64 partial + 56 carry), so 64 tiles already consume all `64×120 = 7,680` reserve bits and all 64 rows. | **No** — at least 49 add rows (113 rows before extraction/combine) remain; >64. |
| Fused product+accumulate 8×8 tiles (schoolbook) | 64 tile rows could accumulate if each row updated a diagonal accumulator, but all 64 rows are used by tiles; the 15 diagonal sums still need final carry/shift combine into 128 bits (extra rows). Also a row reads only two register ports (`rs1`,`rs2`) while tile operands plus accumulator are three values; no third read/old-rd port exists in the current row interface. | **No construction**; would require a circuit/port redesign and still needs combine rows. |
| Karatsuba on equal-width limbs, 8-bit base | Width grows by one bit per level in unsigned Karatsuba: 64 → operands up to 33 bits → 18 → 10-bit leaves (or 9-bit leaves with different splits); 3^3 = 27 leaves. A 9×9 leaf needs at least 81 partial-product bits + 63 full-adder carry witness bits = **144 bits > 120**, so it needs ≥2 rows; 27×2 = 54 leaf rows plus ≥2 sum rows per internal node (1+3+9 = 13 nodes → ≥26 rows) already gives **≥80 rows**, before product-combine rows. | **No** for this standard Karatsuba accounting. |
| Bit-level/Toom/other packed multiplication circuits | A rough bit-level Karatsuba gate accountant (~1.7k AND + ~2.2k carry bits) is under the 7,680-bit total capacity, so capacity alone is **not** a general impossibility proof. But no row schedule/metadata packing with two reads/one write, register persistence across 64 cycles, or R1CS constraint placement was constructed or verified. | **Not established** (needs synthesis/prototype). |

## What this does and does not prove

- **Does:** in the existing 8×8-tile model, schoolbook needs >113 rows at
  minimum (fused or not, before final combine), and the nominal Karatsuba
  tree widens its leaves past the 120-bit single-row tile budget, giving
  ≥80 rows before final combine. The old 230-row macro is not a fluke of poor
  extraction/combining alone; 64 tiles plus accumulation cannot fit 64 rows.
- **Does not:** prove no ≤64-row circuit exists using a different packed
  bit-level schedule, non-uniform decomposition, ISA macro with different
  register layout/read ports, or a new component/table. Capacity (7,680 new
  witness bits) is not a proven lower bound on multiplication circuit size.
- **Outside this probe's strict envelope:** reusing/gating the 1,920 ordinary
  fields on M rows, adding a new 8×8 product lookup table/committed call
  component, or adding a register read port could change the answer; those
  are separate circuit/component rulings, not the 120-bit/cycle reserve-only
  M macro this probe was asked to check.

## Recommendation

Keep the 2026-12-20 **c=7** ruling for the intended M macro work: it gives a
128-cycle row with 15,360 reserve bits, enough for the known ~64-tile
structure plus slack for accumulation/final combine (target ≤128, goal
64–80 rows). Do **not** claim "c6 cannot hold a multiply for sure" — the
honest statement is: **no ≤64-row construction was found; standard 8×8
schoolbook/Karatsuba accounts fail; c6 remains unproven, and c7 is the
prudent path unless a broader circuit-synthesis/component redesign is
authorized.**
