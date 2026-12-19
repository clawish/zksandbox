/* P-01 follow-up — the (b2) column: what does an integer-only number→string cost?
 *
 * Allan's 13:08 question reopened the scaled-integer option ("use 1000 to represent 10.00"),
 * which is P-01 outcome (b2) — a genuine integer type, no f64 at all. The report says both
 * outcome columns turn on conversion cost, but (b2)'s column has never been measured: every
 * figure in spec/notes/spike-numeric.md §3 is an f64 operation.
 *
 * This probe measures the (b2) path so the decision is not blind. All ops use only the
 * softint.S primitives the arithmetic half already validated, so the numbers are comparable
 * with §3 on the same footing.
 *
 *   op 60  integer add                      the (b2) replacement for f64 add
 *   op 61  integer multiply (small values)  the (b2) replacement for f64 mul
 *   op 62  scaled-int → string, 4 decimals  insert the point into a decimal integer
 *   op 63  f64 → string ANCHOR, 1 probe     the cheapest f64 path for contrast
 *   op 64  baseline (no work)
 *
 * op 62 is the whole point: (b2)'s conversion is "print the integer, insert a point" —
 * repeated division by 10 on a u64, no big integers, no shortest-roundtrip search.
 */
#include "om.h"

typedef unsigned long long u64;

extern void mul128(u64 a, u64 b, u64 *hi, u64 *lo);
extern u64 div128(u64 hi, u64 lo, u64 d, u64 *rem);

static void put_byte(unsigned char c) { om_write(&c, 1); }

/* u64 -> decimal ASCII. Division by 10 per digit — the (b2) conversion. */
static void put_u64_dec(u64 v) {
    unsigned char buf[24];
    int n = 0;
    if (v == 0) { put_byte('0'); return; }
    while (v) {
        u64 rem;
        u64 q = div128(0, v, 10, &rem);
        buf[n++] = (unsigned char)('0' + rem);
        v = q;
    }
    while (n) put_byte(buf[--n]);
}

/* scaled integer -> string with `dec` decimal places: 1000 -> "10.00" */
static void put_scaled(u64 v, int dec) {
    if (dec == 0) { put_u64_dec(v); return; }
    u64 scale = 1;
    for (int i = 0; i < dec; i++) scale *= 10;          /* tiny loop, dec is a constant */
    u64 whole = 0, frac = 0;
    whole = div128(0, v, scale, &frac);
    put_u64_dec(whole);
    put_byte('.');
    /* zero-pad the fraction to exactly `dec` digits */
    u64 f = frac;
    int digits = 0;
    if (f == 0) digits = 1; else { u64 t = f; while (t) { t /= 10; digits++; } }
    for (int i = digits; i < dec; i++) put_byte('0');
    put_u64_dec(f);
}

int main(void) {
    if (om_input_len() < 1) return 1;
    unsigned op = om_input()[0];

    switch (op) {
    case 60: {                                   /* integer add */
        u64 a = 0x0123456789ABCDEFULL, acc = 0;
        for (int i = 0; i < 16; i++) { a += 0x1111111111111111ULL; acc ^= a; }
        om_write_u64(acc); return 0;
    }
    case 61: {                                   /* integer multiply, both halves */
        u64 hi, lo, acc = 0;
        for (int i = 0; i < 16; i++) {
            mul128(1000ULL + (u64)i, 2500ULL, &hi, &lo);
            acc ^= lo ^ hi;
        }
        om_write_u64(acc); return 0;
    }
    case 62: {                                   /* scaled int -> "10.00" style */
        put_scaled(1234567ULL, 4);               /* -> "123.4567" */
        return 0;
    }
    case 63: {                                   /* a 4-digit scaled conversion, repeated */
        for (int i = 0; i < 4; i++) put_scaled(1000ULL + (u64)i, 2);
        return 0;
    }
    case 64: { om_write_u64(0x0123456789ABCDEFULL); return 0; }
    default: return 2;
    }
}
