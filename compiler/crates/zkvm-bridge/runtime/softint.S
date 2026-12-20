/* RV64IM integer primitives for the runtime image (F-26.6).
 *
 * The guest target is RV64IM: normal 64-bit multiply/divide/remainder use the
 * hardware M instructions directly. These entry points keep the historical
 * libgcc/softfloat symbol names but execute M multiply (`mul`/`mulhu`) and
 * divide (`divu`/`remu`) instructions. `div128` uses a 128/64 long-division
 * loop whose partial divide is an M `divu`/`remu` pair for the normal
 * softfloat divisor range (d <= 2^53); wider divisors retain a shift-subtract
 * fallback.
 */
    .section .text

/* 64x64 -> 128 product: a0 = low 64, a1 = high 64 (RISC-V 128-bit return). */
    .globl __muldi3
    .type __muldi3, @function
__muldi3:
    mul   t0, a0, a1
    mulhu a1, a0, a1
    mv    a0, t0
    ret
    .size __muldi3, .-__muldi3

/* void mul128(uint64_t a, uint64_t b, uint64_t *hi, uint64_t *lo)
 * a0 = a, a1 = b, a2 = hi, a3 = lo. */
    .globl mul128
    .type mul128, @function
mul128:
    mul   t0, a0, a1
    mulhu t1, a0, a1
    sd    t1, 0(a2)
    sd    t0, 0(a3)
    ret
    .size mul128, .-mul128

/* uint64_t __udivdi3(uint64_t a, uint64_t b)
 * a0 = a, a1 = b -> a0 = quotient, a1 = remainder. */
    .globl __udivdi3
    .type __udivdi3, @function
__udivdi3:
    divu t0, a0, a1
    remu a1, a0, a1
    mv   a0, t0
    ret
    .size __udivdi3, .-__udivdi3

/* uint64_t __umoddi3(uint64_t a, uint64_t b) -> remainder in a0 */
    .globl __umoddi3
    .type __umoddi3, @function
__umoddi3:
    remu a0, a0, a1
    ret
    .size __umoddi3, .-__umoddi3

/* uint64_t div128(uint64_t hi, uint64_t lo, uint64_t d, uint64_t *rem)
 * a0 = hi, a1 = lo, a2 = d, a3 = rem. Requires hi < d (so the quotient fits in
 * 64 bits).
 *
 * Fast path d <= 2^53: consume the 128-bit dividend as one 7-bit chunk followed
 * by eleven 11-bit chunks. With r < d <= 2^53, r*2048 + chunk < 2^64 never
 * overflows, so each partial division is one RV64M `divu` + `remu` pair.
 * Wider divisors use the classic shift-subtract fallback. */
    .globl div128
    .type div128, @function
div128:
    li    t0, 0x20000000000000       /* 1 << 53 */
    bgtu  a2, t0, .Ldiv128_slow
    mv    t0, a0                     /* shift dividend hi */
    mv    t1, a1                     /* shift dividend lo */
    srli  t2, t0, 57                 /* first chunk: top 7 bits */
    mv    t4, t2                     /* remainder after first chunk */
    slli  t0, t0, 7
    srli  t3, t1, 57
    or    t0, t0, t3
    slli  t1, t1, 7
    li    t5, 11
.Ldiv128_chunk:
    srli  t3, t0, 53                 /* next 11 bits */
    slli  t4, t4, 11
    or    t4, t4, t3
    divu  t3, t4, a2
    remu  t4, t4, a2
    slli  t2, t2, 11
    or    t2, t2, t3
    slli  t0, t0, 11
    srli  t3, t1, 53
    or    t0, t0, t3
    slli  t1, t1, 11
    addi  t5, t5, -1
    bnez  t5, .Ldiv128_chunk
    sd    t4, 0(a3)
    mv    a0, t2
    ret

.Ldiv128_slow:
    li    t0, 0                      /* quotient */
    mv    t1, a0                     /* remainder starts as hi */
    li    t2, 64
1:
    slli  t0, t0, 1
    srli  t3, t1, 63                 /* carry out of the remainder */
    slli  t1, t1, 1
    srli  t4, a1, 63
    or    t1, t1, t4
    slli  a1, a1, 1
    bnez  t3, 3f                     /* true remainder >= 2^64 > d: always subtract */
    bltu  t1, a2, 4f
3:
    sub   t1, t1, a2
    ori   t0, t0, 1
4:
    addi  t2, t2, -1
    bnez  t2, 1b
    sd    t1, 0(a3)
    mv    a0, t0
    ret
    .size div128, .-div128

/* void *memcpy(void *dst, const void *src, unsigned long n)
 * clang emits a call to this for struct assignment under -nostdlib. */
    .globl memcpy
    .type memcpy, @function
memcpy:
    mv    t0, a0
1:
    beqz  a2, 2f
    lbu   t1, 0(a1)
    sb    t1, 0(a0)
    addi  a0, a0, 1
    addi  a1, a1, 1
    addi  a2, a2, -1
    j     1b
2:
    mv    a0, t0
    ret
    .size memcpy, .-memcpy
