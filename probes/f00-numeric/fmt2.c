/* P-01 — numberToString(x, 10) per js.md annex A.3. THE ANCHORED DESIGN.
 *
 * !!!! STATUS 2026-12-14 17:45: WORKING DRAFT — 6/14 named oracle cases pass. !!!!
 *   pass: 1.0, 1.5, 100, 1e21, 2^53, -2.5
 *   fail: 0.5, 0.1, 0.1+0.2, 1e-7, 1e-6, 1/3 (ALL x<1 — unbounded, source NOT located)
 *         5e-324 -> prints "1e-327" (denormal exponent off by 3 — wrong OUTPUT)
 *         MAX (traps: "access out of range at 0x0")
 *   OPEN DEFECTS: (1) cmp_dist passes NULL as bi_div_pow10's r out-param (see below,
 *   ~line 525/528) and bi_div_pow10 writes it unconditionally -> traps on guest addr 0.
 *   (2) the x<1 hang. Ruled out: n-search (fixed), k-loop (bounded 17), the div chunk
 *   loop (exits for p<=0). Suspects: render_digits' while(!bi_is_zero) if a quotient
 *   fails to shrink, or a bi_trim that fails to drop a high limb.
 *   This file is deliberately NOT committed. Full status, measurements and build
 *   command: probes/f00-numeric/README.md, "Status of the numberToString half".
 *   Measured cost where it completes: 108k-228k cycles (the report's ~0.60M estimate
 *   was ~2.6-5.6x pessimistic).
 *
/* P-01 — numberToString(x, 10) per js.md annex A.3. THE ANCHORED DESIGN.
 *
 * STATUS 2026-12-17: WORKING — gate passes on guest: 31/31 NAMED oracle cases and
 *   64/64 generated-pattern sweep, plus A.6 round-trip on all finite patterns.
 *   Fixed since the 12-14 draft: decimal_exponent floor (was one low for all x<1);
 *   ge_pow10 negative exponent (multiplied instead of dividing); denormal lower bound
 *   (predecessor zero included, 5e-324); top-double upper bound bound; choose s nearest
 *   x inside the range (denormals); chunked-division remainder accumulation (wrong for
 *   p not a multiple of 19); NULL remainder out-param in cmp_dist (MAX trap);
 *   bounded render_digits; 10^p caching, per-k scaled-bound caching and the incremental
 *   decimal path for large-x 17-digit cases.
 *   Full status/build: probes/f00-numeric/README.md "Status of the numberToString half".
 *
 * The first attempt (fmt.c) is kept in this directory and is wrong for a structural reason:
 * for fixed (n,k), "does s*10^(n-k) round to x" is true on a CONTIGUOUS RANGE and false on
 * both sides — an interval indicator, not a monotone predicate — so one probe cannot tell a
 * binary search which way to move. It also recomputed a big multiply per candidate (~255
 * probes), which is what put it ~52x over the cycle ceiling.
 *
 * This version does what the constraint points at, and what oracle_a3.py already does:
 *
 *   1. Compute the rounding interval [L, U] of x ONCE, as exact big integers. This is the
 *      expensive step and it happens a single time.
 *   2. For each digit count k = 1..17 and each candidate exponent nn in {n-1, n, n+1}, the
 *      integers s that round to x are exactly the CLOSED-FORM RANGE
 *          ceil(L * 10^(k-nn)) <= s <= floor(U * 10^(k-nn))
 *      intersected with [10^(k-1), 10^k - 1].
 *      Two big multiplies by a power of ten and a comparison. No search.
 *   3. Take the smallest k that yields any candidate; among the candidate n's pick the one
 *      whose s*10^(nn-k) is closest to x, ties to the larger n.
 *
 * EXACTNESS. Every value is scaled to units of 2^-1075 (S = 1075), not 2^-1074: a double's
 * ulp is at least 2^-1074, so in units of 2^-1075 every double is an EVEN integer and the
 * midpoints (pred + x)/2 and (x + succ)/2 are exact integers with no rounding. That matters
 * because annex A.3's ties-to-even rule depends on hitting a boundary exactly.
 *
 * All arithmetic is exact integer arithmetic on a fixed-width big integer, using only mul128
 * and div128 from softint.S — the primitives the arithmetic half already validated. There is
 * no floating point anywhere in this file.
 */
#include "om.h"

typedef unsigned long long u64;

extern void mul128(u64 a, u64 b, u64 *hi, u64 *lo);
extern u64 div128(u64 hi, u64 lo, u64 d, u64 *rem);

#define NB 96          /* 96 limbs = 6144 bits: 2^1075 * 10^40 needs ~1125+133 bits */
#define S  1075        /* scale: all values are integers in units of 2^-S */

/* ---- big integer: fixed width, little-endian limbs ---------------------------- */

typedef struct { u64 l[NB]; int n; } bi;

static void bi_zero(bi *a) { for (int i = 0; i < NB; i++) a->l[i] = 0; a->n = 0; }

static void bi_trim(bi *a) {
    while (a->n > 0 && a->l[a->n - 1] == 0) a->n--;
}

static void bi_set_u64(bi *a, u64 v) {
    bi_zero(a);
    if (v) { a->l[0] = v; a->n = 1; }
}

