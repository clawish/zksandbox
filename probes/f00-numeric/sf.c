/* F-00 spike, part 1 — correctly-rounded binary64 arithmetic on RV64I strict (no M).
 *
 * Every operation is integer arithmetic: no hardware multiply, no divide, no FPU.
 * The 64x64 and 128/64 primitives live in softint.S; their cost is part of the
 * measurement.
 *
 * Internal form: value = m * 2^e with m an integer in [2^52, 2^53) (normalised).
 * Results are rounded to nearest, ties to even, NaN canonicalised to
 * 0x7FF8000000000000, +-0 signs preserved — zksandbox spec/language/js.md annex A.2.
 */
#include "om.h"

typedef unsigned long long u64;
typedef long long i64;

extern void mul128(u64 a, u64 b, u64 *hi, u64 *lo);
extern u64 div128(u64 hi, u64 lo, u64 d, u64 *rem);

#define SIGN(b)   ((int)((b) >> 63))
#define EXPO(b)   ((int)(((b) >> 52) & 0x7FF))
#define FRAC(b)   ((b) & 0x000FFFFFFFFFFFFFULL)
#define NAN_BITS  0x7FF8000000000000ULL
#define INF_BITS  0x7FF0000000000000ULL
#define M53       (1ULL << 52)

/* unpack to (sign, m, e) with m in [2^52, 2^53); returns 0 for zero, 1 finite,
 * 2 inf, 3 nan */
static int unpack(u64 b, int *sign, u64 *m, i64 *e) {
    *sign = SIGN(b);
    int ex = EXPO(b);
    u64 f = FRAC(b);
    if (ex == 0x7FF) return f ? 3 : 2;
    if (ex == 0) {
        if (f == 0) { *m = 0; *e = 0; return 0; }
        *m = f; *e = -1074;
        while (*m < M53) { *m <<= 1; (*e)--; }
        return 1;
    }
    *m = f | M53; *e = (i64)ex - 1075;
    return 1;
}

/* round s (53-bit significand in the top bits, 3 GRS bits below) to nearest-even
 * and pack. m may carry into bit 53 after rounding; that is handled here. */
static u64 pack(int sign, u64 s, i64 e) {
    u64 m = s >> 3;
    u64 rb = (s >> 2) & 1, st = s & 3;
    if (rb && (st || (m & 1))) m++;
    if (m == 0) return sign ? 0x8000000000000000ULL : 0;
    if (m == (1ULL << 53)) { m >>= 1; e++; }
    i64 eb = e + 1075;
    u64 sb = sign ? 0x8000000000000000ULL : 0;
    if (eb >= 2047) return sb | INF_BITS;
    if (eb <= 0) {
        int sh = (int)(1 - eb);
        if (sh >= 64) return sb;
        u64 rem = m & ((1ULL << sh) - 1);
        u64 half = 1ULL << (sh - 1);
        u64 m2 = m >> sh;
        if (rem > half || (rem == half && (m2 & 1))) m2++;
        if (m2 >= M53) return sb | M53;          /* rounded up to the smallest normal */
        return sb | m2;
    }
    return sb | ((u64)eb << 52) | (m & (M53 - 1));
}

static u64 canonical_nan(int sign) { (void)sign; return NAN_BITS; }

