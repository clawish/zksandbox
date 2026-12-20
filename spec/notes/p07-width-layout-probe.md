# P-07 — c/W width layout probe (W=2,048 vs 4,096) — report

**Status:** DONE 2026-12-20 — probe/gate only; no production layout change.
**Verdict:** **`WIDTH_LOSES`** for a global W=4,096 layout. Keep the committed
`c7 @ 2,048` layout. The wide-multiply feasibility target of ≤2 cycles was
**not met**; the best built schedule is 77–83 trace cycles for the high-half
M ops and 31/16 for `mul`/`mulw` (still a large improvement over 174–180,
but not free).

## Result in one paragraph

At `W=4,096` the extra witness capacity makes a real packed 8-lane diagonal
multiply gadget possible: one row takes 1,016 `pw` bits (max) and computes one
complete byte-diagonal sum, reducing high-half multiply macros from
**174/177/180** to **77/80/83** trace rows, `mul` 93→31, `mulw` 29→16. That
cuts a multiply-heavy workload enough to cross a power-of-two padding boundary
(`T` 65,536→32,768 in the measured C probe). But at fixed `T`, width 4,096 costs
+17–24% proof bytes and +17–35% prover RSS under the production `provable-120`
profile, and the wide gadget additionally increases `s1` rows/cycle from about
399 to about 1,358 (rho +2) — not included in the layout numbers below. For
text/ALU workloads `T` does not move at all, so they pay the full cost. For
multiply-heavy workloads the halved `T` roughly cancels the wider layout:
measured production proxy at `T=32,768` wide is **385,214 B / 4.96 s / 291,484 KiB**
versus narrow `T=65,536` **383,982 B / 6.66 s / 263,328 KiB** (proof bytes
+0.3%, RSS +11%, wall −25%, and that is before the wide gadget's extra
constraint rows). Global widening is not justified by this probe.

---

## Layout arithmetic (probe cases)

`c = log2(cycles per SIMD instance)`, `W = NW / 2^c` committed bits/cycle.
Existing ordinary fields stay 1,920 bits/cycle and state 512 bits/instance.
For W=4,096 the maximum per-cycle `pw` capacity before spare decisions is:

- c6: `4096 − 1920 − 512/64 = 2,168` bits/cycle
- c7: `4096 − 1920 − 512/128 = 2,172` bits/cycle
- c5 control: `4096 − 1920 − 512/32 = 2,160` bits/cycle

| case | c | cycles/instance | W | NW | measured? |
|---|---:|---:|---:|---:|---|
| A narrow c6 | 6 | 64 | 2,048 | 131,072 | yes |
| B wide c6 | 6 | 64 | 4,096 | 262,144 | yes |
| C current c7 | 7 | 128 | 2,048 | 262,144 | yes |
| D wide c7 | 7 | 128 | 4,096 | 524,288 | yes |
| E wide c5 control | 5 | 32 | 4,096 | 131,072 | **not built**; one added 2,048-bit field overshoots the power-of-two NW (it gives NW=262,144); exact 4,096 W at c5 would need split pw fields totalling 2,040 bits/cycle (1024+512+256+128+64+32+16+8) and is not needed for the verdict |

For the measurements, a probe-only `pw_wide` field (2,048 bits/cycle, one
segment) was added to model W=4,096; this models the committed-column cost
only. It was reverted; production fields/layout are unchanged. Probe binaries
were built for A–D; VK bytes are layout-independent (same vk keygen digest
across A–D), and each proof verified with its matching binary.

## Workload probes

Custom RV64IM C guest `p07_bench.elf` and `p07_float.elf` (both under the same
A=20/I=12/O=8 guest ABI, test profile unless noted). Exact executed cycles were
found by binary-searching `om run --max-cycles`.

| probe | what it represents | iterations | exact cycles (narrow) | padded T narrow |
|---|---|---:|---:|---:|
| m0 | tiny/one-step | 1 | 123 | 128 |
| m1 / m1big | text/byte-mix style, no M | 100 / 3,200 | 1,921 / 57,721 | 2,048 / 65,536 |
| m2 / m2big | dense ALU/arithmetic, no M | 100 / 3,200 | 1,125 / 32,125 | 2,048 / 32,768 |
| m3 / m3big | multiply-heavy: `mul` + `mulhu` per iter | 20 / 160 | 5,582 / 43,802 | 8,192 / 65,536 |
| m4 / m4big | numberToString-like: `mul` + `divu` per iter | 10 / 40 | 8,815 / 34,885 | 16,384 / 65,536 |
| f5 | softfloat add/mul/div workload (current `softint.S` loops) | 2 | — | 4,096 |

