/* F-00 cost-structure probe — does ANY printing design fit the 2^22 cycle ceiling?
 *
 * fmt.c exhausts 20M cycles on MAX_VALUE, but it recomputes a big pow10 and a schoolbook
 * multiply for EVERY candidate — an implementation cost, not necessarily the law's.
 *
 * This probe measures only PRIMITIVES ALREADY VALIDATED by the arithmetic half (mul128,
 * div128), so every figure is trustworthy. The composite costs (a full long division, a
 * full print) are then computed analytically from these — see spec/notes/spike-numeric.md §5.
 *
 *   op 10  bi_pow10(300)               materialise 10^300 as a big integer
 *   op 12  one schoolbook big multiply ~1200 x ~1200 bits (19 x 19 limbs)
 *   op 13  ten mul-by-10 on 2400 bits  the incremental scaling step of a cheap design
 *   op 14  one 128/64 division step    the per-quotient-limb unit of long division
 */
#include "om.h"

typedef unsigned long long u64;

extern void mul128(u64 a, u64 b, u64 *hi, u64 *lo);
extern u64 div128(u64 hi, u64 lo, u64 d, u64 *rem);

#define NB 64

typedef struct { u64 l[NB]; int n; } bi;

static void bi_zero(bi *a) { for (int i = 0; i < NB; i++) a->l[i] = 0; a->n = 0; }
static void bi_set_u64(bi *a, u64 v) { bi_zero(a); if (v) { a->l[0] = v; a->n = 1; } }
static void bi_trim(bi *a) { while (a->n > 0 && a->l[a->n - 1] == 0) a->n--; }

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

static void bi_pow10(bi *r, int p) {
    bi_set_u64(r, 1);
    while (p >= 19) { bi_mul_u64(r, 10000000000000000000ULL); p -= 19; }
    while (p > 0)   { bi_mul_u64(r, 10); p--; }
}

int main(void) {
    if (om_input_len() < 1) return 1;
    unsigned op = om_input()[0];

    switch (op) {
    case 10: {                              /* bi_pow10(300): ~997 bits, 16 limbs */
        bi r; bi_pow10(&r, 300);
        om_write_u64((u64)r.n);
        om_write_u64(r.l[r.n - 1]);
        return 0;
    }
    case 12: {                              /* schoolbook multiply, ~1196 x ~1196 bits */
        bi a, b, r;
        bi_pow10(&a, 360);
        bi_pow10(&b, 360);
        bi_mul(&a, &b, &r);
        om_write_u64((u64)r.n);
        om_write_u64(r.l[r.n - 1]);
        return 0;
    }
    case 13: {                              /* ten mul-by-10 steps on a 2400-bit value */
        bi a; bi_pow10(&a, 720);
        for (int i = 0; i < 10; i++) bi_mul_u64(&a, 10);
        om_write_u64((u64)a.n);
        om_write_u64(a.l[a.n - 1]);
        return 0;
    }
    case 14: {                              /* one 128/64 division step */
        u64 rem;
        u64 q = div128(0x0123456789ABCDEFULL, 0xFEDCBA9876543210ULL, 0x9E3779B97F4A7C15ULL, &rem);
        om_write_u64(q);
        om_write_u64(rem);
        return 0;
    }
    default: return 2;
    }
}
