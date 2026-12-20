#include "rt/om.h"

static inline uint64_t mul_l(uint64_t a, uint64_t b) {
    uint64_t r; __asm__ volatile("mul %0, %1, %2" : "=r"(r) : "r"(a), "r"(b)); return r;
}
static inline uint64_t mul_hu(uint64_t a, uint64_t b) {
    uint64_t r; __asm__ volatile("mulhu %0, %1, %2" : "=r"(r) : "r"(a), "r"(b)); return r;
}
static inline uint64_t div_u(uint64_t a, uint64_t b) {
    uint64_t r; __asm__ volatile("divu %0, %1, %2" : "=r"(r) : "r"(a), "r"(b)); return r;
}

int main(void) {
    if (om_input_len() < 16) return 2;
    uint64_t mode = om_read_u64(0);
    uint64_t n = om_read_u64(8);
    volatile uint64_t acc = 0x9e3779b97f4a7c15ull;
    uint64_t x = acc;
    if (mode == 0) {
        /* tiny: one xor-shift step */
        x ^= x << 7; x ^= x >> 3; acc = x;
    } else if (mode == 1) {
        /* text/byte-style: load-free byte mix with shifts/xor, no M */
        for (uint64_t i = 0; i < n; i++) {
            x ^= x << 7; x ^= x >> 9; x += i;
            acc ^= (x >> ((i & 7) * 8));
        }
    } else if (mode == 2) {
        /* arithmetic path: add/xor/shift only (no M), dense ALU */
        for (uint64_t i = 0; i < n; i++) {
            x = (x + (i * 0x9e3779b97f4a7c15ull)) ^ (x >> 17);
            x = (x << 5) + (x >> 11) + i;
        }
        acc = x;
    } else if (mode == 3) {
        /* M multiply-heavy path: one low + one unsigned-high multiply per iter */
        for (uint64_t i = 0; i < n; i++) {
            uint64_t a = x ^ i;
            uint64_t b = 0x2545f4914f6cdd1dull + i;
            x = mul_l(a, b) ^ mul_hu(a, b) ^ i;
        }
        acc = x;
    } else if (mode == 4) {
        /* numberToString/div-like path: one mul low + one divu per iter */
        for (uint64_t i = 1; i <= n; i++) {
            uint64_t a = x ^ i;
            x = mul_l(a, 0x9e3779b97f4a7c15ull);
            x = div_u(x, 10) + i;
        }
        acc = x;
    } else {
        return 3;
    }
    om_write_u64(acc);
    return 0;
}
