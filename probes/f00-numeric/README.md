# F-00 numeric spike — soft-float on RV64I strict (no M)

> **Terminology note (2026-12-14).** "Printing" in this file means **number-to-string
> conversion** — `numberToString(x, 10)`, annex A.3. Nothing is printed to a screen or stream.
> The spec renamed the term on 2026-12-14 (Allan: "printing is like convert and output, it's
> confusing"); this probe README keeps the old word in its body as the historical record of the
> measurement, so read it as `numberToString`.

Correctly-rounded binary64 arithmetic in pure integer arithmetic, plus an independent
oracle and a cycle-cost measurement. This is the arithmetic half of the F-00 spike;
`spec/notes/spike-numeric.md` is the report and states what is **not** covered (annex A.3
number-to-string conversion is not implemented).

## Build

```bash
./build.sh /tmp/f00_sf.elf
```

`A=16 I=12 O=8` by default; the script derives the memory map exactly as
`om-fork/guest/Makefile` does. **`M = max(I, O)` decides where the input region starts** —
get it wrong and the guest reads zeros and exits 1 on its input-length guard. (That cost an
hour here; the script now computes it instead of taking it as a parameter.)

## Verify against the oracle

```bash
python3 oracle.py /tmp/f00_sf.elf
```

Expect `30/30` named cases and `315/315` sweep cases bit-for-bit. The oracle implements the
pinned laws from `spec/language/js.md` annex A.2 over Python's exact integers; Python floats
supply the *operation* only, never formatting.

## Measure cycles

**`om run` does NOT prove, but it is NOT memory-free — this file used to claim otherwise and
that claim was wrong.** The runner allocates in proportion to `--max-cycles`: a 4M-cycle run
on an unbounded guest asked for a **1.5 GiB** allocation. On this host (7.6 GB, **no swap**)
that is exactly how `om` got OOM-killed at 17:00 on 2026-12-14. Rules for every probe run:

1. **Cap the process**: wrap with `preexec_fn` setting `RLIMIT_AS` to ~1.2 GB.
2. **Start the budget LOW and bisect UP** (`lo=1`), never start at a generous number.
3. `free -h` first — if available memory is under ~2 GB, skip the run.

`--max-cycles` is a trap threshold, not a padding budget — bisect on it to get an exact count:

```bash
# smallest N for which the guest exits 0
lo=1; hi=2000000
while [ $lo -lt $hi ]; do
  mid=$(( (lo+hi)/2 ))
  if /home/ubuntu/om-fork/target/release/om run --elf /tmp/f00_sf.elf \
       --input /tmp/f00_in.bin --ram-log-words 16 --input-log-words 12 \
       --output-log-words 8 --max-cycles $mid >/dev/null 2>&1; then hi=$mid; else lo=$((mid+1)); fi
done
echo $lo
```

Input format (17 bytes): `[0]` op | `0x80` = also print · `[1..8]` a bits LE · `[9..16]` b
bits LE. Ops: 1 add · 2 sub · 3 mul · 4 div · 5 sqrt · 6 pass-through · 8 `mul128` primitive ·
9 `div128` primitive. Output: 8 raw result bytes (primitives write 16).

## Layout

| File | What |
|---|---|
| `softint.S` | `__muldi3` / `mul128` / `__udivdi3` / `__umoddi3` / `div128` — nothing provides these under `-nostdlib` on RV64I |
| `sf.c` | unpack / pack / add / sub / mul / div / sqrt + the harness `main` |
| `oracle.py` | oracle + driver + the 30 named cases and the 64-pattern sweep |
| `build.sh` | reproducible build with the memory-map derivation |
| `fmt2.c` | **the ANCHORED `numberToString` draft** — interval of x once, closed-form `s`-range per `(k,nn)`, no search. Builds and runs; passes 6/14 named oracle cases. See "Status of the numberToString half" below |
| `fmt.c` | the first, failed attempt — kept for its structural lesson (see below) |

## Status of the numberToString half — UPDATED 2026-12-17

**UPDATED 2026-12-17: `fmt2.c` now passes the gate.** On the RV64I-strict guest:
31/31 `NAMED` oracle cases + 64/64 generated-pattern sweep, with the A.6 round-trip
check passing on every finite pattern. Fixed the four 12-14 defects (NULL remainder
out-param; denormal bounds / 5e-324; decimal_exponent floor; ge_pow10 negative
exponent) plus chunked-division remainder for p not a multiple of 19, s-nearest
selection in wide ranges, and the large-x 17-digit cost (10^p + scaled-bound caching
and incremental decimal step). The 12-14 notes below are kept as history.

**This section supersedes "Status of the printing half" below, which describes only the first
failed attempt.** `fmt2.c` is the anchored design that section asked for, and it is now built,
run and measured.

**It is a working draft, not a finished printer. 6 of 14 named oracle cases pass.**

> Gate note (2026-12-16): `check_print.py`'s `NAMED` list has **31** cases and the property
> sweep has **64** patterns; F-00's gate is **31/31 NAMED + 64/64 sweep**, not just the
> 14-case subset quoted in this 12-14 status block.

| Result | Cases |
|---|---|
| pass | `1.0` `1.5` `100` `1e21` `2^53` `-2.5` |
| fail | `0.5` `0.1` `0.1+0.2` `1e-7` `1e-6` `1/3` (all x<1 — **unbounded**) · `5e-324` → prints `1e-327` (wrong) · `MAX` (traps) |

**Measured cost of the passing cases — much better than the analysis predicted:**

| Case | Cycles |
|---|---:|
| `100` | 107,800 |
| `1.0` | 114,556 |
| `1.5` | 227,698 |

§5 of `spec/notes/spike-numeric.md` modelled the anchored design at **~0.60M** cycles from primitive
costs. The real implementation costs **108k–228k** where it completes — the analytic composite
was **~2.6–5.6× pessimistic**. The f64 cost case is stronger than the report states, not weaker.

**Three defects located, two fixed-adjacent, none fully resolved:**

1. **FIXED — `bi_pow10(p)` returns `1` for `p < 0`** (both `while` loops skip). The n-search's
   `x >= 2^S * 10^(n-1)` therefore degenerated to `x >= 1` for every x < 1, so the loop
   decremented `n` until its guard ran out and no candidate was ever found. Replaced with
   `ge_pow10(x, q)`, exact for negative `q`: `x >= 2^S*10^q  <=>  floor(x/2^S/10^q) >= 1`.
   **This was a real defect but NOT the cause of the x<1 hang** — the hang survived the fix.
   Do not report it as the cause.
2. **OPEN — `cmp_dist` passes `NULL` as `bi_div_pow10`'s remainder out-param** (`fmt2.c:525,528`),
   but `bi_div_pow10` does `bi_zero(r)` unconditionally on its second line. Writing to guest
   address 0 is the `access out of range at 0x0` trap that kills the `MAX` case. Needs a scratch
   `bi` or a NULL-tolerant branch.
3. **OPEN — `5e-324` prints `1e-327`**: a denormal exponent error of exactly 3. The value law for
   denormals (`e = -1074`, no implicit bit) and the n-search estimate disagree. **This is a wrong
   OUTPUT, not a hang** — the failure mode that slips through a passing-harness check.
4. **OPEN — the x<1 hang, source not located.** Ruled out: the n-search (fixed), the k-loop
   (bounded at 17), `bi_div_pow10`'s chunk loop (exits for `p <= 0`). Remaining suspects:
   `render_digits`' `while (!bi_is_zero(&t))` if a quotient fails to shrink, or a `bi_trim` that
   fails to drop a high limb on a value whose top limbs are zero.

**Build it:** `FMT_SRC=fmt2.c ./build.sh /tmp/f00_fmt2.elf`. The cycle-accounting harness
(calls `fmt_f64` alone) is committed as `fmt2_harness.c`; build it with
`./build_probe.sh fmt2_harness.c /tmp/fmt2h.elf fmt2.c` (passes `fmt2.c` as an extra source).
Both scripts take `CLANG=clang-20` (default `clang-20`) — use one compiler for the whole
final cycle table and record its version in `spec/notes/spike-numeric.md`.

**Committed 2026-12-16 as a working draft** (`fmt2.c` + `fmt2_harness.c`) — still fails 8/14
of the earlier hand-picked subset; never treat it as F-00's answer until the 31-`NAMED` +
64-pattern gate passes.

## Status of the printing half (historical — first attempt only)

**`fmt.c` is a failed attempt and is marked as such in its own header.** It tried to keep
the shortest-digits search division-free; it cannot work, and the reason is a real
constraint rather than a bug to fix:

> For a fixed `(n, k)`, "does `s · 10^(n−k)` round to x" is true for `s` in a contiguous
> range and false on **both** sides — an interval indicator, not a monotone predicate.
> A binary search needs monotonicity to decide a direction, so one probe cannot tell you
> which way to move.

`oracle_a3.py` does not hit this because it computes the interval bounds directly, which
requires **dividing by a power of ten** — exactly what the division-free attempt was
avoiding. So a correct printer pays for soft division (~726 cycles each) or soft
multiplication on a path that cannot be made cheap by cleverness. That is a measured
constraint on the printing law, and it is the most useful thing this attempt produced.

The k=1 cases (`1`, `0.1`, `1e+21`, `1e-6`, `1e+23`, `0.000001`) do come out correct;
anything needing k≥2 digits returns `?` or exhausts the cycle budget.

**What a working version needs** (unverified): scale x's mantissa by 10^k once per k with
big-integer multiplication, then compare against the two rounding-interval bounds computed
**once per value** — two comparisons per k instead of a search. Or accept soft division in
the hot path and measure it; printing already runs to hundreds of thousands of cycles, so
the divide may be affordable.

`check_print.py` is the driver that compares the guest's string to `oracle_a3.py`.

## Cost structure — which designs can fit at all

`costprobe.c` measures the four primitives any printer is built from (all validated by the
arithmetic half): `bi_pow10(300)` 212,759 cycles · one 19×19-limb multiply 855,476 · one
mul-by-10 sweep on 2400 bits **22,914** · one `div128` step 846. Against the 2²² ceiling:

| Design | Cycles | Verdict |
|---|---:|---|
| `fmt.c` as written (~255 probes × a big multiply) | ~218M | 52× over — the design cannot fit |
| anchored incremental (bounds once, scale by 10 per k) | ~0.60M | **0.14× — fits** |
| one long division per digit count | ~20.8M | 5× over |

So printing is not inherently over budget; `fmt.c`'s per-candidate big multiply was. The
multiplier dominates all four primitives, which raises the value of the `mul64` precompile.

> **The sweep row was first published as 105,140 and is wrong.** Re-bisecting the same
> binary gives **1,051,404** for op 13 — a dropped digit. Op 13 runs `bi_pow10(720)` once
> and then ten sweeps; the one-time setup (~816k) dominates, and dividing the *whole* op by
> ten smeared it across every sweep. True per-sweep cost on 2400 bits is 38 limbs × 603 ≈
> **22,914**, confirmed directly by `sweepcost.c`. The other three primitives reproduce
> exactly. The conclusion only gets stronger: the anchored design fits at **0.14×**, not
> 0.48×. Full decomposition in `spec/notes/spike-numeric.md` §5.

## Multiply cost and share — measured

`mulcost.c` measures `mul128` against the multipliers these paths actually use. It is
shift-and-add with a *conditional* add, so cost tracks the multiplier's popcount:

| Multiplier | popcount | cycles/call |
|---|---:|---:|
| `0xFEDCBA9876543210` (§3 report constant) | 32 | 690.7 |
| `10^19` (pow10 big step) | 19 | 651.6 |
| `10` (×10 sweep) | 2 | 600.4 |
| all-ones (worst) | 64 | 786.4 |

So §3's **728** is the figure for a generic multiplier, with a measured 600–786 spread by
operand shape — any cost model on it should be read as ±15%. `342 × 728 = 248,976` exceeding
`pow10(300)`'s measured 212,759 is what forced this measurement.

`mulcount.c` counts calls exactly (a separate instrumented binary, never used for timing, so
the published cycle figures stay clean): `pow10(300)` = **342**, `pow10(360)` = 491,
`pow10(720)` = 1,303, schoolbook 19×19 body = 361. **A mul-by-10 sweep is 99.5% multiply**
(16 × 600.4 = 9,606 of a net 9,651, measured by `sweepcost.c`).

That is what sizes `mul64`: printing is *almost entirely* soft-multiply cycles, so the
gadget does not shave a percentage off printing — it replaces nearly all of it.

One trap for whoever extends these probes: a counterfactual "add-only" variant is **not
usable** for measuring a multiply's share. `addonly()` in an earlier draft was folded by
clang into `slli 6` — 64 adds of a value became one shift — so it measured ~125 cycles for
work that should cost thousands and would have produced a meaningless 100%-share claim.
Count the calls and multiply by a measured per-call cost instead.

## The (b2) column — scaled-integer conversion

`b2int.c` measures the **scaled-integer** option (F-00 outcome (b2), "use 1000 to represent
10.00"), which had no measurement at all — every §3 figure is an f64 operation. Its conversion
is structurally different: **print the integer, insert the point**. No shortest-roundtrip search,
no subnormals, no NaN canonicalization, no ties-to-even. Verified correct including zero-padding
(`1000` → `10.00`, not `10.0`).

**The unit is cycles per decimal DIGIT, not per conversion** — one soft `div128` (846 cycles)
per digit dominates, so cost scales with digit count. Measured: 7 digits → net 9,912
(**1,416/digit**); 16 digits across 4 conversions → net 16,571 (**1,036/digit**). Both match
the primitive cost. A 20-digit conversion is ~20–28k cycles.

Against the f64 anchored design (~0.60M cycles) that is **~60× cheaper, 0.24% of the 2²²
ceiling** — a structural saving, because the big-integer arithmetic disappears entirely.

**This does not decide (a) vs (b2).** The f64 path fits at 0.14×, so cost no longer forces the
choice; it is a language-design call (author must track the scale, JSON numbers stop looking
like JS). What it does is make the decision informed instead of blind.

**Trap:** the integer-add case could not be measured — clang folded the 16-iteration add loop
into closed form and the constant vanished from the asm, so it reported baseline (78 = 78).
**No add figure is claimed.** Same shape as the `addonly()` fold recorded above: check that a
measured number is *possible* before trusting it, and count calls rather than building
counterfactuals.

## Notes for whoever picks this up

- `mul128` must shift the **whole** accumulator each iteration; shifting only the high half
  loses `a`'s upper bits and the low half still looks right, which hides the bug.
- `pack()` reads its input as `s · 2^(e−3)` (3 GRS bits below a 53-bit significand). The
  multiply therefore adds `shift + 3` to the exponent, not `shift − 3`.
- The integer sqrt consumes 56 bit-pairs starting at bit **0** of `N`; starting at bit 1
  computes `sqrt(N >> 1)` and can leave the root un-normalised. It only misbehaves on
  subnormals, so a normal-only test will not catch it.
- Denormal `add` is 4–5× a normal one (the normalisation loop walks one bit at a time). A
  count-leading-zeros normalisation would close most of that gap.
