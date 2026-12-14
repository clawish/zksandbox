/* F-00 follow-up — what does a soft multiply ACTUALLY cost at the multipliers printing uses?
 *
 * The report's 728-cycle soft-multiply figure was measured once, against the fixed probe
 * constant 0xFEDCBA9876543210 (popcount 32). But mul128 in softint.S is shift-and-add over
 * 64 iterations with a CONDITIONAL add only when the multiplier's bit is set — so its cost
 * depends on the multiplier's popcount.
 *
 * mulcount.c showed pow10(300) makes 342 multiply calls inside 212,759 measured cycles.
 * 342 x 728 = 248,976 > 212,759, which is impossible — so the real per-call cost at
 * printing's multipliers is well below 728. This probe measures it directly, which is what
 * turns "the multiply dominates" from a reading of four totals into a number.
 *
 *   op 40  mul128 against 0xFEDCBA9876543210 (popcount 32) — the report's constant
 *   op 41  mul128 against 10^19            (popcount 19) — pow10's big step
 *   op 42  mul128 against 10               (popcount 2)  — pow10's small step / the x10 sweep
 *   op 43  mul128 against 0xFFFFFFFFFFFFFFFF (popcount 64) — the worst case
 *   op 44  pass-through baseline, no multiply
 */
#include "om.h"

typedef unsigned long long u64;

extern void mul128(u64 a, u64 b, u64 *hi, u64 *lo);

/* Call mul128 n times with a varying operand so the compiler cannot fold the loop. */
#define REPS 16

static void drive(u64 a, u64 b) {
    u64 hi, lo;
    u64 acc = 0;
    for (int i = 0; i < REPS; i++) {
        mul128(a + (u64)i, b, &hi, &lo);
        acc ^= lo ^ hi;
    }
    om_write_u64(acc);
}

int main(void) {
    if (om_input_len() < 1) return 1;
    unsigned op = om_input()[0];

    switch (op) {
    case 40: drive(0x0123456789ABCDEFULL, 0xFEDCBA9876543210ULL); return 0;
    case 41: drive(0x0123456789ABCDEFULL, 10000000000000000000ULL); return 0;
    case 42: drive(0x0123456789ABCDEFULL, 10ULL); return 0;
    case 43: drive(0x0123456789ABCDEFULL, 0xFFFFFFFFFFFFFFFFULL); return 0;
    case 44: om_write_u64(0x0123456789ABCDEFULL); return 0;   /* no multiply at all */
    default: return 2;
    }
}
