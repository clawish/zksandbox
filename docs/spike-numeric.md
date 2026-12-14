# F-00 — numeric-law spike: measured report

**Status: PARTIAL.** The arithmetic half is implemented, oracle-verified and measured. The
printing half (annex A.3) was **attempted and does not work** — but the attempt produced a
real constraint about what any correct printer must pay (§5). The go/no-go question F-00
exists to answer is therefore still open.

Built and measured 2026-12-14 on this machine. Source: `probes/f00-numeric/`.

---

## 1. What was built

| File | What |
|---|---|
| `softint.S` | 64×64→128 multiply (`__muldi3`, `mul128`) and 64-bit divide (`__udivdi3`, `__umoddi3`, `div128`) in shift-and-add / shift-and-subtract assembly. RV64I has no M, so nothing provides these under `-nostdlib` |
| `sf.c` | Correctly-rounded binary64 `add` / `sub` / `mul` / `div` / `sqrt` in integer arithmetic — round-to-nearest-ties-to-even, NaN canonicalised to `0x7FF8000000000000`, ±0 preserved, subnormals handled (annex A.2) |
| `oracle.py` | Independent from-spec oracle + driver. Python floats supply the *operation* result only; nothing about formatting is delegated |
| `build.sh` | Reproducible build; derives the memory map exactly as `guest/Makefile` does |

Target: RV64I strict, no M, `-O2 -nostdlib -ffreestanding -fno-builtin`, clang-14 + ld.lld-14.
Executed with `om run` (no proving) on open-magnetar's fork; cycle counts by bisecting
`--max-cycles`, the method validated earlier against upstream `fib`.

## 2. Correctness — the oracle agreement

| Suite | Result |
|---|---|
| Named float-edge cases (the 20 from WORK-ORDER §4, plus 10 multiply/sqrt cases added because the original list exercised no `mul`) | **30 / 30 bit-for-bit** |
| Property sweep — 64 pinned bit patterns × 5 operations | **315 / 315 bit-for-bit** |

The sweep's patterns include ±0, the smallest and largest subnormals, `MAX_VALUE`,
`MIN_VALUE`, ±Infinity, NaN, powers of two, and random words from a fixed seed.

Four bugs were found and fixed by this cross-check, not by inspection: the accumulator in
the multiply never shifted its low half (high bits lost), the multiply's normalisation
threshold was off by one bit, its exponent off by six, and the sqrt's bit-pair offset
started at bit 1 (computing `sqrt(N >> 1)`). The last one only showed on subnormal inputs.
**The oracle earned its keep — every one of those was wrong in a way that looked plausible.**

## 3. Measured cycle costs

Baseline (pass an argument through and write 8 bytes): **124 cycles**. Net figures are
total minus that baseline, so they are the operation's own cost including its unpack/pack.

| Operation | Case | Total | Net |
|---|---|---:|---:|
| add | 0.1 + 0.2 | 245 | **121** |
| add | MAX + MAX (overflow to ∞) | 231 | 107 |
| add | smallest denormal + itself | 683 | **559** |
| sub | 1.0 − 0.5 | 262 | 138 |
| mul | 1.5 × 2.25 | 845 | **721** |
| mul | 0.1 × 0.2 | 920 | 796 |
| mul | MAX × MAX | 991 | 867 |
| div | 1 / 3 | 949 | **825** |
| div | MAX / 2 | 991 | 867 |
| div | 1 / −0 (immediate ∞) | 192 | 68 |
| sqrt | √2 | 1,615 | **1,491** |
| sqrt | √MAX | 1,663 | 1,539 |
| sqrt | √smallest denormal | 1,812 | 1,688 |
| primitive | 64×64→128 soft multiply | 852 | **728** |
| primitive | 64-bit soft divide | 850 | **726** |

**Soft multiply ≈ 728 cycles** for this shift-and-add implementation. The code agent's
figure was 522 for a tighter 64×64 loop returning 64 bits; mine returns both halves, so the
same order with the extra carry handling. Either way the number is *hundreds* of cycles for
one multiply — which is what sizes the `mul64` precompile (zksandbox.md §3.6, Tier 1).

**Denormal addition costs 4–5× a normal addition** (559 vs ~110–140). That is the
normalisation loop walking a subnormal up to 2^52, one shift at a time. A script doing
subnormal arithmetic pays visibly more; a table-driven or count-leading-zeros normalisation
would close most of the gap. Worth noting as a known cost, not a blocker.

**sqrt is the most expensive** at ~1,500–1,700 cycles: 56 iterations of restoring
bit-by-bit integer square root. A Newton iteration with a good initial estimate would be
several times cheaper, at the price of a proof that it is correctly rounded.

## 4. The go/no-go question — half answered

F-00 asks whether f64 arithmetic plus printing is affordable on RV64I without M. What the
measurements support:

- **Arithmetic is affordable.** 110–870 cycles per operation, 1,500–1,700 for sqrt. Against
  a 2^22-cycle ceiling (~4.2M) a script can afford thousands of float operations. The
  worry was never a single op; it is the *print* path, which needs multi-precision integers
  and many multiplies.