static void bi_copy(bi *d, const bi *s) {
    for (int i = 0; i < NB; i++) d->l[i] = (i < s->n) ? s->l[i] : 0;
    d->n = s->n;
}

static int bi_is_zero(const bi *a) { return a->n == 0; }

static int bi_cmp(const bi *a, const bi *b) {
    if (a->n != b->n) return a->n < b->n ? -1 : 1;
    for (int i = a->n - 1; i >= 0; i--)
        if (a->l[i] != b->l[i]) return a->l[i] < b->l[i] ? -1 : 1;
    return 0;
}

/* d = a + b */
static void bi_add(bi *d, const bi *a, const bi *b) {
    bi r; bi_zero(&r);
    int n = a->n > b->n ? a->n : b->n;
    u64 carry = 0;
    for (int i = 0; i < n; i++) {
        u64 x = (i < a->n) ? a->l[i] : 0;
        u64 y = (i < b->n) ? b->l[i] : 0;
        u64 s = x + y;
        u64 c1 = (s < x);
        u64 s2 = s + carry;
        u64 c2 = (s2 < carry);
        r.l[i] = s2;
        carry = c1 + c2;
    }
    if (carry && n < NB) r.l[n++] = carry;
    r.n = n;
    bi_trim(&r);
    bi_copy(d, &r);
}

/* d = a - b, requires a >= b */
static void bi_sub(bi *d, const bi *a, const bi *b) {
    bi r; bi_zero(&r);
    u64 borrow = 0;
    for (int i = 0; i < a->n; i++) {
        u64 x = a->l[i];
        u64 y = (i < b->n) ? b->l[i] : 0;
        u64 t = x - y;
        u64 b1 = (x < y);
        u64 t2 = t - borrow;
        u64 b2 = (t < borrow);
        r.l[i] = t2;
        borrow = b1 + b2;
    }
    r.n = a->n;
    bi_trim(&r);
    bi_copy(d, &r);
}

/* d = a + 1 */
static void bi_inc(bi *d, const bi *a) {
    bi one; bi_set_u64(&one, 1);
    bi_add(d, a, &one);
}

/* d = a * m (m is u64) */
static void bi_mul_u64(bi *d, const bi *a, u64 m) {
    if (bi_is_zero(a) || m == 0) { bi_zero(d); return; }
    bi r; bi_zero(&r);
    u64 carry = 0;
    for (int i = 0; i < a->n; i++) {
        u64 hi, lo;
        mul128(a->l[i], m, &hi, &lo);
        lo += carry; if (lo < carry) hi++;
        r.l[i] = lo; carry = hi;
    }
    int n = a->n;
    if (carry && n < NB) r.l[n++] = carry;
    r.n = n;
    bi_trim(&r);
    bi_copy(d, &r);
}

/* d = a * b (schoolbook) */
static void bi_mul(bi *d, const bi *a, const bi *b) {
    if (bi_is_zero(a) || bi_is_zero(b)) { bi_zero(d); return; }
    bi t; bi_zero(&t);
    for (int i = 0; i < a->n; i++) {
        u64 carry = 0;
        for (int j = 0; j < b->n; j++) {
            if (i + j >= NB) break;
            u64 hi, lo;
            mul128(a->l[i], b->l[j], &hi, &lo);
            u64 s = t.l[i + j] + lo;
            u64 c1 = (s < lo);
            s += carry;
            u64 c2 = (s < carry);
            t.l[i + j] = s;
            carry = hi + c1 + c2;
        }
        int k = i + b->n;
        while (carry && k < NB) {
            u64 s = t.l[k] + carry;
            u64 c = (s < carry);
            t.l[k] = s; carry = c; k++;
        }
    }
    t.n = a->n + b->n + 1;
    if (t.n > NB) t.n = NB;
    bi_trim(&t);
    bi_copy(d, &t);
}

/* d = a << s */
static void bi_shl(bi *d, const bi *a, int s) {
    if (bi_is_zero(a)) { bi_zero(d); return; }
    int limbs = s / 64, bits = s % 64;
    bi r; bi_zero(&r);
    for (int i = 0; i < a->n; i++) {
        int j = i + limbs;
        if (j >= NB) break;
        r.l[j] |= a->l[i] << bits;
        if (bits && j + 1 < NB) r.l[j + 1] |= a->l[i] >> (64 - bits);
    }
    r.n = a->n + limbs + 1;
    if (r.n > NB) r.n = NB;
    bi_trim(&r);
    bi_copy(d, &r);
}

/* d = a >> s (floor) */
static void bi_shr(bi *d, const bi *a, int s) {
    int limbs = s / 64, bits = s % 64;
    if (limbs >= a->n) { bi_zero(d); return; }
    bi r; bi_zero(&r);
    for (int i = 0; i + limbs < a->n; i++) {
        u64 v = a->l[i + limbs] >> bits;
        if (bits && i + limbs + 1 < a->n) v |= a->l[i + limbs + 1] << (64 - bits);
        r.l[i] = v;
    }
    /* r.n must be a->n - limbs (the highest source limb still contributes), NOT one less:
     * with bits > 0 the loop's last i is a->n - limbs - 1, so the result legitimately has
     * a->n - limbs limbs. Setting it one lower let bi_trim drop the true high limb and
     * made ceil(lo / 2^S) come out as 1 instead of 2 for 1.5 — which let k=1 wrongly win. */
    r.n = a->n - limbs;
    if (r.n > NB) r.n = NB;
    bi_trim(&r);
    bi_copy(d, &r);
}

