/* F-00 spike, part 2 — Number::toString(x, 10) per js.md annex A.3.
 *
 * *** NOT WORKING. This file is a failed attempt, kept as a record. ***
 *
 * What it tried: keep the hot path free of division by searching digit counts k = 1..17
 * and testing candidate significands s with an exact rounding-interval comparison
 * (multiplies, shifts and compares only).
 *
 * Why it fails: the test is an INTERVAL INDICATOR, not a monotone predicate. For a fixed
 * (n, k), "s * 10^(n-k) rounds to x" is true for s in a contiguous range and false on
 * BOTH sides. A binary search needs a monotone predicate to decide which way to move, so
 * a single probe cannot tell you whether the answer is above or below the probe — it can
 * only tell you "not here". The Python oracle (oracle_a3.py) does not have this problem
 * because it computes the interval bounds directly, which requires DIVIDING by a power of
 * ten. That division is precisely what this attempt was trying to avoid.
 *
 * Symptom, for the record: k=1 cases (1, 0.1, 1e+21, 1e-6, 1e+23, 0.000001) come out
 * correct; anything needing k>=2 digits returns "?" or exhausts the cycle budget.
 *
 * The consequence for F-00 is the interesting part: the shortest-digits search and the
 * exact big-integer comparison are separable, but the SEARCH cannot be done without
 * either (a) a division by a power of ten, or (b) a multiply-free linear scan that is
 * far too slow. Any correct implementation therefore pays for soft division (~726 cycles
 * each) or soft multiplication on a path that cannot be made cheap by cleverness alone.
 * That is a measured constraint on the printing law, not an implementation detail.
 *
 * What a working implementation would need (unverified, left for whoever picks this up):
 *   - scale x's mantissa by 10^k once per k with big-integer multiplication, then compare
 *     against the two rounding-interval bounds computed ONCE per value (not per candidate),
 *     which turns the search into two comparisons per k rather than a search; or
 *   - accept soft division in the hot path and measure it — the cost may be acceptable,
 *     given that printing already runs to hundreds of thousands of cycles.
 */
#include "om.h"

typedef unsigned long long u64;
typedef long long i64;

extern void mul128(u64 a, u64 b, u64 *hi, u64 *lo);
extern u64 __udivdi3(u64 a, u64 b);
extern u64 __umoddi3(u64 a, u64 b);

#define NB 64                      /* 4096 bits: the widest intermediate is ~2400 */
#define M52 (1ULL << 52)

typedef struct { u64 l[NB]; int n; } bi;      /* little-endian, n = used limbs */

static void bi_zero(bi *a) { for (int i = 0; i < NB; i++) a->l[i] = 0; a->n = 0; }
static void bi_set_u64(bi *a, u64 v) { bi_zero(a); if (v) { a->l[0] = v; a->n = 1; } }
static void bi_trim(bi *a) { while (a->n > 0 && a->l[a->n - 1] == 0) a->n--; }

static int bi_cmp(const bi *a, const bi *b) {
    if (a->n != b->n) return a->n < b->n ? -1 : 1;
    for (int i = a->n - 1; i >= 0; i--)
        if (a->l[i] != b->l[i]) return a->l[i] < b->l[i] ? -1 : 1;
    return 0;
}

static void bi_mul_u64(bi *a, u64 m) {
    u64 carry = 0;
    for (int i = 0; i < a->n; i++) {
        u64 hi, lo; mul128(a->l[i], m, &hi, &lo);
        lo += carry; if (lo < carry) hi++;
        a->l[i] = lo; carry = hi;
    }
    if (carry) { a->l[a->n] = carry; a->n++; }
}

static void bi_mul(const bi *a, const bi *b, bi *r) {
    bi t; bi_zero(&t);
    for (int i = 0; i < a->n; i++) {
        u64 carry = 0;
        for (int j = 0; j < b->n; j++) {
            u64 hi, lo; mul128(a->l[i], b->l[j], &hi, &lo);
            u64 s = t.l[i + j] + lo;  u64 c1 = (s < lo);
            s += carry;               u64 c2 = (s < carry);
            t.l[i + j] = s; carry = hi + c1 + c2;
        }
        int k = i + b->n;
        while (carry) { u64 s = t.l[k] + carry; u64 c = (s < carry); t.l[k] = s; carry = c; k++; }
    }
    t.n = a->n + b->n + 2;
    if (t.n > NB) t.n = NB;
    bi_trim(&t);
    *r = t;
}