u64 f64_add(u64 a, u64 b) {
    int sa, sb; u64 ma, mb; i64 ea, eb;
    int ca = unpack(a, &sa, &ma, &ea), cb = unpack(b, &sb, &mb, &eb);
    if (ca == 3 || cb == 3) return canonical_nan(0);
    if (ca == 2 && cb == 2) return (sa == sb) ? a : NAN_BITS;
    if (ca == 2) return a;
    if (cb == 2) return b;
    if (ca == 0 && cb == 0) return (sa & sb) ? 0x8000000000000000ULL : 0;
    if (ca == 0) return b;
    if (cb == 0) return a;

    /* order by magnitude so the larger is first */
    u64 x = ma << 3, y = mb << 3;                 /* 3 GRS bits */
    if (ea < eb || (ea == eb && ma < mb)) {
        int t = sa; sa = sb; sb = t;
        u64 tm = x; x = y; y = tm;
        i64 te = ea; ea = eb; eb = te;
    }
    i64 d = ea - eb;
    u64 sticky = 0;
    if (d >= 64) { sticky = (y != 0); y = 0; }
    else if (d > 0) {
        sticky = (y & ((1ULL << d) - 1)) ? 1 : 0;
        y >>= d;
    }
    y |= sticky;

    int sign = sa;
    u64 s;
    if (sa == sb) {
        s = x + y;                                  /* may carry into bit 56 */
        if (s >= (1ULL << 56)) { s = (s >> 1) | (s & 1); ea++; }
    } else {
        s = x - y;
        if (s == 0) return 0;                       /* exact cancellation -> +0 */
        int sh = 0;
        while (s < (1ULL << 55)) { s <<= 1; sh++; }
        if (sh) s |= (sticky ? 1 : 0);              /* keep the sticky bit */
        ea -= sh;
    }
    return pack(sign, s, ea);
}

u64 f64_sub(u64 a, u64 b) { return f64_add(a, b ^ 0x8000000000000000ULL); }

u64 f64_mul(u64 a, u64 b) {
    int sa, sb; u64 ma, mb; i64 ea, eb;
    int ca = unpack(a, &sa, &ma, &ea), cb = unpack(b, &sb, &mb, &eb);
    int sign = sa ^ sb;
    if (ca == 3 || cb == 3) return canonical_nan(0);
    if ((ca == 2 && cb == 0) || (cb == 2 && ca == 0)) return canonical_nan(0);
    if (ca == 2 || cb == 2) return (sign ? 0x8000000000000000ULL : 0) | INF_BITS;
    if (ca == 0 || cb == 0) return sign ? 0x8000000000000000ULL : 0;

    u64 hi, lo;
    mul128(ma, mb, &hi, &lo);                       /* in [2^104, 2^106) */
    /* pack() wants s in [2^55, 2^56): 53 significand bits + 3 GRS.
     * product >= 2^105  <=>  hi >= 2^41  ->  s = product >> 50
     * product <  2^105                   ->  s = product >> 49 */
    int shift = (hi >= (1ULL << 41)) ? 50 : 49;
    u64 s = (lo >> shift) | (hi << (64 - shift));
    s |= (lo & ((1ULL << shift) - 1)) ? 1 : 0;      /* sticky */
    /* pack reads its input as s * 2^(e-3); the product is s * 2^(ea+eb+shift),
     * so e = ea + eb + shift + 3. */
    return pack(sign, s, ea + eb + shift + 3);
}

u64 f64_div(u64 a, u64 b) {
    int sa, sb; u64 ma, mb; i64 ea, eb;
    int ca = unpack(a, &sa, &ma, &ea), cb = unpack(b, &sb, &mb, &eb);
    int sign = sa ^ sb;
    if (ca == 3 || cb == 3) return canonical_nan(0);
    if (ca == 2 && cb == 2) return canonical_nan(0);
    if (ca == 2) return (sign ? 0x8000000000000000ULL : 0) | INF_BITS;
    if (cb == 2) return sign ? 0x8000000000000000ULL : 0;
    if (cb == 0) return (ca == 0) ? canonical_nan(0) : ((sign ? 0x8000000000000000ULL : 0) | INF_BITS);
    if (ca == 0) return sign ? 0x8000000000000000ULL : 0;

    u64 q, rem;
    i64 e;
    if (ma >= mb) {
        q = div128(ma >> 12, ma << 52, mb, &rem);    /* ma*2^52 / mb, in [2^52, 2^53) */
        e = ea - eb - 52;
    } else {
        q = div128(ma >> 11, ma << 53, mb, &rem);    /* ma*2^53 / mb, in [2^52, 2^53) */
        e = ea - eb - 53;
    }
    /* round to nearest-even on 2*rem vs mb */
    u64 s = q << 3;
    if (rem) {
        /* 2*rem vs mb without overflow: rem < mb <= 2^53, so 2*rem < 2^54 */
        u64 r2 = rem << 1;
        if (r2 > mb || (r2 == mb && (q & 1))) s += 8;  /* round the significand up */
        else s |= 1;                                   /* sticky */
    }
    return pack(sign, s, e);
}

