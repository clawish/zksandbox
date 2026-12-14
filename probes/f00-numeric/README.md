# F-00 numeric spike — soft-float on RV64I strict (no M)

> **Terminology note (2026-12-14).** "Printing" in this file means **number-to-string
> conversion** — `numberToString(x, 10)`, annex A.3. Nothing is printed to a screen or stream.
> The spec renamed the term on 2026-12-14 (Allan: "printing is like convert and output, it's
> confusing"); this probe README keeps the old word in its body as the historical record of the
> measurement, so read it as `numberToString`.

Correctly-rounded binary64 arithmetic in pure integer arithmetic, plus an independent
oracle and a cycle-cost measurement. This is the arithmetic half of the F-00 spike;
`docs/spike-numeric.md` is the report and states what is **not** covered (annex A.3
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

`om run` executes without proving, so memory is not a constraint. `--max-cycles` is a trap
threshold, not a padding budget — bisect on it to get an exact count:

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

## Status of the printing half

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
> 0.48×. Full decomposition in `docs/spike-numeric.md` §5.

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