The softfloat path in the current image links `softfloat.c` and `softint.S`
(it is not using the new M macros until F-26.6); it is therefore an unchanged
non-M case for this probe, included for the float/Arithmetic case check.

## Measured layout cost

### Production profile (`provable-120`, sha384, test-sized A=20 target)

| case | T | proof bytes | wall s | RSS KiB |
|---|---:|---:|---:|---:|
| ok fixture c6 narrow | 256 | 95,606 | 2.38 | 204,796 |
| ok fixture c6 wide | 256 | 118,262 (+23.7%) | 2.37 | 212,608 (+3.8%) |
| ok fixture c7 narrow | 256 | 96,310 | 9.14 | 273,556 |
| ok fixture c7 wide | 256 | 119,462 (+24.0%) | 9.22 | 297,320 (+8.7%) |
| m1big A c6 narrow | 65,536 | 383,982 | 6.66 | 263,328 |
| m1big B c6 wide | 65,536 | 448,926 (+16.9%) | 7.12 (+6.9%) | 345,460 (+31.2%) |
| m2big A c6 narrow | 32,768 | 331,582 | 4.77 | 240,144 |
| m2big B c6 wide | 32,768 | 385,214 (+16.2%) | 4.96 (+4.0%) | 291,484 (+21.4%) |

At fixed `T`, production-profile width overhead is **17–24% proof bytes**;
prover RSS rises **+17–31%**; wall rises modestly (or is flat at tiny T).

### Test profile (broader sweep; same host, single-process timings)

c6 narrow → c6 wide, selected rows:

| workload | T | bytes narrow → wide | RSS KiB narrow → wide |
|---|---:|---:|---:|
| m1 text (100) | 2,048 | 33,590 → 36,022 (+7.2%) | 215,316 → 252,268 |
| m2 ALU (100) | 2,048 | 33,302 → 36,358 (+9.2%) | 214,516 → 254,976 |
| m3 mul (20) | 8,192 | 38,766 → 40,174 (+3.6%) | 217,340 → 256,552 |
| m4 mul+div (10) | 16,384 | 40,990 → 43,278 (+5.6%) | 228,980 → 270,704 |
| f5 softfloat (2) | 4,096 | 37,542 → 37,694 (+0.4%) | 217,072 → 254,912 |
| m1big text (3,200) | 65,536 | 47,470 → 50,974 (+7.4%) | 255,196 → 345,584 |
| m4big mul+div (40) | 65,536 | 47,966 → 50,446 (+5.2%) | 250,528 → 376,724 |

c7 narrow → c7 wide on the same rows is qualitatively the same (e.g. f5:
37,350→38,222 B, 309,928→388,960 KiB; m1 T2,048: 33,590→35,878 B,
304,052→355,440 KiB), and c7 is 2–4× slower wall with larger RSS than c6 at
these sizes. If width is ever revisited, **c6@4,096 dominates c7@4,096** in
these samples (same or lower bytes/RSS, much faster wall; c6@4,096 has the
same NW=262,144 as current c7@2,048).

## Wide multiply prototype (`probes/p07/wide_mul_probe.py`)

Probe-level reference schedule + constraint model (not production integrated):

- **Prep:** one `bswap` gadget row (reads 64-bit B, writes byte-reversed B,
  64 linear constraints, 0 pw bits) then for each diagonal k a byte shift of R:
  - k=0..6: `R >> 8*(7-k)` = 7 shifts; k=7: R itself;
  - k=8..14: `R << 8*(k-7)` = 7 shifts; total 14 shift rows.
  - Lane i of a diag row then contains `a_i` (from A) and `b_{k-i}` (from V).
