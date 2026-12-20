# Layout / SIMD-instance selection — c5–c7 × W=2,048–8,192 comparison

**Status:** evidence record for layout selection (2026-12-20). **Owner ruling
2026-12-20(g): production layout is c6@2,048** (64 slots/instance, NW=131,072,
2,048 bits/cycle, 7,680-bit reserve, 0 spare). The prior c7@2,048 ruling is
superseded for production and remains historical probe layout only. This note
records the P-07–P-10 measurements and the reasoning for choosing `c` /
SIMD-instance size.

Terminology used here (see `spec/notes/rv64im-c7.md`): a **slot** is one VM
cycle; a **SIMD instance** packs `2^c` slots into one `NW`-bit witness vector.
`W = NW / 2^c` is committed bits/slot. Avoid “row” (it was used for both).

## Layout arithmetic

Ordinary fields = 1,920 bits/slot; state = 512 bits/instance = `512/2^c`
bits/slot; pw capacity = `W − 1,920 − 512/2^c`.

| layout | c | slots/instance | W | NW | pw bits/slot | 2-slot pw | note |
|---|---:|---:|---:|---:|---:|---:|---|
| c5@2,048 | 5 | 32 | 2,048 | — | — | — | **infeasible**: base fields need 65,792 > 65,536; rounds to NW=131,072 = c5@4,096 |
| c5@4,096 | 5 | 32 | 4,096 | 131,072 | 2,160 | 4,320 | layout arithmetic; exact fill needs split pw fields (2,040 extra/cycle), no circuit built |
| c5@8,192 | 5 | 32 | 8,192 | 262,144 | 6,256 | 12,512 | P-09 actual direct circuits built/tested |
| c6@2,048 | 6 | 64 | 2,048 | 131,072 | 120 | 240 | **production ruling (2026-12-20(g))**; P-09 baseline, existing macros |
| c6@4,096 | 6 | 64 | 4,096 | 262,144 | 2,168 | 4,336 | P-09 DIAG8 and P-10 direct multi-slot built/tested |
| c6@8,192 | 6 | 64 | 8,192 | 524,288 | 6,264 | 12,528 | layout arithmetic; one-slot capacity fits 6,098 pw, but not built/measured |
| c7@2,048 | 7 | 128 | 2,048 | 262,144 | 120 (+4 spare) | 240 (+8) | prior production ruling; historical P-07–P-10 probe layout |
| c7@4,096 | 7 | 128 | 4,096 | 524,288 | 2,172 | 4,344 | P-07 layout proof only; no P-09/P-10 gadget build |
| c7@8,192 | 7 | 128 | 8,192 | 1,048,576 | 6,268 | 12,536 | layout arithmetic only; not built/measured |

Field-add arithmetic for probe builds: c6@4,096 adds `pw_x2048` (2,048) to the
existing 2,040 fields → FIELDS=42; c5@8,192 adds 6,136
(4096+1024+512+256+128+64+32+16+8) → FIELDS=50. c6@8,192 would add 6,144
(4096+2048) → NW=524,288; c7@8,192 also adds 6,144 → NW=1,048,576.

## Actual built circuit slot counts

| row set | c7@2,048 (historical) | c6@2,048 | c6@4,096 DIAG8 | c6@4,096 P-10 direct | c5@8,192 low | c5@8,192 full |
|---|---:|---:|---:|---:|---:|---:|
| `mul` | 93 | 93 | 31 | **4** | **1** | **1** |
| `mulw` | 29 | 29 | 16 | **1** | **1** | **1** |
| `mulhu` | 174 | 174 | 77 | **14** | 174 | **1** |
| `mulhsu` | 177 | 177 | 80 | **17** | 177 | **1** |
| `mulh` | 180 | 180 | 83 | **20** | 180 | **1** |
| div/rem | 772–786 | 772–786 | 772–786 | 772–786 | 772–786 | 772–786 |

- W=2,048 cannot use the wide gadgets: 120 pw/slot cannot hold P-09/P-10
  networks. Its multiply is byte-schoolbook `pmul8` macro expansion:
  8×8 tile (64 partial + 56 carry =120 pw) per slot.