/* q = floor(a / 10^p), r = a mod 10^p.
 *
 * Long division by a 19-digit chunk at a time: one div128 per limb per chunk, instead of
 * the generic bit-by-bit divmod this file originally had. That generic version was correct
 * but ~6000 iterations x a 96-limb shift/compare/subtract per bit, called up to 102 times —
 * printing 1.0 did not finish in 4M cycles. This is the fix.
 *
 * Division by 2^S is never done here at all: the caller shifts, because everything is
 * already scaled to units of 2^-S. */
static void bi_div_pow10(bi *q, bi *r, const bi *a, int p) {
    bi t;
    bi_copy(&t, a);
    bi_zero(r);
    /* Remainder across chunks: after dividing q_prev by a chunk d, the new remainder is
     * carry * Dprev + r_old, where Dprev is the product of the chunks already consumed.
     * The (buggy) older version did r = r * d + carry — wrong for unequal chunk sizes
     * (every p not a multiple of 19), which made the ceil/remainder tests wrong. */
    bi Dprev;
    bi_set_u64(&Dprev, 1ULL);
    for (int c = 0; c < p; c += 19) {
        int step = p - c;
        if (step > 19) step = 19;
        u64 d = 1;
        for (int i = 0; i < step; i++) d *= 10ULL;
        u64 carry = 0;
        for (int j = t.n - 1; j >= 0; j--) {
            u64 rem;
            u64 quo = div128(carry, t.l[j], d, &rem);
            t.l[j] = quo;
            carry = rem;
        }
        bi_trim(&t);
        bi part;
        bi_mul_u64(&part, &Dprev, carry);
        bi_add(r, r, &part);
        bi_mul_u64(&Dprev, &Dprev, d);
    }
    bi_copy(q, &t);
    bi_trim(r);
}

/* does any of the low `nbits` bits of a equal 1? (i.e. did a >> nbits lose something) */
static int bi_low_bits_set(const bi *a, int nbits) {
    int limbs = nbits / 64, bits = nbits % 64;
    for (int i = 0; i < limbs && i < a->n; i++)
        if (a->l[i]) return 1;
    if (bits && limbs < a->n)
        if (a->l[limbs] & ((1ULL << bits) - 1ULL)) return 1;
    return 0;
}

/* d = 10^p */
static void bi_pow10(bi *d, int p) {
    bi_set_u64(d, 1);
    while (p >= 19) { bi_mul_u64(d, d, 10000000000000000000ULL); p -= 19; }
    while (p > 0)   { bi_mul_u64(d, d, 10ULL); p--; }
}

/* ---- the double --------------------------------------------------------------- */

typedef struct {
    int special;      /* NaN or Infinity */
    int neg;
    u64 m;            /* mantissa as an integer */
    int e;            /* value = m * 2^e */
} dbl;

static void unpack(u64 b, dbl *d) {
    int ex = (int)((b >> 52) & 0x7FF);
    u64 fr = b & 0x000FFFFFFFFFFFFFULL;
    d->neg = (int)(b >> 63);
    if (ex == 0x7FF) { d->special = 1; d->m = fr; d->e = 0; return; }
    d->special = 0;
    if (ex == 0) { d->m = fr; d->e = -1074; }
    else         { d->m = fr | 0x0010000000000000ULL; d->e = ex - 1075; }
}

/* scaled value of a magnitude-only bit pattern: m * 2^(e+S) */
static void scaled_of_mag(u64 mag, bi *out) {
    dbl d;
    unpack(mag, &d);
    bi t;
    bi_set_u64(&t, d.m);
    bi_shl(out, &t, d.e + S);       /* e >= -1074 so e+S >= 1 */
}

/* The exact rounding interval of the double b, in units of 2^-S.
 * have_lo / have_hi say whether that bound exists; `top` marks the largest finite double,
 * whose upper boundary is x + ulp/2 and is EXCLUSIVE (a value at or above it overflows). */
static void interval_of(u64 b, bi *x, bi *lo, bi *hi,
                        int *have_lo, int *have_hi, int *top) {
    u64 mag = b & 0x7FFFFFFFFFFFFFFFULL;
    scaled_of_mag(mag, x);

    u64 pmag = mag - 1, smag = mag + 1;

    /* pmag == 0 is the +0 neighbour of the smallest subnormal: the midpoint
     * (0 + x)/2 = x/2 IS the lower rounding boundary (a tie; for |x| odd it rounds
     * to zero, so it is exclusive). Treat it as a real bound — skipping it made the
     * s-range start at 1 and printed the smallest denormal as "1e-324". */
    *have_lo = !(((pmag >> 52) & 0x7FF) == 0x7FF);
    *have_hi = 1;                  /* always: top uses x + ulp/2 as an exclusive bound */
    *top = 0;
    if (((smag >> 52) & 0x7FF) == 0x7FF) *top = 1;

    if (*have_lo) {
        bi p;
        scaled_of_mag(pmag, &p);
        bi_add(lo, &p, x);
        bi_shr(lo, lo, 1);            /* exact: both even in units of 2^-S */
    } else {
        bi_zero(lo);
    }

    if (!*top) {
        bi s;
        scaled_of_mag(smag, &s);
        bi_add(hi, &s, x);
        bi_shr(hi, hi, 1);
    } else {
        /* largest finite double: upper bound is x + ulp/2, EXCLUSIVE */
        int ulp_e = ((int)((b >> 52) & 0x7FF)) - 1075;
        bi u;
        bi_set_u64(&u, 1ULL);
        bi_shl(&u, &u, ulp_e + S);
        bi_shr(&u, &u, 1);            /* ulp/2 */
        bi_add(hi, x, &u);
    }
}