/* integer square root of a 112-bit value N = (hi:lo) with hi < 2^48, returning a
 * 56-bit root and the remainder. Restoring bit-by-bit; the remainder stays below
 * 2^59, so 64-bit registers suffice. */
static u64 isqrt112(u64 hi, u64 lo, u64 *remout) {
    u64 root = 0, r = 0;
    /* 112-bit N consumed as 56 two-bit pairs from the top: bits (111,110) ... (1,0).
     * (Consuming from bit 1 instead would compute sqrt(N >> 1) and could leave the
     * root un-normalised.) */
    for (int i = 55; i >= 0; i--) {
        int bit = i * 2;
        u64 pair = (bit >= 64) ? ((hi >> (bit - 64)) & 3) : ((lo >> bit) & 3);
        r = (r << 2) | pair;
        u64 cand = (root << 2) | 1;
        if (r >= cand) { r -= cand; root = (root << 1) | 1; }
        else root = root << 1;
    }
    *remout = r;
    return root;
}

u64 f64_sqrt(u64 a) {
    int sa; u64 ma; i64 ea;
    int ca = unpack(a, &sa, &ma, &ea);
    if (ca == 3) return canonical_nan(0);
    if (ca == 0) return a;                           /* sqrt(+-0) = +-0 */
    if (sa) return canonical_nan(0);
    if (ca == 2) return a;

    /* x = ma * 2^ea. Write x = m2 * 2^(2*eh) with eh = floor(ea/2). */
    i64 eh = ea >> 1;                                /* floor for negatives too */
    i64 odd = ea - (eh << 1);                        /* 0 or 1 */
    u64 m2 = ma << (odd ? 1 : 0);                    /* < 2^54 */
    /* N = m2 << 58 < 2^112; root < 2^56 */
    u64 hi = m2 >> 6, lo = m2 << 58;
    u64 rem;
    u64 root = isqrt112(hi, lo, &rem);               /* 56 bits: [2^55, 2^56) */
    /* root is 56 bits = 53 significand + 3 GRS; the low 3 bits ARE the GRS field, so
     * they must be kept (the round bit is bit 2). Only the remainder is folded into
     * the sticky bit. */
    u64 s = root | (rem ? 1ULL : 0ULL);
    return pack(0, s, eh - 26);
}

/* ---- harness ----
 * input bytes: [0] op | 0x80 = also print, [1..8] a bits, [9..16] b bits (LE)
 * ops: 1 add 2 sub 3 mul 4 div 5 sqrt 6 print-only(a) 8 mul64 9 div64
 * output: 8 raw result bytes, then the decimal string when the flag is set. */
int main(void) {
    if (om_input_len() < 17) return 1;
    unsigned op = om_input()[0] & 0x7F;
    int want_print = (om_input()[0] & 0x80) != 0;
    u64 a = om_read_u64(1), b = om_read_u64(9);
    u64 r = 0;

    switch (op) {
    case 1: r = f64_add(a, b); break;
    case 2: r = f64_sub(a, b); break;
    case 3: r = f64_mul(a, b); break;
    case 4: r = f64_div(a, b); break;
    case 5: r = f64_sqrt(a); break;
    case 6: r = a; break;                 /* print path only */
    case 8: { u64 hi, lo; mul128(a, b, &hi, &lo); om_write_u64(hi); om_write_u64(lo); return 0; }
    case 9: { u64 rem; u64 q = div128(0, a, b, &rem); om_write_u64(q); om_write_u64(rem); return 0; }
    default: return 2;
    }
    om_write_u64(r);
#ifdef HAVE_FMT
    extern int fmt_f64(u64 b, char *buf);
    if (want_print) {
        char buf[64];
        int n = fmt_f64(r, buf);          /* part 2 — the annex A.3 printer */
        if (n < 0) return 3;              /* bounded-loop invariant violation */
        om_write(buf, (unsigned)n);
    }
#else
    (void)want_print;
#endif
    return 0;
}
