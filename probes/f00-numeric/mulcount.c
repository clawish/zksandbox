/* F-00 follow-up — EXACT multiply-call counts for the printing primitives.
 *
 * Allan asked (12-14 09:46) why we don't just lean on the mul/div precompiles. The report
 * says "the soft multiply dominates all four primitives" as a reading of four totals; it
 * never counted the calls. This file counts them.
 *
 * Method: a SEPARATE build that wraps mul128 with a counter. The counter is volatile and
 * never read on the timed path, and this binary is NEVER used for cycle measurement —
 * the clean costprobe/sf binaries stay untouched, because instrumentation would change
 * the numbers already reported. Counting here, timing there.
 *
 *   op 30  pow10(300)          -> (calls, total)
 *   op 32  schoolbook 19x19    -> (calls, total)
 *   op 34  mul-by-10 x10       -> (calls, total)
 *   op 36  pass-through baseline (no multiply) -> (0, total)
 */
#include "om.h"

typedef unsigned long long u64;

extern void mul128(u64 a, u64 b, u64 *hi, u64 *lo);

static volatile u64 g_mul_calls = 0;

static void mul128_counted(u64 a, u64 b, u64 *hi, u64 *lo) {
    mul128(a, b, hi, lo);
    g_mul_calls = g_mul_calls + 1;
}

#define NB 64

typedef struct { u64 l[NB]; int n; } bi;

static void bi_zero(bi *a) { for (int i = 0; i < NB; i++) a->l[i] = 0; a->n = 0; }
static void bi_set_u64(bi *a, u64 v) { bi_zero(a); if (v) { a->l[0] = v; a->n = 1; } }
static void bi_trim(bi *a) { while (a->n > 0 && a->l[a->n - 1] == 0) a->n--; }

static void bi_mul_u64(bi *a, u64 m) {
    u64 carry = 0;
    for (int i = 0; i < a->n; i++) {
        u64 hi, lo; mul128_counted(a->l[i], m, &hi, &lo);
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
            u64 hi, lo; mul128_counted(a->l[i], b->l[j], &hi, &lo);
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

static void bi_pow10(bi *r, int p) {
    bi_set_u64(r, 1);
    while (p >= 19) { bi_mul_u64(r, 10000000000000000000ULL); p -= 19; }
    while (p > 0)   { bi_mul_u64(r, 10); p--; }
}

int main(void) {
    if (om_input_len() < 1) return 1;
    unsigned op = om_input()[0];

    switch (op) {
    case 30: { bi r; bi_pow10(&r, 300);
               om_write_u64(g_mul_calls); om_write_u64((u64)r.n); return 0; }
    case 32: { bi a, b, r; bi_pow10(&a, 360); bi_pow10(&b, 360); bi_mul(&a, &b, &r);
               om_write_u64(g_mul_calls); om_write_u64((u64)r.n); return 0; }
    case 34: { bi a; bi_pow10(&a, 720);
               for (int i = 0; i < 10; i++) bi_mul_u64(&a, 10);
               om_write_u64(g_mul_calls); om_write_u64((u64)a.n); return 0; }
    case 36: { om_write_u64(g_mul_calls); om_write_u64(0); return 0; }
    default: return 2;
    }
}