/* ---- output helpers ----------------------------------------------------------- */

/* The harness calls fmt_f64(b, buf) and writes buf[0..n). Buffer, not the output region,
 * so this function is testable and reusable by the runtime (F-RT) unchanged. */
static char *g_out;

static void put_ch(unsigned char c) { *g_out++ = (char)c; }
static void put_str(const char *s) { while (*s) *g_out++ = *s++; }

static void put_u64_dec(u64 v) {
    unsigned char buf[24];
    int n = 0;
    if (v == 0) { put_ch('0'); return; }
    while (v) { buf[n++] = (unsigned char)('0' + (v % 10)); v /= 10; }
    while (n) put_ch(buf[--n]);
}

/* render s into buf (decimal digits, most significant first), returns the digit count */
static int render_digits(const bi *s, unsigned char *buf) {
    bi t;
    bi_copy(&t, s);
    int n = 0;
    while (!bi_is_zero(&t)) {
        if (n >= 78) return -1;        /* bounded: a valid s is < 10^17 (< 18 digits) */
        u64 carry = 0;
        for (int j = t.n - 1; j >= 0; j--) {
            u64 rem;
            u64 q = div128(carry, t.l[j], 10ULL, &rem);
            t.l[j] = q;
            carry = rem;
        }
        buf[n++] = (unsigned char)('0' + carry);
        bi_trim(&t);
    }
    /* reverse */
    for (int i = 0; i < n / 2; i++) {
        unsigned char tmp = buf[i];
        buf[i] = buf[n - 1 - i];
        buf[n - 1 - i] = tmp;
    }
    return n;
}

/* n such that 10^(n-1) <= x < 10^n for x = m * 2^e (m > 0), WITHOUT converting x to
 * decimal. Converting is the trap: with everything scaled to 2^-S, x carries ~324 decimal
 * digits, and counting them costs ~5,500 div128 calls (~4M cycles) before the algorithm
 * does any work. That alone blew the budget.
 *
 * Instead: estimate floor(log10(x)) from the exponent in Q32 fixed point, then correct
 * with exact comparisons. The estimate is off by at most one, so at most two comparisons. */
static int decimal_exponent(u64 m, int e) {
    const long long LOG10_2_Q32 = 1292913986LL;   /* log10(2) * 2^32 */
static const unsigned int T[64] = {
        0u, 57397778u, 113081931u, 167151821u, 219698411u, 270805186u, 320548950u, 369000521u,
        416225337u, 462283988u, 507232683u, 551123663u, 594005566u, 635923748u, 676920576u, 717035683u,
        756306199u, 794766955u, 832450673u, 869388130u, 905608308u, 941138537u, 976004610u, 1010230902u,
        1043840471u, 1076855149u, 1109295629u, 1141181544u, 1172531535u, 1203363321u, 1233693756u, 1263538882u,
        1292913986u, 1321833645u, 1350311764u, 1378361625u, 1405995917u, 1433226775u, 1460065807u, 1486524132u,
        1512612398u, 1538340814u, 1563719172u, 1588756872u, 1613462936u, 1637846036u, 1661914507u, 1685676365u,
        1709139323u, 1732310809u, 1755197974u, 1777807713u, 1800146670u, 1822221254u, 1844037650u, 1865601828u,
        1886919552u, 1907996393u, 1928837734u, 1949448779u, 1969834562u, 1989999954u, 2009949670u, 2029688273u
    };
    int bl = 0;
    for (u64 t = m; t; t >>= 1) bl++;
    if (bl == 0) return 0;
    /* The 6-bit field INCLUDING the leading one is m >> (bl-6); its value/32 is exactly
     * m/2^(bl-1), which lies in [1,2). The table is indexed by the bits BELOW the leading
     * one, so the index is field - 32. Masking with 0x3F instead kept the leading bit and
     * double-counted it: 0.5 has field=32, which masked to 32 and read as m/2^(bl-1)=2.0,
     * giving log10 = 0 and n = 1 instead of n = 0 — and every negative-n case then found no
     * candidate and printed "?". */
    int field = (bl >= 6) ? (int)(m >> (bl - 6)) : (int)(m << (6 - bl));
    int idx = field - 32;
    if (idx < 0) idx = 0;
    if (idx > 63) idx = 63;
    /* m = 2^(bl-1) * (32+idx)/32, so log10(m) = (bl-1)*log10(2) + log10((32+idx)/32) */
    long long logm_q32 = ((long long)(bl - 1) * LOG10_2_Q32) + (long long)T[idx];
    long long logx_q32 = logm_q32 + (long long)e * LOG10_2_Q32;
    /* floor(logx_q32 / 2^32) — do the floor explicitly; a signed >> is already
     * arithmetic on clang, and subtracting for the remainder double-counted it
     * (every x < 1 came out one power of ten low, which derailed the n-search). */
    long long fl;
    if (logx_q32 >= 0) fl = logx_q32 >> 32;
    else fl = -(((-logx_q32) + 0xFFFFFFFFLL) >> 32);
    return (int)fl;      /* floor(log10(x)); the caller adds 1 and corrects exactly */
}