static void bi_shl(bi *a, int s) {
    if (s <= 0 || a->n == 0) return;
    int ls = s >> 6, bs = s & 63;
    int nn = a->n + ls + (bs ? 1 : 0);
    if (nn > NB) nn = NB;
    for (int i = nn - 1; i >= 0; i--) {
        u64 v = 0; int src = i - ls;
        if (src >= 0 && src < a->n) v |= a->l[src] << bs;
        if (bs && src - 1 >= 0 && src - 1 < a->n) v |= a->l[src - 1] >> (64 - bs);
        a->l[i] = v;
    }
    a->n = nn; bi_trim(a);
}

static void bi_sub(bi *a, const bi *b) {
    u64 borrow = 0;
    for (int i = 0; i < a->n; i++) {
        u64 bv = (i < b->n) ? b->l[i] : 0;
        u64 s = a->l[i] - bv;   u64 c1 = (a->l[i] < bv);
        u64 s2 = s - borrow;    u64 c2 = (s < borrow);
        a->l[i] = s2; borrow = c1 | c2;
    }
    bi_trim(a);
}

static void bi_pow10(bi *r, int p) {
    bi_set_u64(r, 1);
    while (p >= 19) { bi_mul_u64(r, 10000000000000000000ULL); p -= 19; }
    while (p > 0)   { bi_mul_u64(r, 10); p--; }
}

typedef struct { bi num; int p10; int e2; } ev;   /* num * 10^p10 * 2^e2 */

static void ev_common(const ev *A, const ev *B, bi *LA, bi *RB, int *P, int *E) {
    int p = A->p10 < B->p10 ? A->p10 : B->p10;
    int e = A->e2  < B->e2  ? A->e2  : B->e2;
    bi t;
    bi_pow10(&t, A->p10 - p); bi_mul(&A->num, &t, LA); bi_shl(LA, A->e2 - e);
    bi_pow10(&t, B->p10 - p); bi_mul(&B->num, &t, RB); bi_shl(RB, B->e2 - e);
    *P = p; *E = e;
}

typedef struct { u64 m; int e; int sub; int top; int half_below; int odd; } dbl;

static void dbl_unpack(u64 b, dbl *d) {
    int ex = (int)((b >> 52) & 0x7FF);
    u64 fr = b & (M52 - 1);
    if (ex == 0) {
        d->sub = 1; d->m = fr; d->e = -1074;
        while (d->m < M52) { d->m <<= 1; d->e--; }
        d->top = 0; d->half_below = 0; d->odd = (int)(fr & 1);
    } else {
        d->sub = 0; d->m = fr | M52; d->e = ex - 1075;
        d->top = (ex == 0x7FE && fr == 0xFFFFFFFFFFFFF);
        d->half_below = (fr == 0 && ex > 1);
        d->odd = (int)(fr & 1);
    }
}

/* does the exact value D round to this double? 0 exact, 1 rounds (not a tie), -1 no. */
static int rounds_to(const ev *D, const dbl *x) {
    ev X; bi_set_u64(&X.num, x->m); X.p10 = 0; X.e2 = x->e;
    bi LD, RX; int P, E;
    ev_common(D, &X, &LD, &RX, &P, &E);
    int c = bi_cmp(&LD, &RX);
    if (c == 0) return 0;
    bi diff;
    if (c > 0) { diff = LD; bi_sub(&diff, &RX); }
    else       { diff = RX; bi_sub(&diff, &LD); }

    int uexp = x->sub ? -1074 : x->e;
    if (c < 0 && x->half_below) uexp -= 1;
    bi U; bi_pow10(&U, -P); bi_shl(&U, uexp - E);
    bi twice; twice = diff; bi_shl(&twice, 1);
    int r = bi_cmp(&twice, &U);
    if (r < 0) return 1;
    if (r == 0) {
        if (x->top && c > 0) return -1;         /* the overflow boundary goes to infinity */
        return (x->odd == 0) ? 1 : -1;          /* round half to even */
    }
    return -1;
}

static int rounds_probe(u64 s, int p10, const dbl *x) {
    ev D; bi_set_u64(&D.num, s); D.p10 = p10; D.e2 = 0;
    return rounds_to(&D, x);
}

static int put(char *buf, int at, const char *s, int n) {
    for (int i = 0; i < n; i++) buf[at + i] = s[i];
    return at + n;
}
static int put_u64(char *buf, int at, u64 v) {
    char tmp[24]; int n = 0;
    if (v == 0) tmp[n++] = '0';
    while (v) { tmp[n++] = (char)('0' + (int)__umoddi3(v, 10)); v = __udivdi3(v, 10); }
    for (int i = n - 1; i >= 0; i--) buf[at++] = tmp[i];
    return at;
}

