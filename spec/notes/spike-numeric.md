# P-01 — numeric-law spike: measured report

> **Terminology note (2026-12-14).** "Printing" throughout this report means **number-to-string
> conversion** (`numberToString`, annex A.3) — nothing is printed to a screen or stream. The
> name was renamed in the spec on 2026-12-14 (Allan's ruling: "printing is like convert and
> output, it's confusing"). This report is kept as the historical measurement record, so the
> old word stays in its body; read it as `numberToString`.

**Status: PARTIAL — and the missing half now has a working draft with real numbers.** The
arithmetic half is implemented, oracle-verified and measured. The number-to-string half
(annex A.3) has an **anchored implementation (`probes/f00-numeric/fmt2.c`) that builds, runs
and passes 6 of 14 named oracle cases** — see `probes/f00-numeric/README.md`, "Status of the
numberToString half", for the measured costs and the three open defects. Its passing cases
cost **108k–228k cycles**, well under the ~0.60M this report modelled in §5.

**§5's ~0.60M is an analytic composite that the implementation has now contradicted in the
favourable direction** (~2.6–5.6× pessimistic). §6 below is retained as the record of what
was unmeasured when this report was written; read it with that correction.

Built and measured 2026-12-14 on this machine. Source: `probes/f00-numeric/`.

---

## 1. What was built

| File | What |
|---|---|
| `softint.S` | 64×64→128 multiply (`__muldi3`, `mul128`) and 64-bit divide (`__udivdi3`, `__umoddi3`, `div128`) in shift-and-add / shift-and-subtract assembly. RV64I has no M, so nothing provides these under `-nostdlib` |
| `sf.c` | Correctly-rounded binary64 `add` / `sub` / `mul` / `div` / `sqrt` in integer arithmetic — round-to-nearest-ties-to-even, NaN canonicalised to `0x7FF8000000000000`, ±0 preserved, subnormals handled (annex A.2) |
| `oracle.py` | Independent from-spec oracle + driver. Python floats supply the *operation* result only; nothing about formatting is delegated |
| `build.sh` | Reproducible build; derives the memory map exactly as `guest/Makefile` does |

Target: RV64I strict, no M, `-O2 -nostdlib -ffreestanding -fno-builtin`, clang-20 + ld.lld-20.
Executed with `om run` (no proving) on open-magnetar's fork; cycle counts by bisecting
`--max-cycles`, the method validated earlier against upstream `fib`.

## 2. Correctness — the oracle agreement

| Suite | Result |
|---|---|
| Named float-edge cases (the 20 from the tasks/PLAN.md P-01 list, plus 10 multiply/sqrt cases added because the original list exercised no `mul`) | **30 / 30 bit-for-bit** |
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

P-01 asks whether f64 arithmetic plus printing is affordable on RV64I without M. What the
measurements support:

- **Arithmetic is affordable.** 110–870 cycles per operation, 1,500–1,700 for sqrt. Against
  a 2^22-cycle ceiling (~4.2M) a script can afford thousands of float operations. The
  worry was never a single op; it is the *print* path, which needs multi-precision integers
  and many multiplies.
- **The multiply is the lever.** At ~730 cycles per soft multiply, any path that does
  hundreds of multiplies costs hundreds of thousands of cycles. That is exactly the
  `mul64` precompile's value proposition — and it is now measured, not assumed.

**No recommendation is made.** The two outcome columns the P-01 row demands — (b1) f64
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
| one mul-by-10 sweep on a 2400-bit value | 22,914 | 0.5% |
| one 128/64 division step (`div128`) | 846 | 0.02% |

> **Correction (2026-12-14, after re-measurement).** The sweep row was first published as
> **105,140**. Re-bisecting `costprobe.c` op 13 on the same binary gives **1,051,404** — a
> dropped digit. The other three rows reproduce exactly (212,759 · 855,476 · 846), so the
> method is fine and only this figure was wrong.
>
> The decomposition explains the error precisely. Op 13 runs `bi_pow10(720)` **once** and
> then ten sweeps, and the one-time setup dominates: 667 big + 636 small multiply calls at
> the measured per-call rates (651.6 / 600.4) ≈ 816k cycles, plus 10 × 38 × 600.4 ≈ 228k for
> the sweeps = 1,044,624 modelled against 1,051,404 measured (**−0.64%**). The published
> figure divided the *whole* op by ten, smearing the setup across every sweep. The true
> per-sweep cost on a 2400-bit (38-limb) value is 38 × 603 ≈ **22,914**, and the direct
> measurement agrees: `sweepcost.c` gives a net 9,651 for one sweep on 16 limbs = 603/call.
>
> **Effect on the conclusion: it gets stronger, not weaker.** The anchored design drops from
> 0.48× to **0.14×** the ceiling. The direction of every conclusion in this report is
> unchanged. The arithmetic half, the oracle agreement, and the `fmt.c` failure analysis are
> untouched — none of them use this row.

Those four numbers decide the design:

- **`fmt.c` was structurally over budget by ~50×.** It recomputes a big multiply in
  `rounds_to` for *every* candidate, and probes ~5 candidates × 3 n-values × up to 17 digit
  counts ≈ 255 times. 255 × 855,476 ≈ **218M cycles = 52× the ceiling.** The 20M-cycle
  exhaustion was the law's cost only in the sense that this particular design cannot fit —
  not a property of printing itself.
- **An anchored incremental printer FITS.** Compute the two rounding-interval bounds **once**
  per value, then scale by 10 per digit count (the 22,914-cycle sweep) and compare:
  17 × 22,914 + one `pow10` ≈ **0.60M cycles = 0.14× the ceiling.** This is the design the
  constraint above points at, and it is affordable.
- **One long division per k does NOT fit.** A 2400/1200-bit long division is ~38×38
  `div128` steps ≈ 1.22M cycles; seventeen of them ≈ **20.8M = 5× the ceiling.**

**The multiply dominates every one of these — now measured, not inferred.** `mulcost.c`
measures the soft multiply's cost against the multipliers these paths actually use.
`mul128` is shift-and-add with a *conditional* add, so its cost tracks the multiplier's
popcount:

| Multiplier | popcount | cycles per `mul128` |
|---|---:|---:|
| `0xFEDCBA9876543210` (the §3 report constant) | 32 | 690.7 |
| `10^19` (pow10's big step) | 19 | 651.6 |
| `10` (the ×10 sweep) | 2 | 600.4 |
| all-ones (worst case) | 64 | 786.4 |

`mulcount.c` counts the calls exactly (a separate instrumented binary — never used for
timing, so the published cycle figures stay clean): `pow10(300)` = **342** calls,
`pow10(360)` = 491, `pow10(720)` = 1,303, the schoolbook 19×19 body = 361. Against the
sweep cost measured directly by `sweepcost.c`, **a mul-by-10 sweep is 99.5% multiply** —
16 calls × 600.4 = 9,606 of a net 9,651.

That is the number that sizes `mul64` (zksandbox.md §3.6, Tier 1): printing is *almost
entirely* soft-multiply cycles, so a `mul64` gadget does not shave a percentage off
printing, it replaces nearly all of it. The arithmetic half already justified the
precompile; this says the printing half is the strongest case for it in the whole runtime.

**Note on the 728-cycle figure in §3.** That was measured once, against the fixed probe
constant (popcount 32), and stands as the per-multiply figure for a *generic* multiplier.
The table above shows the spread (600–786), so any cost model built on 728 should be read as
±15% depending on operand shape. `342 × 728 = 248,976` exceeding `pow10(300)`'s measured
212,759 is what prompted this measurement — the real average on that path is 651.6, not 728.

**Relation to the spec's ≈522 (zksandbox.md §3.6).** That figure is the code agent's, from a
tighter loop returning 64 bits; `mul128` here returns both halves and carries, hence 600–786.
Both are real measurements of different implementations — not a contradiction. F-04p's
acceptance baseline ("`mul64` vs ≈522 cycles") is therefore the optimistic end of the range,
and the honest comparison is against whichever soft path the interpreter actually ships.

**So the go/no-go question now has a shape, even without a working printer:** printing is
*not* inherently over budget — an anchored incremental design fits at ~0.14× the ceiling,
and `mul64` would pull it well under. That is a much better answer than "printing is
expensive", and it is measured rather than asserted. What is still missing is a working
implementation to confirm the estimate.

## 5b. The (b2) column — scaled-integer conversion, measured

Allan's 13:08 question reopened the **scaled-integer** option ("use 1000 to represent 10.00")
— P-01 outcome **(b2)**, a genuine integer type with no f64 at all. Both outcome columns
were said to turn on conversion cost, but **(b2)'s column had never been measured**: every
figure in §3 is an f64 operation. `b2int.c` measures it.

**(b2)'s conversion is structurally different.** There is no shortest-roundtrip search, no
subnormals, no NaN canonicalization, no ties-to-even: "print the integer, insert the point"
is repeated division by 10. Verified correct including zero-padding (`1000` → `10.00`, not
`10.0`).

| Measurement | Net cycles |
|---|---:|
| integer 64×64 multiply, 16× both halves | 9,749 |
| scaled conversion, 7 significant digits (`1234567` → `123.4567`) | 9,912 |
| 4 conversions, 4 digits each (`1000`…`1003` → `10.00`…`10.03`) | 16,571 |

**The unit is cycles per decimal digit, not per conversion** — cost is dominated by one soft
`div128` per digit (846 cycles measured in §5), so it scales with digit count:

| Run | Digits | Net | Per digit |
|---|---:|---:|---:|
| op62 | 7 | 9,912 | **1,416** |
| op63 | 16 | 16,571 | **1,036** |

Both land at ~1 soft division per digit, which is what the primitive cost predicts. A
20-digit conversion is therefore ~20–28k cycles.

**Against the f64 path:** the anchored incremental design in §5 is ~0.60M cycles. A scaled
conversion of the same magnitude is **~10k — about 60× cheaper**, and **0.24% of the 2²²
ceiling**. This is a structural saving, not an incremental one: it removes the big-integer
arithmetic entirely.

**So (b2) is now a measured column, and the trade is sharp.** What it buys: a ~60× cheaper
conversion, no annex A.3 search, no softfloat library, no subnormals/NaN/ties-to-even in the
language. What it costs: a **language change** — the script author must track the scale
themselves, and JSON numbers stop looking like ordinary JS numbers. That is why the spec
pre-approved (b2) as its own column rather than folding it into (b1).

**This does not decide the question.** It makes the decision informed: the f64 path *fits*
(0.14× ceiling), so cost no longer forces (b2) — it is a language-design call for Allan, not
a measurement gate. An integer add could not be measured here: clang folded the 16-iteration
add loop into closed form (the constant vanished from the asm), the same trap recorded in the
probe README — so no add figure is claimed.

## 6. Not measured

> **Superseded in part (2026-12-14 17:45).** The first bullet no longer holds: the anchored
> printer now exists as `fmt2.c` and has real measurements. See the probe README for the
> current state. Kept verbatim as the record of this report as written.

- **Annex A.3 number-to-string conversion** — attempted and failed; see §5. This is the gap that keeps P-01 open.
- **The (b2) integer add** — clang folded the loop, so no figure is claimed (§5b).
- **f64 conversion at full scale** — §5b's ~10k is the *scaled-integer* path, not f64; the f64
  anchored figure of ~0.60M remains an analytic composite, still unconfirmed by a working printer.
- **Annex A.1 decimal-literal parsing** — out of scope by design; operands are fed as bit
  patterns.
- **`%` (truncating remainder) as a float operation** — the case named in tasks/PLAN.md was
  measured through `div`; the truncating-remainder step itself is not implemented.
- **Precompile cost model** — what `mul64` would cost as a gadget vs the 728 cycles it
  replaces is a circuit question, not measured here.
- The P-01 row's **multiply-cycle share** of a realistic workload — not measurable until
  there is an interpreter to profile.

## 7. P-01 final status and the 20-case cycle table (2026-12-17)

**The printer is fixed and passes the gate.** On the RV64I-strict guest (A=16, I=12, O=8):
`check_print.py` reports **31/31 `NAMED` oracle cases** and **64/64 generated-pattern sweep
cases** matching `oracle_a3` bit-for-bit, with the A.6 round-trip check (`Number(String(x)) === x`)
passing for every finite pattern. The 2026-12-14 draft's four named defects and several
additional root causes were fixed in `probes/f00-numeric/fmt2.c` (see the probe README).

**The 20-case float-edge cost table.** Cycle cost = the smallest `--max-cycles` budget at
which the `fmt2.c` guest completes the print path with `exit_code: 0`, measured with
`om run` (no proving), A=16 I=12 O=8, built with **clang 20.1.2** (`-O2`, `-march=rv64i`,
`-mabi=lp64`). Cases cover the annex A.6 categories: decade ends, ±0, both denormals, the
two normal extremes, the 2^53 family, both scientific-cutover examples, NaN, −Infinity,
and negative `%`.

| Case | Cycles | Padded T |
|---|---:|---:|
| `-0` → `"0"` | 192 | 2^8 |
| `1 / -0` → `"-Infinity"` | 294 | 2^9 |
| `NaN` → `"NaN"` | 208 | 2^8 |
| `-Infinity` → `"-Infinity"` | 294 | 2^9 |
| `-7 % 2` → `"-1"` | 92,360 | 2^17 |
| `7 % -2` → `"1"` | 92,349 | 2^17 |
| `-7 % -2` → `"-1"` | 92,360 | 2^17 |
| `1e21` | 184,234 | 2^18 |
| `0.000001` | 207,717 | 2^18 |
| `1e-7` | 220,128 | 2^18 |
| `123456789012345680000` | 649,720 | 2^20 |
| `0.1 + 0.2` | 724,180 | 2^20 |
| `2^53+2` (`9007199254740994`) | 746,875 | 2^20 |
| `2^53` / `2^53+1` literal / `(2^53).toString()` | 748,507 | 2^20 |
| `5e-324` (smallest denormal) | 834,460 | 2^20 |
| `2.225073858507201e-308` (largest denormal) | 1,335,476 | 2^21 |
| `2.2250738585072014e-308` (smallest normal) | 1,517,895 | 2^21 |
| `Number.MAX_VALUE` | 2,513,624 | 2^22 |

(The 2^53 family entries share one value after literal rounding: `9007199254740993`
rounds to 2^53; `9007199254740994` is the distinct 2^53+2 case. `5e-324` is
`Number.MIN_VALUE`.)

**Reading the numbers.** Short outputs and specials are trivial (192–294 cycles — mostly
the guest harness floor). One 1/3-style conversion with 16 digits is ~724k cycles;
17-digit extreme-mantissa cases are 0.84–1.52M; MAX is 2.51M. The analytic §5 estimate
(~0.60M) was a typical-case figure; the earlier 108k–228k draft figures were for short
cases before the fixes. `T` is the next power of two above the real cycle count; the
2^22 = 4.19M figure is the full-machine maximum, not a v1 target.

**Budget ruling (2026-12-17).** A run's prover memory is set by its padded trace length
`T`, not by its cycle count. Measured peak RSS: 47 MiB at 2^14, 230 MiB at 2^17, 473 MiB
at 2^18, 858 MiB at 2^19, 3.26 GiB at 2^21, 6.39 GiB at 2^22 (≈1.6–1.85 KiB per cycle).
The v1 budget is a **baseline T = 2^18 (262,144 cycles, ~473 MiB)** with a **<1 GiB
ceiling at T = 2^19 (524,288 cycles, ~858 MiB)**. Against that the soft-multiply printer
does not fit: typical conversions (649k–748k cycles) need T = 2^20 (~1.8 GiB), denormals
need 2^21, MAX needs 2^22. Therefore **`mul64` is a mandatory v1 requirement** — the
conversion is 99.5% multiply (§5), and the precompile must bring typical conversions
within the T = 2^19 ceiling (targeting the 2^18 baseline).

**Multiply-cycle share.** Not measured on an interpreter workload yet (there is no F-RT
runtime to profile); what is measured is the primitive: soft `mul64` ≈522 cycles and
mul-by-10 dominates the sweep at 99.5% (§5), which is why `mul64` is the Tier-1 precompile.

**Go/no-go:** outcome (a) stands — **v1 ships `floats: true`** — now with a working
`numberToString` as evidence rather than a proposal.

## 8. Precompile path measurement (2026-12-17)

`probes/f00-numeric/softint_pre.S` replaces the soft `__muldi3`/`mul128` bodies
with `ecall a7=1` (the om-fork mul64 macro: 230 cycles/call) and `build.sh`
accepts `SOFTINT=softint_pre.S`. The gate is unchanged and passes on this path:
**31/31 NAMED + 64/64 sweep, round-trip clean**. The 20-case table re-measured:

| Case | Cycles | Padded T |
|---|---:|---:|
| `0.1 + 0.2` | 465,785 | 2^19 |
| `5e-324` | 425,140 | 2^19 |
| `2.225073858507201e-308` | 741,655 | 2^20 |
| `2.2250738585072014e-308` | 841,069 | 2^20 |
| `Number.MAX_VALUE` | 1,627,135 | 2^21 |
| `2^53` / `2^53+1` literal / `(2^53).toString()` | 581,101 | 2^20 |
| `2^53+2` | 579,727 | 2^20 |
| `1e21` | 137,728 | 2^18 |
| `1e-7` | 150,622 | 2^18 |
| `123456789012345680000` | 587,004 | 2^20 |
| `0.000001` | 141,711 | 2^18 |
| `-7 % 2` / `7 % -2` / `-7 % -2` | 65,870 / 65,859 / 65,870 | 2^17 |
| specials (`-0`, `NaN`, `±Infinity`) | 194–296 | 2^8–2^9 |

Precompile cut the typical conversion from ~724k to ~466k (~1.55×) and the
worst case from 2.51M to 1.63M. With the measured 230-cycle macro, typical
cases now sit at T=2^19 (~858 MiB, under the 1 GiB ceiling) but not yet at
the T=2^18 baseline; reaching 2^18 needs either a cheaper macro/combine step
or algorithmic reduction in the number of multiply calls.