/* digit count of a small value (used only for the chosen s, at most 17 digits) */
static int bi_digits(const bi *s) {
    unsigned char buf[80];
    return render_digits(s, buf);
}

/* Is x >= 2^S * 10^q ?  Exact, and correct for NEGATIVE q, which bi_pow10 cannot do.
 *
 * The n-search used to call bi_pow10(n-1) and bi_pow10(n) and compare against x >> S.
 * bi_pow10(p) for p < 0 returns 1 (both loops are skipped), so for any x < 1 the test
 * "x >= 2^S * 10^(n-1)" degenerated into "x >= 2^S", i.e. x >= 1 — always false. The loop
 * then decremented n until the guard ran out, and every x < 1 fell through with a wrong n
 * and no candidate: 0.5 and 0.1 never terminated (measured: max_cycles exceeded at 2M, and
 * a 1.6 GB allocation at 40M — the run is unbounded, not merely slow).
 *
 * The comparison is the same inequality with the power of ten moved to the other side:
 *   x >= 2^S * 10^q   <=>   floor(x / 2^S / 10^q) >= 1     for q < 0
 * so the shifted x is divided by 10^(-q) with the chunked long division, which handles any
 * non-negative exponent and is exact. */
static int ge_pow10(const bi *x, int q) {
    if (q >= 0) {
        bi p, psc;
        bi_pow10(&p, q);
        bi_shl(&psc, &p, S);
        return bi_cmp(x, &psc) >= 0;
    }
    /* x >= 2^S * 10^q  <=>  x * 10^(-q) >= 2^S.  Multiply (don't divide):
     * the old code did floor(x/2^S / 10^(-q)) >= 1, which is the inequality
     * with 10^q inverted, so every x < 1 read as "below 10^(n-1)" and n ran
     * away — the reported x<1 failure. */
    bi p, q1, twoS;
    bi_pow10(&p, -q);
    bi_mul(&q1, x, &p);
    bi_set_u64(&twoS, 1ULL);
    bi_shl(&twoS, &twoS, S);
    return bi_cmp(&q1, &twoS) >= 0;
}


/* Cache the last 10^p used by s_range: for fixed nn the p values of consecutive k
 * differ by 1, so one 10x multiply advances the power instead of rebuilding it
 * (bi_pow10 from scratch cost ~80k cycles per call and made 17-digit cases slow). */
static bi g_p10; static int g_p10_exp = -999999; static int g_p10_valid = 0;
static void pow10_cached(bi *out, int p) {
    if (!g_p10_valid || p < 0) { bi_pow10(&g_p10, p >= 0 ? p : 0); g_p10_exp = p; g_p10_valid = 1; }
    else if (p == g_p10_exp + 1) { bi_mul_u64(&g_p10, &g_p10, 10ULL); g_p10_exp = p; }
    else if (p != g_p10_exp) { bi_pow10(&g_p10, p); g_p10_exp = p; }
    bi_copy(out, &g_p10);
}

/* ---- the algorithm ------------------------------------------------------------ */

/* For one (k, nn): the range of s that rounds to x, intersected with [10^(k-1), 10^k-1].
 * Returns 1 when the range is non-empty, with s_lo / s_hi set.
 *
 * ten_lo / ten_hi are passed in rather than computed here: they depend only on k, and this
 * function is called 3x per k (once per candidate exponent), so recomputing two pow10s per
 * call cost ~102 mul128 per call x 51 calls — about 0.74x the whole cycle ceiling in
 * multiplies alone. The caller builds them once per k. */
