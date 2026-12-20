# P-08 — W=8,192 two-row multiply probe (c5 vs c6) — report

**Status:** DONE 2026-12-20 — probe/gate only; no production layout or gadget change.
**Follow-up:** actual circuit implementation/validation of direct wide-row M instructions is tracked separately in **P-09** (`tasks/probe/P-09-tasks.md`); P-08 remains a layout + Python-model probe.
**Verdict:** **`TWO_ROW_BLOCKED`** under the current macro interface (two
register reads + one 64-bit write per cycle, slot-local gadgets, arbitrary
SIMD-instance alignment), and **`CURRENT_BETTER`** globally: neither c5@8,192
nor c6@8,192 beats the current c7@2,048/narrow layouts on mixed text/ALU
workloads. Among the two wide candidates, **c5@8,192** is faster and lower-RSS
than c6@8,192 (same proof size within <1%). No 2-row multiply gadget was
integrated or proven; KAT/capacity evidence is probe-level only.

## 1. Raw capacity at W=8,192

Ordinary fields = 1,920 bits/cycle; state = 512 bits/instance. With
`W = NW / 2^c = 8,192`:

| | c5 | c6 |
|---|---:|---:|
| cycles/instance | 32 | 64 |
| NW (bits/instance) | 262,144 | 524,288 |
| state amortised | 16 bits/cycle | 8 bits/cycle |
| usable pw/cycle | 6,256 | 6,264 |
| pw in two cycles | 12,512 | 12,528 |
| pw in one cycle | 6,256 | 6,264 |

**Full 64×64→128 byte-schoolbook Dadda model** (`probes/p08/two_row_probe.py`,
all 64 byte-pairs):
- **4,096 partial bits**
- **4,032 carry witnesses**
- **8,128 pw bits total**
- 128 result rows; fixed gadget **8,256 `s1` rows/cycle** (partials + adders +
  result rows), before any gating/ordinary rows. A row cannot hold this
  network at W=8,192 (8,128 > 6,256/6,264), but **two-row aggregate capacity
  is sufficient**: 12,512/12,528 > 8,128.

**Low64-only network** (mod 2^64, dropping carry out of bit 63):
- 2,080 partial bits, 1,953 carry witnesses → **4,033 pw bits**
- 64 result rows; **4,097 `s1` rows/cycle**
- Fits **one row** at either c5 or c6 W=8,192.

**Model checks:** `probes/p08/two_row_probe.py` ran 88 edge/random pairs (full
product `== a*b`, low product `== (a*b) mod 2^64`) with the Dadda equations
checking; corrupting representative partial and carry bits was rejected for
both full and low networks. This is a probe model, not `om-circuit::check`.

## 2. Why 2 rows is blocked by the interface, not capacity

The capacity arithmetic above says two rows could store the 8,128 pw bits. A
valid 2-row **macro** must still satisfy the circuit's row interface:

1. Each cycle reads at most **two 64-bit registers** and writes **one 64-bit
   register**.
2. A high-half multiply needs both A and B (128 input bits) and the lower
   contribution/carry (or a shared partial result) to produce the high 64 bits.
3. If row 0 passes an intermediate in a register, row 1 can read that
   intermediate plus only **one** of A/B — it loses one operand. A single
   64-bit intermediate cannot carry a 64-bit operand plus a nontrivial
   computed contribution. Reading the intermediate and both A and B would need
   a third read port.
4. Passing the lower network's carry through **cross-slot pw witnesses** would
   avoid the third register read only if the two rows are in the same SIMD
   instance and the gadget templates are allowed to reference `pw(...,t-1)`.
   The current gadget templates are slot-local; and a 2-row macro has no fixed
   alignment guarantee, so at an instance boundary (slot 31→32 for c5, slot
   63→64 for c6) the two rows are in separate R1CS instances and cannot share
   witness columns. No padding/alignment rule exists to prevent that.
5. Therefore the bounded 2-row search found **no legal register-only or
   cross-boundary construction**. This is an interface/architecture blocker,
   not a claim that every possible algebraic decomposition is formally
   impossible.

**Lowest interface-safe fallback considered (not built): 3 rows.** Row 0 and
row 1 both read A and B and compute two independent 64-bit partial functions
of the high result; row 2 reads those two virtual registers and combines them
into the high output. This avoids cross-row witness access and works across
instance boundaries via the register file, but it is **3 trace rows**, not 2,
and would need its own constraint/KAT proof. No production or probe-circuit
implementation of that 3-row scheme was built here.

If a full network were instantiated as a fixed per-cycle gadget, its 8,256
`rows/cycle` would raise `s1` rows/cycle from ~399 to ~8,470 (including
ordinary rows), per-instance padded rho ~19 at c5 and ~20 at c6 — far beyond
the existing circuit. This cost is why a hypothetical 2-row target cannot be
judged from pw capacity alone.