- **Gadget:** one fixed 8-lane `pmul8diag` row per diagonal. Each lane does an
  8×8 tile; the Dadda/Wallace network reduces all 8×64=512 partial products to
  a 19-bit diagonal sum: **512 partial + 504 carry = 1,016 pw bits**, max per
  row; this fits B's 2,168 bits/cycle with 1,152 spare. (Active-only ideal
  lanes would total 4,096 partial + 3,966 carry = 8,062 pw bits across all 15
  diagonals; the fixed 8-lane template commits 15×1,016 = 15,240 pw bits.)
- **Constraint rows:** fixed gadget = 512 partial + 504 adder + 19 sum bits
  + 45 zero-high-bit results = **1,080 s1 rows/cycle**. Add the bswap 64 rows:
  replacing the old `pmul8` gadget (185 rows/cycle), base `s1` is
  `399 − 185 + 1,080 + 64 = 1,358 rows/cycle`. Per instance this is
  `1,358×64+2 = 86,914` (c6, rho 17 vs baseline 15) or
  `1,358×128+2 = 173,826` (c7, rho 18 vs baseline 16). These extra rows are
  **not** in the layout measurements above, so real wide-layout proofs will be
  worse than the reported layout numbers.
- **Schedule rows** (including bswap, shifts, diag, existing 46-row combine,
  and final copy/sign tails):

| op | narrow (current) | W=4,096 diag prototype | ratio |
|---|---:|---:|---:|
| `mul` | 93 | **31** = 1 bswap + 7 shifts + 8 diag + 14 low-combine + 1 result | 3.0× fewer |
| `mulw` | 29 | **16** = 1 + 4 shifts + 4 diag + 6 low-combine + 1 addiw | 1.8× fewer |
| `mulhu` | 174 | **77** = 1 + 14 + 15 diag + 46 combine + 1 | 2.26× fewer |
| `mulhsu` | 177 | **80** = 1 + 14 + 15 + 46 + 4 sign/tail | 2.21× fewer |
| `mulh` | 180 | **83** = 1 + 14 + 15 + 46 + 7 sign/tail | 2.17× fewer |

**Model checks:** 15 diagonals ×113 edge/random vectors = **1,695 KAT
checks** pass (`mul8diag` Dadda sums equal integer diagonal sums); corrupting
bit indices 0,1,511 (partial), 512,700,1000,1015 (carry) each yields a
rejected witness. The Python model uses local constraint equations, not the
production `om-circuit` verifier; no production gadget/flag was committed.

**Not 2 cycles:** two rows at W=4,096 have at most `2×2,168 = 4,336 pw bits`
(c6; `2×2,172 = 4,344` c7). A byte-tile/schoolbook implementation needs
4,096 partial-product bits plus at least ~3,966 carry witnesses for the full
64×64 product (our active-only Dadda total is 4,096+3,966=8,062), so the
byte-tile family cannot fit in two rows. A Karatsuba/Toom/bit-level gadget
would have to reduce the partial-product count below 4,336 total witness bits;
none was built or verified here, so 2 cycles is **not established impossible**,
only **not supported by this prototype**.

### Predicted T effect on the workload probes

| probe | narrow exact cycles / T | wide schedule exact cycles / T | effect |
|---|---:|---:|---|
| m1 / m1big text | 57,721 / 65,536 | unchanged (no M) / 65,536 | T=0 gain |
| m2 / m2big ALU | 32,125 / 32,768 | unchanged / 32,768 | T=0 gain |
| m3 mul (20) | 5,582 / 8,192 | 2,402 / 4,096 | T halves |
| m3big mul (160) | 43,802 / 65,536 | 18,362 / 32,768 | T halves |
| m4 mul+div (10) | 8,815 / 16,384 | 8,195 / 16,384 | **T unchanged** (3 cycles over 8,192 boundary) |
| m4big mul+div (40) | 34,885 / 65,536 | 32,405 / 32,768 | T halves (boundary-sensitive) |
| f5 softfloat | 4,096 | unchanged now (softint loops, no M) | T=0 gain until F-26.6 |

m3 per-iteration cycle count narrow→wide is 273→114; m4 is 869→807 because
division stays on the existing ~772-row macro. Padding sensitivity is very
large around power-of-two boundaries (m4 n=10 stays 16,384 despite 620 cycles
saved).