static int s_range(const bi *lo, const bi *hi, int have_lo, int have_hi, int top,
                   int k, int nn, const bi *ten_lo, const bi *ten_hi,
                   bi *s_lo, bi *s_hi) {
    int p = k - nn;

    bi a_lo, a_hi;
    if (p >= 0) {
        static bi g_alo, g_ahi;
        static int g_ap_exp = -999999, g_ap_valid = 0;
        if (g_ap_valid && p == g_ap_exp) {
            bi_copy(&a_lo, &g_alo);
            bi_copy(&a_hi, &g_ahi);
        } else if (g_ap_valid && p == g_ap_exp + 1) {
            bi_mul_u64(&g_alo, &g_alo, 10ULL);
            bi_mul_u64(&g_ahi, &g_ahi, 10ULL);
            g_ap_exp = p;
            bi_copy(&a_lo, &g_alo);
            bi_copy(&a_hi, &g_ahi);
        } else {
            bi pw;
            pow10_cached(&pw, p);
            bi_mul(&g_alo, lo, &pw);
            bi_mul(&g_ahi, hi, &pw);
            g_ap_exp = p; g_ap_valid = 1;
            bi_copy(&a_lo, &g_alo);
            bi_copy(&a_hi, &g_ahi);
        }
    } else {
        bi_copy(&a_lo, lo);
        bi_copy(&a_hi, hi);
    }

    if (p >= 0) {
        if (have_lo) {
            bi t;
            bi_shr(&t, &a_lo, S);
            int dropped = bi_low_bits_set(&a_lo, S);
            bi_copy(s_lo, &t);
            if (dropped) bi_inc(s_lo, s_lo);
        } else {
            bi_copy(s_lo, ten_lo);
        }
        if (have_hi) {
            bi t;
            bi_shr(&t, &a_hi, S);
            bi_copy(s_hi, &t);
            if (top && !bi_low_bits_set(&a_hi, S)) {
                bi one; bi_set_u64(&one, 1ULL);
                bi_sub(s_hi, &t, &one);
            }
        } else {
            bi_copy(s_hi, ten_hi);
        }
    } else {
        bi tlo, thi;
        bi_shr(&tlo, &a_lo, S);
        int dlo = bi_low_bits_set(&a_lo, S);
        bi q, r;
        bi_div_pow10(&q, &r, &tlo, -p);
        bi_copy(s_lo, &q);
        if (dlo || !bi_is_zero(&r)) bi_inc(s_lo, s_lo);

        bi_shr(&thi, &a_hi, S);
        bi_div_pow10(&q, &r, &thi, -p);
        bi_copy(s_hi, &q);
        if (top && bi_is_zero(&r)) {
            bi one; bi_set_u64(&one, 1ULL);
            bi_sub(s_hi, &q, &one);
        }
    }

    /* intersect with [10^(k-1), 10^k - 1] */
    if (bi_cmp(s_lo, ten_lo) < 0) bi_copy(s_lo, ten_lo);
    bi one; bi_set_u64(&one, 1ULL);
    bi ten_hi_m1; bi_sub(&ten_hi_m1, ten_hi, &one);
    if (bi_cmp(s_hi, &ten_hi_m1) > 0) bi_copy(s_hi, &ten_hi_m1);

    return bi_cmp(s_lo, s_hi) <= 0;
}

/* |s * 10^(nn-k) - x| for candidate comparison, in units of 2^-S.
 * Returns <0, 0, >0 comparing the distances of candidates a and b. */
static int cmp_dist(const bi *sa, int na, int ka, const bi *sb, int nb, int kb,
                    const bi *x) {
    bi va, vb;
    int pa = ka - na, pb = kb - nb;

    if (pa >= 0) { bi pw; bi_pow10(&pw, pa); bi_mul(&va, sa, &pw); bi_shl(&va, &va, S); }
    else         { bi t, rem; bi_shl(&t, sa, S); bi_div_pow10(&va, &rem, &t, -pa); }

    if (pb >= 0) { bi pw; bi_pow10(&pw, pb); bi_mul(&vb, sb, &pw); bi_shl(&vb, &vb, S); }
    else         { bi t, rem; bi_shl(&t, sb, S); bi_div_pow10(&vb, &rem, &t, -pb); }

    bi da, db;
    if (bi_cmp(&va, x) >= 0) bi_sub(&da, &va, x); else bi_sub(&da, x, &va);
    if (bi_cmp(&vb, x) >= 0) bi_sub(&db, &vb, x); else bi_sub(&db, x, &vb);
    return bi_cmp(&da, &db);
}

/* DEBUG: dump the per-(k,nn) candidate ranges for one double. op 90. */
void dbg_ranges(u64 b) {
    dbl d;
    unpack(b, &d);
    bi x, lo, hi;
    int have_lo, have_hi, top;
    interval_of(b & 0x7FFFFFFFFFFFFFFFULL, &x, &lo, &hi, &have_lo, &have_hi, &top);
    int n = decimal_exponent(d.m, d.e) + 1;
    for (int guard = 0; guard < 3; guard++) {
        bi pp; bi_pow10(&pp, n - 1); bi psc; bi_shl(&psc, &pp, S);
        if (bi_cmp(&x, &psc) < 0) { n--; continue; }
        bi qq; bi_pow10(&qq, n); bi qsc; bi_shl(&qsc, &qq, S);
        if (bi_cmp(&x, &qsc) >= 0) { n++; continue; }
        break;
    }
    om_write_u64((u64)n);
    for (int k = 1; k <= 3; k++) {
        for (int oi = 0; oi < 3; oi++) {
            int nn = n + (oi == 0 ? 0 : (oi == 1 ? -1 : 1));
            bi slo, shi;
            bi tlo, thi; bi_pow10(&tlo, k-1); bi_pow10(&thi, k);
            int ok = s_range(&lo, &hi, have_lo, have_hi, top, k, nn, &tlo, &thi, &slo, &shi);
            om_write_u64((u64)k);
            om_write_u64((u64)nn);
            om_write_u64((u64)ok);
            om_write_u64(slo.n ? slo.l[0] : 0);
            om_write_u64(shi.n ? shi.l[0] : 0);
        }
    }
}



/* One decimal step for the incremental fast path: q = floor(t*10^j / D1),
 * rem = (t*10^j) mod D1. Bring to j+1. */
static void adv10(bi *q, bi *rem, const bi *D1) {
    bi r10, q10;
    bi_mul_u64(&r10, rem, 10ULL);
    bi_mul_u64(&q10, q, 10ULL);
    int dig = 0;
    while (bi_cmp(&r10, D1) >= 0) { bi_sub(&r10, &r10, D1); dig++; }
    if (dig) { bi d; bi_set_u64(&d, (u64)dig); bi_add(&q10, &q10, &d); }
    bi_copy(q, &q10);
    bi_copy(rem, &r10);
}

