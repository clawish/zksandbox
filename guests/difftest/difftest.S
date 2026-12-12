/* Differential test program: pure-register RV64I, no loads/stores.
 *
 * Exercises: lui, addi, add, sub, sll, srl, sra, slli, srli, srai,
 * slt, sltu, xor, or, and, addiw, addw, subw, sllw, srlw, sraw,
 * slliw, srliw, sraiw, beq, bne, blt, bge, bltu, bgeu, ecall.
 *
 * Deliberately avoided: loads/stores (the two implementations use different
 * memory maps), jalr (data-dependent target), auipc (pc-relative).
 *
 * Observable: x10 (a0) at halt. Registers x25..x30 are branch guards --
 * each stays 0 if the preceding branch was taken, and becomes 999 if not,
 * so a mis-evaluated branch corrupts the checksum.
 */
    .section .text.init, "ax"
    .globl _start
_start:
    /* ---- seed constants ---- */
    addi x1, x0, 0x123         /* x1 = 291 */
    lui  x2, 0xdeadc           /* x2 = 0xffffffffdeadc000 */
    addi x2, x2, -0x123        /* x2 = 0xffffffffdeadbedd */

    /* ---- 64-bit ALU ---- */
    add  x3, x1, x2
    sub  x4, x2, x1
    sll  x5, x2, x1            /* shift amount = x1 & 63 = 35 */
    srl  x6, x2, x1
    sra  x7, x2, x1
    slli x8, x2, 13
    srli x9, x2, 13
    srai x10, x2, 13
    slt  x11, x2, x1           /* signed: x2 < x1 -> 1 */
    sltu x12, x2, x1           /* unsigned: x2 < x1 -> 0 */
    xor  x13, x1, x2
    or   x14, x1, x2
    and  x15, x1, x2

    /* ---- 32-bit word ops (result sign-extended to 64) ---- */
    addiw x16, x2, 5
    addw x17, x2, x1
    subw x18, x1, x2
    sllw x19, x2, x1
    srlw x20, x2, x1
    sraw x21, x2, x1
    slliw x22, x2, 7
    srliw x23, x2, 7
    sraiw x24, x2, 7

    /* ---- branches: each must be taken, skipping two instructions ---- */
    beq  x1, x1, 8
    addi x25, x0, 999
    addi x25, x0, 999
    bne  x1, x2, 8
    addi x26, x0, 999
    addi x26, x0, 999
    blt  x2, x1, 8
    addi x27, x0, 999
    addi x27, x0, 999
    bge  x1, x2, 8
    addi x28, x0, 999
    addi x28, x0, 999
    bltu x1, x2, 8
    addi x29, x0, 999
    addi x29, x0, 999
    bgeu x2, x1, 8
    addi x30, x0, 999
    addi x30, x0, 999

    /* ---- fold everything into x5 (seeded with its own value) ---- */
    add  x5, x5, x3
    xor  x5, x5, x4
    add  x5, x5, x6
    xor  x5, x5, x7
    add  x5, x5, x8
    xor  x5, x5, x9
    add  x5, x5, x10
    xor  x5, x5, x11
    add  x5, x5, x12
    xor  x5, x5, x13
    add  x5, x5, x14
    xor  x5, x5, x15
    add  x5, x5, x16
    xor  x5, x5, x17
    add  x5, x5, x18
    xor  x5, x5, x19
    add  x5, x5, x20
    xor  x5, x5, x21
    add  x5, x5, x22
    xor  x5, x5, x23
    add  x5, x5, x24
    /* branch guards: all must be 0 */
    add  x5, x5, x25
    add  x5, x5, x26
    add  x5, x5, x27
    add  x5, x5, x28
    add  x5, x5, x29
    add  x5, x5, x30

    /* ---- loop: 291 iterations, backward branch ---- */
    addi x31, x0, 0
loop:
    add  x5, x5, x31
    addi x31, x31, 1
    blt  x31, x1, loop

    /* ---- halt with a0 = checksum ---- */
    add  x10, x5, x0
    addi x17, x0, 0            /* a7 = 0: open-magnetar requires this for HALT */
    ecall
1:  j    1b