static int format(char *buf, int at, int n, int k, u64 s) {
    char d[24]; int dn = 0;
    u64 t = s;
    while (t) { d[dn++] = (char)('0' + (int)__umoddi3(t, 10)); t = __udivdi3(t, 10); }
    for (int i = 0; i < dn / 2; i++) { char c = d[i]; d[i] = d[dn - 1 - i]; d[dn - 1 - i] = c; }
    while (dn < k) d[dn++] = '0';
    d[k] = 0;

    if (k <= n && n <= 21) {
        at = put(buf, at, d, k);
        for (int i = 0; i < n - k; i++) buf[at++] = '0';
        return at;
    }
    if (0 < n && n <= 21) {
        at = put(buf, at, d, n); buf[at++] = '.';
        return put(buf, at, d + n, k - n);
    }
    if (-6 < n && n <= 0) {
        buf[at++] = '0'; buf[at++] = '.';
        for (int i = 0; i < -n; i++) buf[at++] = '0';
        return put(buf, at, d, k);
    }
    if (k == 1) { at = put(buf, at, d, 1); }
    else { buf[at++] = d[0]; buf[at++] = '.'; at = put(buf, at, d + 1, k - 1); }
    buf[at++] = 'e';
    buf[at++] = (n - 1 > 0) ? '+' : '-';
    int ex = (n - 1 > 0) ? (n - 1) : -(n - 1);
    return put_u64(buf, at, (u64)ex);
}

int fmt_f64(u64 b, char *buf) {
    int sign = (int)(b >> 63);
    int ex = (int)((b >> 52) & 0x7FF);
    u64 fr = b & (M52 - 1);
    int at = 0;

    if (ex == 0x7FF) {
        if (fr) return put(buf, 0, "NaN", 3);
        if (sign) buf[at++] = '-';
        return put(buf, at, "Infinity", 8);
    }
    if (ex == 0 && fr == 0) return put(buf, 0, "0", 1);
    if (sign) buf[at++] = '-';

    dbl x; dbl_unpack(b, &x);
    ev X; bi_set_u64(&X.num, x.m); X.p10 = 0; X.e2 = x.e;

    i64 est = ((i64)(x.e + 52) * 19728) >> 16;
    int n0 = (int)est;
    for (int guard = 0; guard < 8; guard++) {
        ev T; bi_set_u64(&T.num, 1); T.p10 = n0 + 1; T.e2 = 0;
        bi L, R; int P, E; ev_common(&T, &X, &L, &R, &P, &E);
        if (bi_cmp(&L, &R) <= 0) { n0++; continue; }
        ev T2; bi_set_u64(&T2.num, 1); T2.p10 = n0; T2.e2 = 0;
        ev_common(&T2, &X, &L, &R, &P, &E);
        if (bi_cmp(&L, &R) > 0) { n0--; continue; }
        break;
    }
    int n = n0 + 1;

    /* THE BROKEN PART — see the header. `rounds_probe` is an interval indicator, so a
     * single probe cannot decide a direction and the binary search below is unsound. */
    for (int k = 1; k <= 17; k++) {
        u64 lo = 1, hi = 1;
        for (int i = 1; i < k; i++) { lo *= 10; hi *= 10; }
        hi *= 10;

        int best_ok = 0, best_n = 0; u64 best_s = 0;
        int best_diff = 2;

        for (int side = 0; side < 3; side++) {
            int nn = (side == 0) ? n : (side == 1 ? n - 1 : n + 1);
            int p = nn - k;
            u64 a = lo, bnd = hi;
            int any = 0;
            if (rounds_probe(lo, p, &x) >= 0) { any = 1; bnd = lo; }
            else {
                while (a + 1 < bnd) {
                    u64 mid = a + ((bnd - a) >> 1);
                    if (rounds_probe(mid, p, &x) >= 0) bnd = mid; else a = mid;
                }
                any = rounds_probe(bnd, p, &x) >= 0;
                if (!any) continue;
                a = bnd;
            }
            u64 s = a;
            int guard = 0;
            while (s < hi && guard < 64) {
                int closer = rounds_probe(s, p, &x);
                if (closer < 0) break;
                if (closer < best_diff || (closer == best_diff && nn > best_n)) {
                    best_diff = closer; best_n = nn; best_s = s; best_ok = 1;
                }
                s++; guard++;
            }
        }
        if (best_ok) return format(buf, at, best_n, k, best_s);
    }
    return put(buf, at, "?", 1);
}