/* Choose the integer s in [slo, shi] whose value s*10^(nn-k) is closest to x.
 * s_range returns a whole RANGE (the rounding interval is wide for denormals), and
 * the first pass took s_lo blindly: the smallest subnormal printed "3e-324" instead of
 * "5e-324".  Compute target = x * 10^(k-nn) exactly as a rational, round half-to-even
 * to an integer, clamp to the range. */
static void pick_s_in_range(const bi *slo, const bi *shi, const bi *x,
                            int k, int nn, bi *out) {
    if (bi_cmp(slo, shi) == 0) { bi_copy(out, slo); return; }
    int p = k - nn;
    bi A, B;                       /* target = A / (B * 2^S) */
    bi_copy(&A, x);
    bi_set_u64(&B, 1ULL);
    if (p >= 0) { bi p10; bi_pow10(&p10, p); bi_mul(&A, x, &p10); }
    else        { bi_pow10(&B, -p); }

    /* q1 = floor(A / B) */
    bi q1, r1;
    if (B.n == 1 && B.l[0] == 1) bi_copy(&q1, &A);
    else bi_div_pow10(&q1, &r1, &A, -p);
    (void)r1;
    bi q; bi_shr(&q, &q1, S);            /* floor(target) */
    /* exact remainder = A - q * (B << S); compare 2*rem with B<<S */
    bi D; bi_copy(&D, &B); bi_shl(&D, &D, S);
    bi qB; bi_mul(&qB, &q, &B); bi_shl(&qB, &qB, S);
    bi rem; bi_sub(&rem, &A, &qB);
    bi rem2; bi_add(&rem2, &rem, &rem);
    int c = bi_cmp(&rem2, &D);
    if (c > 0 || (c == 0 && (q.n > 0 && (q.l[0] & 1)))) bi_inc(&q, &q);
    if (bi_cmp(&q, slo) < 0) bi_copy(&q, slo);
    if (bi_cmp(&q, shi) > 0) bi_copy(&q, shi);
    bi_copy(out, &q);
}

