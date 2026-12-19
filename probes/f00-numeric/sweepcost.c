/* F-00 follow-up — the mul-by-10 sweep cost, measured NET of its setup.
 *
 * costprobe.c op 13 reported 105,140 cycles for "ten mul-by-10 steps on 2400 bits", but
 * that op ALSO runs bi_pow10(&a, 720) first — and mulcount.c shows pow10(720) alone makes
 * 1,303 soft-multiply calls at ~600 cycles each, i.e. ~780k cycles. A total of 105,140 is
 * therefore impossible for op 13 as written. The sweep figure in spec/notes/spike-numeric.md §5
 * needs re-measuring before the "anchored printer fits at 0.48x" conclusion can stand.
 *
 * This probe measures the sweep by DIFFERENCE, with a setup small enough to stay inside
 * this box's free memory:
 *
 *   op 50  pow10(300)                       -> 16 limbs  (setup only)
 *   op 51  pow10(300) + 1 x bi_mul_u64(a,10)
 *   op 52  pow10(300) + 10 x bi_mul_u64(a,10)
 *
 * net per sweep = (op52 - op50) / 10, and since a sweep on an n-limb value makes exactly
 * n mul128 calls (counted in mulcount.c), net per call follows. Cost is linear in limb
 * count, so a 2400-bit (38-limb) sweep is 38 calls, not a re-measurement.
 */
#include "om.h"

typedef unsigned long long u64;

extern void mul128(u64 a, u64 b, u64 *hi, u64 *lo);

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

static void bi_pow10(bi *r, int p) {
    bi_set_u64(r, 1);
    while (p >= 19) { bi_mul_u64(r, 10000000000000000000ULL); p -= 19; }
    while (p > 0)   { bi_mul_u64(r, 10); p--; }
}

int main(void) {
    if (om_input_len() < 1) return 1;
    unsigned op = om_input()[0];

    switch (op) {
    case 50: { bi a; bi_pow10(&a, 300);
               om_write_u64((u64)a.n); om_write_u64(a.l[a.n-1]); return 0; }
    case 51: { bi a; bi_pow10(&a, 300);
               bi_mul_u64(&a, 10);
               om_write_u64((u64)a.n); om_write_u64(a.l[a.n-1]); return 0; }
    case 52: { bi a; bi_pow10(&a, 300);
               for (int i = 0; i < 10; i++) bi_mul_u64(&a, 10);
               om_write_u64((u64)a.n); om_write_u64(a.l[a.n-1]); return 0; }
    default: return 2;
    }
}
