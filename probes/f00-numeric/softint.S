/* Soft integer primitives for RV64I strict (no M extension).
 *
 * With -march=rv64i clang lowers every 64-bit *, / and % to libcalls and provides
 * nothing under -nostdlib, so the guest must supply them. These are the plain
 * shift-and-add / shift-and-subtract implementations a runtime would ship; their
 * cost is part of what F-00 measures (a 64x64 multiply is ~520 cycles here).
 *
 * Written in assembly rather than C so the compiler cannot pattern-match the loops
 * back into a multiply instruction -- which, with no M, would become a recursive
 * call to __muldi3.
 */
    .section .text

/* 64x64 -> 128 shift-and-add, processing b from its top bit down.
 *
 * (hi:lo) is the accumulator and is shifted left as a WHOLE each iteration -- the low
 * half's top bit has to be carried into the high half, or a's high bits are lost.
 * 64 iterations, so the accumulator never exceeds 128 bits.
 *
 * unsigned __int128 __muldi3(uint64_t a, uint64_t b)
 * a0 = a, a1 = b -> a0 = low 64, a1 = high 64 (RISC-V 128-bit return convention) */
    .globl __muldi3
    .type __muldi3, @function
__muldi3:
    li    t0, 0              /* lo */
    li    t1, 0              /* hi */
    li    t2, 64
1:
    slli  t3, t1, 1          /* hi <<= 1 */
    srli  t4, t0, 63         /* lo's top bit -> hi's low bit */
    or    t1, t3, t4
    slli  t0, t0, 1          /* lo <<= 1 */
    srli  t3, a1, 63         /* top bit of b */
    beqz  t3, 2f
    add   t0, t0, a0
    sltu  t4, t0, a0         /* carry out of the low add */
    add   t1, t1, t4
2:
    slli  a1, a1, 1          /* b <<= 1 */
    addi  t2, t2, -1
    bnez  t2, 1b
    mv    a0, t0
    mv    a1, t1
    ret
    .size __muldi3, .-__muldi3

/* void mul128(uint64_t a, uint64_t b, uint64_t *hi, uint64_t *lo)
 * a0 = a, a1 = b, a2 = hi, a3 = lo. Same loop, storing both halves. */
    .globl mul128
    .type mul128, @function
mul128:
    li    t0, 0
    li    t1, 0
    li    t2, 64
1:
    slli  t3, t1, 1
    srli  t4, t0, 63
    or    t1, t3, t4
    slli  t0, t0, 1
    srli  t3, a1, 63
    beqz  t3, 2f
    add   t0, t0, a0
    sltu  t4, t0, a0
    add   t1, t1, t4
2:
    slli  a1, a1, 1
    addi  t2, t2, -1
    bnez  t2, 1b
    sd    t1, 0(a2)
    sd    t0, 0(a3)
    ret
    .size mul128, .-mul128

/* uint64_t __udivdi3(uint64_t a, uint64_t b)
 * a0 = a, a1 = b -> a0 = quotient, a1 = remainder (RISC-V libgcc convention). */
    .globl __udivdi3
    .type __udivdi3, @function
__udivdi3:
    li    t0, 0              /* quotient */
    li    t1, 0              /* remainder */
    li    t2, 64
1:
    slli  t0, t0, 1
    slli  t1, t1, 1
    srli  t3, a0, 63
    or    t1, t1, t3         /* r = (r << 1) | next bit of the dividend */
    slli  a0, a0, 1
    bltu  t1, a1, 2f
    sub   t1, t1, a1
    ori   t0, t0, 1
2:
    addi  t2, t2, -1
    bnez  t2, 1b
    mv    a0, t0
    mv    a1, t1
    ret
    .size __udivdi3, .-__udivdi3

/* uint64_t __umoddi3(uint64_t a, uint64_t b) -> remainder in a0 */
    .globl __umoddi3
    .type __umoddi3, @function
__umoddi3:
    addi  sp, sp, -16
    sd    ra, 8(sp)
    call  __udivdi3
    mv    a0, a1
    ld    ra, 8(sp)
    addi  sp, sp, 16
    ret
    .size __umoddi3, .-__umoddi3

/* uint64_t div128(uint64_t hi, uint64_t lo, uint64_t d, uint64_t *rem)
 * a0 = hi, a1 = lo, a2 = d, a3 = rem. Requires hi < d (so the quotient fits in 64
 * bits). The remainder register can carry out of bit 63 during the shift, which is
 * why the carry is tested explicitly instead of comparing the low half alone. */
    .globl div128
    .type div128, @function
div128:
    li    t0, 0              /* quotient */
    mv    t1, a0             /* remainder starts as hi */
    li    t2, 64
1:
    slli  t0, t0, 1
    srli  t3, t1, 63         /* carry out of the remainder */
    slli  t1, t1, 1
    srli  t4, a1, 63
    or    t1, t1, t4
    slli  a1, a1, 1
    bnez  t3, 3f             /* true remainder >= 2^64 > d: always subtract */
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
 * clang emits a call to this for struct assignment (bi_mul's `*r = t`) even under
 * -fno-builtin, and -nostdlib provides nothing. */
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