/* returns the number of bytes written to buf (buf needs >= 32 bytes) */
int fmt_f64(u64 b, char *buf) {
    g_out = buf;
    dbl d;
    unpack(b, &d);

    if (d.special) {
        if (d.m) put_str("NaN"); else put_str(d.neg ? "-Infinity" : "Infinity");
        return (int)(g_out - buf);
    }
    if (d.m == 0) { put_str("0"); return (int)(g_out - buf); }   /* +0 and -0 both "0" */

    bi x, lo, hi;
    int have_lo, have_hi, top;
    interval_of(b & 0x7FFFFFFFFFFFFFFFULL, &x, &lo, &hi, &have_lo, &have_hi, &top);

    /* n such that 10^(n-1) <= x < 10^n — from the exponent, then corrected exactly.
     * The estimate can be off by one, so compare against 10^(n-1) and 10^n and adjust. */
    int n = decimal_exponent(d.m, d.e) + 1;
    for (int guard = 0; guard < 3; guard++) {
        if (!ge_pow10(&x, n - 1)) { n--; continue; }   /* x < 10^(n-1) */
        if (ge_pow10(&x, n))      { n++; continue; }   /* x >= 10^n    */
        break;
    }

    /* Can nn = n-1 or n+1 ever overlap?  Only when the rounding interval crosses
     * a power-of-ten boundary — for almost every x only nn = n can produce a
     * candidate. Testing both extra exponents for every k was most of MAX's cost
     * (3x the expensive p<0 divisions). */
    int allow_m1, allow_p1;
    if (n - 1 >= 0) {
        bi b; bi_pow10(&b, n - 1); bi_shl(&b, &b, S);
        allow_m1 = bi_cmp(&lo, &b) <= 0;
    } else {
        allow_m1 = !ge_pow10(&lo, n - 1);
    }
    if (n >= 0) {
        bi b; bi_pow10(&b, n); bi_shl(&b, &b, S);
        allow_p1 = bi_cmp(&hi, &b) >= 0;
    } else {
        allow_p1 = ge_pow10(&hi, n);
    }

    int best_n = 0, best_k = 0;
    bi best_s; bi_zero(&best_s);
    int found = 0;
    bi ten_lo_k, ten_hi_k;
    bi_zero(&ten_lo_k); bi_zero(&ten_hi_k);

    /* Fast path for x with n > 17 and no decade-boundary neighbour: only nn = n can
     * match, and its k-th range is floor(t / 10^(n-k)). One division at k = 1, then
     * each k is a decimal digit step (x10, compare, subtract) over D1 = 10^(n-1) —
     * no big division per k. This is what removes MAX's multi-million-cycle cost. */
    int fast = (n > 17 && !allow_m1 && !allow_p1);
    bi fD1, f_qlo, f_remlo, f_qhi, f_remhi;
    if (fast) {
        bi tlo, thi;
        bi_shr(&tlo, &lo, S);
        bi_shr(&thi, &hi, S);
        bi_pow10(&fD1, n - 1);
        /* t / D1 has a single-digit quotient here (n is floor(log10 x)+1), so subtract
         * instead of running the expensive chunked division: 0..9 subtractions of an
         * 18-limb number vs ~500 div128 calls. */
        bi_copy(&f_remlo, &tlo);
        bi_set_u64(&f_qlo, 0ULL);
        while (bi_cmp(&f_remlo, &fD1) >= 0) { bi_sub(&f_remlo, &f_remlo, &fD1); bi_inc(&f_qlo, &f_qlo); }
        bi_copy(&f_remhi, &thi);
        bi_set_u64(&f_qhi, 0ULL);
        while (bi_cmp(&f_remhi, &fD1) >= 0) { bi_sub(&f_remhi, &f_remhi, &fD1); bi_inc(&f_qhi, &f_qhi); }
    }

    for (int k = 1; k <= 17 && !found; k++) {
        static const int offs[3] = {0, -1, 1};
        bi cand_s[3];
        int cand_n[3], cand_ok[3];
        int pick = -1;

        /* 10^(k-1) and 10^k built incrementally: one multiply by 10 per k instead of two
         * full pow10s per call. */
        if (k == 1) { bi_set_u64(&ten_lo_k, 1ULL); bi_pow10(&ten_hi_k, 1); }
        else        { bi_mul_u64(&ten_lo_k, &ten_lo_k, 10ULL); bi_mul_u64(&ten_hi_k, &ten_hi_k, 10ULL); }

        for (int oi = 0; oi < 3; oi++) {
            if (oi == 1 && !allow_m1) continue;
            if (oi == 2 && !allow_p1) continue;
            int nn = n + offs[oi];
            bi slo, shi;
            if (fast && oi == 0) {
                bi_copy(&slo, &f_qlo);
                if (bi_low_bits_set(&lo, S) || !bi_is_zero(&f_remlo)) bi_inc(&slo, &slo);
                bi_copy(&shi, &f_qhi);
                if (top && bi_is_zero(&f_remhi)) {
                    bi one; bi_set_u64(&one, 1ULL);
                    bi_sub(&shi, &f_qhi, &one);
                }
                if (bi_cmp(&slo, &ten_lo_k) < 0) bi_copy(&slo, &ten_lo_k);
                bi one; bi_set_u64(&one, 1ULL);
                bi thm; bi_sub(&thm, &ten_hi_k, &one);
                if (bi_cmp(&shi, &thm) > 0) bi_copy(&shi, &thm);
                cand_ok[oi] = bi_cmp(&slo, &shi) <= 0;
            } else {
                cand_ok[oi] = s_range(&lo, &hi, have_lo, have_hi, top, k, nn,
                                      &ten_lo_k, &ten_hi_k, &slo, &shi);
            }
            cand_n[oi] = nn;
            if (!cand_ok[oi]) { cand_s[oi].n = 0; continue; }
            if (bi_cmp(&slo, &shi) == 0) bi_copy(&cand_s[oi], &slo);
            else pick_s_in_range(&slo, &shi, &x, k, nn, &cand_s[oi]);
            if (pick < 0) { pick = oi; continue; }
            int c = cmp_dist(&cand_s[pick], cand_n[pick], k,
                             &cand_s[oi], cand_n[oi], k, &x);
            if (c > 0 || (c == 0 && cand_n[oi] > cand_n[pick])) pick = oi;
        }
        if (fast) {
            adv10(&f_qlo, &f_remlo, &fD1);
            adv10(&f_qhi, &f_remhi, &fD1);
        }

        if (pick >= 0) {
            best_n = cand_n[pick];
            best_k = k;
            bi_copy(&best_s, &cand_s[pick]);
            found = 1;
        }
    }

    if (!found) { put_str("?"); return (int)(g_out - buf); }

    if (d.neg) put_ch('-');

    unsigned char digs[80];
    int sdig = render_digits(&best_s, digs);
    if (sdig < 0) return -1;           /* invariant broken: caller turns this into a nonzero exit */

    /* s may carry fewer digits than k; pad on the left */
    int pad = best_k - sdig;
    unsigned char full[96];
    int total = 0;
    for (int i = 0; i < pad; i++) full[total++] = '0';
    for (int i = 0; i < sdig; i++) full[total++] = digs[i];

    if (best_k <= best_n && best_n <= 21) {                 /* step 6 */
        for (int i = 0; i < total; i++) put_ch(full[i]);
        for (int i = 0; i < best_n - best_k; i++) put_ch('0');
    } else if (best_n > 0 && best_n <= 21) {                /* step 7 */
        for (int i = 0; i < best_n; i++) put_ch(full[i]);
        put_ch('.');
        for (int i = best_n; i < total; i++) put_ch(full[i]);
    } else if (best_n <= 0 && best_n > -6) {                /* step 8 */
        put_str("0.");
        for (int i = 0; i < -best_n; i++) put_ch('0');
        for (int i = 0; i < total; i++) put_ch(full[i]);
    } else {                                                /* steps 9 and 10 */
        if (best_k == 1) {
            put_ch(full[0]);
        } else {
            put_ch(full[0]);
            put_ch('.');
            for (int i = 1; i < total; i++) put_ch(full[i]);
        }
        put_ch('e');
        put_ch((best_n - 1 > 0) ? '+' : '-');
        int ex = best_n - 1;
        put_u64_dec((u64)(ex > 0 ? ex : -ex));
    }
    return (int)(g_out - buf);
}
