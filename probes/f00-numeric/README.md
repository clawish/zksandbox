# F-00 numeric spike — soft-float on RV64I strict (no M)

Correctly-rounded binary64 arithmetic in pure integer arithmetic, plus an independent
oracle and a cycle-cost measurement. This is the arithmetic half of the F-00 spike;
`docs/spike-numeric.md` is the report and states what is **not** covered (annex A.3
printing is not implemented).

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
mul-by-10 sweep on 2400 bits 105,140 · one `div128` step 846. Against the 2²² ceiling:

| Design | Cycles | Verdict |
|---|---:|---|
| `fmt.c` as written (~255 probes × a big multiply) | ~218M | 52× over — the design cannot fit |
| anchored incremental (bounds once, scale by 10 per k) | ~2.0M | **0.48× — fits** |
| one long division per digit count | ~20.8M | 5× over |

So printing is not inherently over budget; `fmt.c`'s per-candidate big multiply was. The
multiplier dominates all four primitives, which raises the value of the `mul64` precompile.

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
