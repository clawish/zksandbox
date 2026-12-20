/* F-VS2 scaling / cost probe for the legacy RV64I-compatible guest example
 * (explicitly no M ops in this program).
 *
 * Input: 16 bytes little endian
 *   word 0 = mode  (0 = spin, 1 = software multiply, 2 = sha-ish mixing)
 *   word 1 = n     (iteration count)
 *
 * Output: 8 bytes little endian = accumulated state.
 *
 * Mode 1 exists because this example targets the RV64I-compatible subset:
 * it uses no `mul`
 * instruction, so every multiply a guest performs is a shift-add loop.
 * We measure that cost explicitly.
 */
#include "rt/zks.h"

/* 64x64 -> low 64 multiply, shift-and-add. No M extension available. */
static uint64_t soft_mul(uint64_t a, uint64_t b) {
    uint64_t r = 0;
    for (int i = 0; i < 64; i++) {
        if (b & 1) r += a;
        a <<= 1;
        b >>= 1;
    }
    return r;
}

int main(void) {
    if (zks_input_len() < 16) return 1;
    uint64_t mode = zks_read_u64(0);
    uint64_t n    = zks_read_u64(8);

    volatile uint64_t acc = 0x9e3779b97f4a7c15ull;
    volatile uint64_t sink[8];
    for (int i = 0; i < 8; i++) sink[i] = 0;

    if (mode == 0) {
        /* plain spin: load/add/shift/store, no multiply */
        for (uint64_t i = 0; i < n; i++) {
            acc = acc + i;
            acc = acc ^ (acc << 7);
            sink[i & 7] = acc;
        }
    } else if (mode == 1) {
        /* n software multiplies */
        uint64_t x = acc;
        for (uint64_t i = 0; i < n; i++) {
            x = soft_mul(x ^ i, 0x2545f4914f6cdd1dull) + 1;
        }
        acc = x;
    } else {
        /* xor-shift mixing, 8 rounds per iteration */
        uint64_t x = acc;
        for (uint64_t i = 0; i < n; i++) {
            for (int r = 0; r < 8; r++) {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
            }
            sink[i & 7] = x;
        }
        acc = x;
    }

    zks_write_u64(acc);
    return 0;
}