- W=4,096 has 2,168 pw/slot. P-09 built 1,016-pw DIAG8 (one byte diagonal per
  slot: 31/16/77–83). P-10 built the direct 32×32 register-relay gadget
  (1,855 pw, fixed 2,111 rows/cycle): 4/1/14/17/20 slots. P-10's `mul`/`mulw`
  meet 2–4 slots; high ops do not (fixed gadget leaves only193 pw; two-read/one-write
  blocks folding 3–4 products into a combine slot).
- W=8,192 has 6,256/6,264 pw/slot: c5 low64 Dadda (4,033 pw) and c5 full
  Karatsuba (6,098 pw in 6,136 added fields) fit **one slot per multiply op**.
  That is a property of W=8,192, not of c5 specifically; c6/c7@8,192 have the
  same per-slot capacity but were not built/measured.
- Direct divider remains blocked at W=8,192: unrolled restoring model needs
  8,192 pw >6,256 capacity; existing 772–786-slot divider macros stay.

## Measured proof comparison (production `provable-120`, sha384, om verify OK)

All rows for a given workload use the **same guest binary and input**: the P-09
`bench_alu`/`bench_mul`/`bench_div` RV64IM ELFs (P-10 reused the P-09 guests;
the heavy P-07/P-08 probes used the single `p07_bench.elf` and its `.in` files).
Only the circuit/layout build differs. Byte counts below are the probe-time
build values; later compatibility-neutral code changes (F-26.5/F-26.10 ECALL
expansion) shift exact proof bytes slightly (e.g. 2026-12-20 late rerun at c6:
alu 86,190 B, mul 119,270 B, div 149,494 B) while T/output/wall/RSS conclusions
and verify OK hold.

### Text / ALU (`bench_alu`, no M ops; T=128 for every layout)

| layout / circuit | T | proof bytes | wall s | RSS MiB |
|---|---:|---:|---:|---:|
| c7@2,048 prior/historical | 128 | **86,878** | 6.80 | 162.1 |
| **c6@2,048** production | 128 | 88,558 (+1.9%) | **2.26** | **85.8** |
| c6@4,096 DIAG8 | 128 | 93,046 (+7.1%) | 15.81 | 294.1 |
| c6@4,096 P-10 direct | 128 | 96,326 (+10.9%) | 30.72 | 541.3 |
| c5@8,192 low | 128 | 117,798 (+35.6%) | 34.99 | 477.2 |
| c5@8,192 full | 128 | 118,118 (+35.9%) | 91.79 | 997.6 |

Non-M code gets no `T` gain from width; all wide layouts pay fixed gadget
rows/rho. At W=8,192 full, ~75% of each slot is pw multiply capacity that a
text/ALU slot does not need (still committed and constrained).

### Multiply-heavy (`mul` + `mulhu`)

| layout / circuit | T | proof bytes | wall s | RSS MiB |
|---|---:|---:|---:|---:|
| c7@2,048 historical | 512 | 118,662 | 7.40 | 186.5 |
| **c6@2,048 production** | 512 | 118,726 | 2.24 | 108.5 |
| c6@4,096 DIAG8 | 128 | 94,326 | 13.90 | 294.0 |
| **c6@4,096 P-10 direct** | **64** | **89,966** | 30.78 | 533.9 |
| c5@8,192 low | 256 | 147,846 | 36.46 | 501.6 |
| **c5@8,192 full** | **32** | **88,174** | 86.10 | 1,005.0 |

P-10 direct cuts W4,096 T to64 on this workload; c5@8,192 full cuts to32 and
has the smallest bytes, but wall/RSS are much higher. Width pays only here.

### Divide-heavy (`mul` + `divu`), T=1,024 unchanged