## 3. Measured layout costs — production `provable-120`

Probe-only one 4,096-bit `pw_wide` field modelled the committed NW for c5 and
c6 at W=8,192 (c5 NW=262,144, c6 NW=524,288; spare capacity covers the exact
split-field fill). All production layout source changes were reverted.

| workload | T | c6@2,048 narrow | c6@4,096 (P-07) | c5@8,192 | c6@8,192 |
|---|---:|---:|---:|---:|---:|
| ok fixture | 256 | 95,606 B / 2.38 s / 204,796 KiB | 118,262 / 2.37 / 212,608 | **146,582 / 1.04 / 205,944** | 146,710 / 2.50 / 246,076 |
| m2big ALU | 32,768 | 331,582 / 4.77 / 240,144 | 385,214 / 4.96 / 291,484 | **440,958 / 3.80 / 319,680** | 443,454 / 5.56 / 426,632 |
| m1big text | 65,536 | 383,982 / 6.66 / 263,328 | 448,926 / 7.12 / 345,460 | **467,878 / 7.05 / 584,212** | 465,878 / 9.35 / 600,740 |

(`ok`=T=256, `m2big`=T=32,768, `m1big`=T=65,536; bytes / wall / RSS.)

- c5@8,192 vs c6@8,192: proof bytes within <1%; c5 is faster at T=256/32k/65k
  and lower RSS (esp. m2big 320 vs 427 MiB). **c5 is the better wide point.**
- c5@8,192 vs c6@4,096: proof bytes **+24.0%** at T=256, **+14.5%** at
  T=32,768, **+4.2%** at T=65,536; RSS **+69%** at T=65,536.
- c5@8,192 vs current c6@2,048: proof bytes **+53.3% / +33.0% / +21.9%** at
  the same three T values; RSS **+122%** at T=65,536. Tiny-T wall is much faster
  (1.04 s vs 2.38 s), but bytes/RSS are worse.
- At T=2,048 (m1), c5@8,192 measured **242,302 B / 1.33 s / 218,488 KiB**.

## 4. Workload projection if a 2-row gadget existed (not built)

Using the modeled low/mul row and high/2-row row counts:
- `mul` low network can be **one row** (4,033 pw ≤ 6,256/6,264); `mulhu` high in
  the hypothetical 2-row scheme.
- m3big (160×(mul+mulhu)): narrow 43,802 cycles / T=65,536 → hypothetically
  ≈1,562 cycles / **T=2,048** (32× drop); at T=2,048 c5@8,192 is
  242,302 B vs narrow T=65,536 383,982 B (a real multiply-only win if the
  interface somehow allowed it).
- m4big (mul+divu): division (~772 rows) and its 774-row macro dominate; savings
  only mul's rows → ~31,282 cycles, T=32,768 (2× drop). c5@8,192 at T=32,768 is
  440,958 B vs current narrow T=65,536 383,982 B → **still 14.8% worse**;
  width requires roughly a 4× T drop to pay for itself.
- text/ALU/softfloat (`m1`, `m2`, f5): **T unchanged**, so c5@8,192 pays
  +21–53% proof bytes and up to +122% RSS for zero benefit.

## 5. Recommendation

- **Do not adopt c5@8,192 or c6@8,192 for the global backend.** Current
  c7@2,048 (and the measured c6@2,048 baseline) remains better for mixed
  workloads; c5/c6@8,192 are worse at fixed T and do not change the verdict
  `CURRENT_BETTER`.
- **Do not pursue the 2-row schoolbook path under the current macro interface**
  without an explicit architecture change (third read port/intermediate state,
  cross-slot constraints with alignment, or a new precompile ABI/state scratch
  field). The capacity is enough; the row interface is the blocker.
- If multiply-only acceleration is later pursued, **c5@8,192 is the preferred
  wide point** over c6@8,192, and a real 3-row register-only decomposition or a
  single-row Karatsuba-class network would need a separate probe with actual
  circuit KAT/proof evidence. It still must beat current proof bytes/RSS on
  non-M workloads; c5@8,192 currently does not.

## Evidence

- Probe model + KAT/corruption checks: `probes/p08/two_row_probe.py`
- Measurements/model JSON: `probes/p08/results.json`
- P-07 width measurements: `spec/notes/p07-width-layout-probe.md`,
  `probes/p07/layout_results.json`
- Baseline production measurements: c6@2,048 and c6@4,096 from P-07; c5/c6@8,192
  measured on this host with the same `ok`, `m1big`, `m2big` production
  `provable-120` fixtures and probe-only layout builds. No JS A=24 full-image
  or heavy T>65,536 proofs attempted.