**Net comparison on the multiply-heavy case:** production proxy c6 wide at
T=32,768 (385,214 B, 4.96 s, 291,484 KiB) versus c6 narrow at T=65,536
(383,982 B, 6.66 s, 263,328 KiB). Before the added wide-gadget rho cost this is
about **proof bytes equal (+0.3%)**, **wall 25% faster**, **RSS 11% higher**;
on all non-M/text cases width is strictly worse. On current c7, width adds
+24% bytes and +9% RSS at T=256; on c6 at T=65,536 +16.9% bytes and +31% RSS.
The added gadget constraints (rho +2) only worsen the wide side.

## Follow-up: c5 @ W=8,192 (measured after owner question)

For a c5 instance, `NW = 8192 × 32 = 262,144` — the same instance column count
as current c7@2,048 and c6@4,096. Per-cycle pw capacity is
`8192 − 1,920 − 512/32 = 6,256 bits/cycle`; two rows hold 12,512 pw bits, so
the ~8,062-bit schoolbook lower bound *does* fit by raw capacity (a new 2-row
all-64-pair gadget was not built). The exact W=8,192 fill is 6,136 extra pw
bits/cycle, which must be split across power-of-two fields; a probe-only
single 4,096-bit `pw_wide` field already gives the same committed `NW=262,144`
(with 2,040 bits/cycle still spare), which is sufficient to model the layout's
committed-width proof cost (segment count is one lower than a full split).

Measured production `provable-120` (same keys/workloads as above):

| case | T | c5 W8192 proof bytes | wall s | RSS KiB |
|---|---:|---:|---:|---:|
| ok fixture | 256 | 146,582 | 1.04 | 205,944 |
| m1big text | 65,536 | 467,878 | 7.05 | 584,212 |
| m2big ALU | 32,768 | 440,958 | 3.80 | 319,680 |

Compared with c6@4,096: T=256 bytes +24.0%, RSS −3.1%, wall much faster at
tiny T; T=65,536 bytes +4.2%, RSS +69%; T=32,768 bytes +14.5%, RSS +9.7%,
wall −23%. Compared with c6@2,048 narrow at T=65,536: bytes +21.9%,
RSS +122%. Proof size and memory therefore get still worse at W=8,192; the
c5 partition buys fast wall at tiny T but does not change the width verdict.

## Verdict and recommendation

**`WIDTH_LOSES`** — do not double the global committed width to W=4,096 and do
not change the current c7@2,048 ruling on this evidence. The wide multiply
schedule is a useful feasibility result (77–83 rows high, 31/16 low; still not
2 cycles), but its padding win is limited to M-heavy traces, is boundary
sensitive, and requires a wider row plus a heavier constraint system; the
common text/tiny/softfloat paths pay 17–24% more proof bytes and 17–35% more
prover RSS for no T gain.

Side observations for the owner (not a P-07 layout ruling):
- At the same T, c6@2,048 is materially faster and lower RSS than current
  c7@2,048 on this host/test profile; c6@4,096 also dominates c7@4,096.
- If width is ever revisited, the cleaner comparison is **c6@4,096** (same
  NW=262,144 as current c7@2,048) vs c6@2,048, not c7@4,096.
- The wide multiply prototype's 77–83 rows are within c7's 128-cycle capacity
  and within the 64–80 design goal except signed tails (mulhu 77, mulhsu 80,
  mulh 83), if a future wide backend is ever authorized. No production change
  is made here.

## Evidence / reproducibility

- Model + KAT: `probes/p07/wide_mul_probe.py` (`python3 ... --json`).
- Recorded measurement matrix: `probes/p07/layout_results.json`.
- Probe-only layout patch: added one 2,048-bit/cycle direct field
  `pw_wide` (changed `FIELDS` length 41→42) and set c=6/7 in the three layout
  constants (`om-circuit` Params default, `om-protocol::keygen`, `om-format`);
  rebuilt four probe binaries, ran proofs, then reverted all production
  sources. No spec, vector, image, or field change was committed.
- Host: 4 cores, 7.6 GiB RAM, no swap; peak measured RSS below 500 MiB; no OOM.
  Production-profile evidence is limited to the small `ok` fixture
  (T=256) and two larger custom probes (T=65,536 and T=32,768); heavier
  production image proofs (A=24 JS image) were not attempted in this probe.