| layout / circuit | proof bytes | wall s | RSS MiB |
|---|---:|---:|---:|
| c7@2,048 | 147,286 | 6.77 | 205.6 |
| c6@2,048 | 146,054 | 2.39 | 129.3 |
| c6@4,096 DIAG8 | 189,990 | 14.58 | 356.3 |
| c6@4,096 P-10 direct | 192,566 | 32.01 | 620.4 |
| c5@8,192 low | 237,382 | 38.35 | 650.8 |
| c5@8,192 full | 241,206 | 94.49 | 1,176.9 |

Division is the unchanged 772–786-slot macro; wider slots add fixed
rows/RSS without reducing T.

## Why production is now c6@2,048 (superseding c7@2,048)

**Ruling 2026-12-20(g): production layout c6@2,048**:

- 64 slots/instance, NW=131,072, 2,048 bits/cycle, ordinary 1,920 + 120-bit
  reserve per slot, 512-bit state → 131,072 used, **0 spare/instance**;
  reserve 7,680 bits/instance.
- c6@2,048 matches c7's multiply slot counts (93/29/174–180) with half NW and
  lower rho (15 vs16); measured P-09 probes show **faster wall and lower RSS at
  comparable proof bytes** (multiply-heavy: 2.24 s/108.5 MiB vs 7.40 s/186.5
  MiB; text/ALU: 2.26 s/85.8 MiB vs 6.80 s/162.1 MiB). Thus it is the
  mixed/general performance choice.
- The prior c7@2,048 ruling was chosen for a 128-slot one-instance multiply
  target at fixed narrow width; current high-half macros are 174–180 slots and
  still exceed ≤128, so they span two c7 instances / three c6 instances. The
  multiply target remains ≤128 trace slots (goal64–80) but no longer requires
  one-instance containment; macros may cross 64-slot c6 instances.
- c7@2,048 remains the historical probe layout for P-07–P-10 reports (and its
  probe code features remain available); production default/rollout is F-26.8.

## Why not choose W=4,096 or W=8,192 globally

- **Text/ALU/softfloat:** no `T` gain; W4,096 adds +7–11% bytes and fixed
  row/rho overhead; W8,192 adds ~36% bytes and ~5–6× RSS vs c7 in text probes.
- **Divider:** T unchanged; width increases bytes/RSS; direct divider is
  capacity-blocked at W8,192.
- **Multiply-only:** W4,096 P-10 direct reduces W4,096 `mul+mulhu` T
  512→128/64 and bytes to 89,966; W8,192 c5 full T→32/88,174. The gain is
  real but expensive in wall/RSS and does not transfer to mixed code.
- **c6@4,096 vs c7@4,096:** c7@4,096 could fit DIAG8 high77–83 in one128-slot
  instance and can host the same direct4/1/14/17/20 macro in capacity, but
  NW doubles to524,288 and no actual P-09/P-10 c7@4,096 circuit/proof was
  built. P-07 layout-only measurements showed c7@4,096 slower/higher RSS than
  c6@4,096 at the same T.

## Selection summary

| objective | best measured candidate | caveat |
|---|---|---|
| mixed/text/ALU + low RSS/wall | **c6@2,048 (production ruling)** | same 93/174–180 slots; 1–3 instances |
| prior production rule | c7@2,048 (historical) | chosen for 128-slot multiply target; current macro still >128 |
| middle width W4,096 | c6@4,096 P-10 direct4/1/14/17/20 slots | high ops >4; fixed2,110 rows/cycle,rho18; loses non-M |
| fastest multiply-only T/bytes | c5@8,192 full1-slot Karatsuba | ~76% slot wide waste; huge wall/RSS; divider unchanged; not global |
| divider | unchanged narrow c6/c7 772–786 slots | direct one-slot divider blocked at8,192 pw >6,256 |

Evidence: `spec/notes/p07-width-layout-probe.md`,
`spec/notes/p08-w8192-two-row-probe.md`, `spec/notes/p09-wide-row-m-circuit.md`,
`spec/notes/p10-w4096-multislot-report.md`; machine data in
`probes/p07/layout_results.json`, `probes/p08/results.json`,
`probes/p09/results.json`, `probes/p10/results.json`.