- **The multiply is the lever.** At ~730 cycles per soft multiply, any path that does
  hundreds of multiplies costs hundreds of thousands of cycles. That is exactly the
  `mul64` precompile's value proposition — and it is now measured, not assumed.

**No recommendation is made.** The two outcome columns the F-00 row demands — (b1) f64
storage with integer-only values, (b2) a genuine integer type — both turn on what printing
costs, and printing is not implemented (§5). What §5 does establish is a *constraint*: a
correct printer cannot avoid soft division or soft multiplication on its search path, so
printing is guaranteed to be the expensive half. That is enough to say the answer is not
"printing is free", and not enough to choose between (a), (b1) and (b2).

## 5. The printing half — attempted, and it does not work

`fmt.c` implements an annex-A.3 printer that keeps the hot path **division-free**: it
searches digit counts k = 1..17 and tests candidate significands with an exact
rounding-interval comparison (multiplies, shifts, compares only). **It is wrong, and the
reason is a constraint rather than a bug:**

> For a fixed `(n, k)`, "does `s · 10^(n−k)` round to x" is true for `s` in a contiguous
> range and false on **both** sides — an interval indicator, not a monotone predicate.
> A binary search needs monotonicity to decide a direction, so a single probe can only
> say "not here", never "go up" or "go down".

The independent oracle (`oracle_a3.py`, 12/12 on its own self-checks) does not have this
problem because it derives the candidate interval directly — which requires **dividing by
a power of ten**. That is precisely what the division-free attempt was avoiding.

**So the measurement that matters: a correct printer cannot avoid soft division (≈726
cycles each) or soft multiplication on its search path.** Printing already runs to
hundreds of thousands of cycles, so this may be affordable — but it is not free, and no
amount of cleverness in the search removes it.

Observed behaviour: k=1 cases (`1`, `0.1`, `1e+21`, `1e-6`, `1e+23`, `0.000001`) are
correct; anything needing k≥2 digits returns `?` or exhausts the 20M-cycle budget.

**Two bugs found on the way that a working version must not repeat:**
- The overflow boundary is **exclusive** for the largest finite double: a value at or above
  `x + ulp/2` overflows to infinity, it does not round to `MAX`.
- The half-ulp rule (the predecessor is only half an ulp below) applies **only** to powers
  of two strictly inside the normal range — not to subnormals, and not to the smallest
  normal, whose predecessor is a subnormal a full ulp below.

**What a working implementation would need — and the measured cost of it.** `costprobe.c`
measures the four primitives any printer is built from, all of them already validated by the
arithmetic half, so the figures are trustworthy:

| Primitive | Cycles | % of the 2²² ceiling |
|---|---:|---:|
| `bi_pow10(300)` — materialise 10³⁰⁰ (16 limbs) | 212,759 | 5.1% |
| one schoolbook multiply, ~1196 × ~1196 bits (19×19 limbs) | 855,476 | 20.4% |
| one mul-by-10 sweep on a 2400-bit value | 105,140 | 2.5% |
| one 128/64 division step (`div128`) | 846 | 0.02% |

Those four numbers decide the design:

- **`fmt.c` was structurally over budget by ~50×.** It recomputes a big multiply in
  `rounds_to` for *every* candidate, and probes ~5 candidates × 3 n-values × up to 17 digit
  counts ≈ 255 times. 255 × 855,476 ≈ **218M cycles = 52× the ceiling.** The 20M-cycle
  exhaustion was the law's cost only in the sense that this particular design cannot fit —
  not a property of printing itself.
- **An anchored incremental printer FITS.** Compute the two rounding-interval bounds **once**
  per value, then scale by 10 per digit count (the 105,140-cycle sweep) and compare:
  17 × 105,140 + one `pow10` ≈ **2.0M cycles = 0.48× the ceiling.** This is the design the
  constraint above points at, and it is affordable.
- **One long division per k does NOT fit.** A 2400/1200-bit long division is ~38×38
  `div128` steps ≈ 1.22M cycles; seventeen of them ≈ **20.8M = 5× the ceiling.**

**The multiply dominates every one of these.** A soft 64×64 multiply is ~728 cycles and the
big operations are thousands of them — which makes `mul64` (zksandbox.md §3.6, Tier 1) the
difference between a printer that fits comfortably and one that scrapes the ceiling. The
precompile was already justified by the arithmetic half; the printing half raises its value.

**So the go/no-go question now has a shape, even without a working printer:** printing is
*not* inherently over budget — an anchored incremental design fits at ~0.48× the ceiling,
and `mul64` would pull it well under. That is a much better answer than "printing is
expensive", and it is measured rather than asserted. What is still missing is a working
implementation to confirm the estimate.

## 6. Not measured

- **Annex A.3 printing** — attempted and failed; see §5. This is the gap that keeps F-00 open.
- **Annex A.1 decimal-literal parsing** — out of scope by design; operands are fed as bit
  patterns.
- **`%` (truncating remainder) as a float operation** — the case named in WORK-ORDER was
  measured through `div`; the truncating-remainder step itself is not implemented.
- **Precompile cost model** — what `mul64` would cost as a gadget vs the 728 cycles it
  replaces is a circuit question, not measured here.
- The F-00 row's **multiply-cycle share** of a realistic workload — not measurable until
  there is an interpreter to profile.
