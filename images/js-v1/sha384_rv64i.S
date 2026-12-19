# F-21a RV64I-strict SHA-384 compression for the production runtime image.
# 80 unrolled-style rounds run as five 16-round iterations over a rolling
# 16-word message schedule held in registers (no w[80] stack array), using
# shift/or rotations and inlined state role rotation (no per-round moves).
# Byte-identical SHA-384 output; no M/A/F/D/C extensions.
# One SHA-512/384 round: state roles are passed in rotated order by the call
# site; the two output role registers are updated in place.
.macro ROUND a,b,c,d,e,f,g,h,w
    ld t4, 0(t6)
    addi t6, t6, 8
    add \h, \h, t4
    add \h, \h, \w
    srli t4, \e, 14
    slli t5, \e, 50
    or t4, t4, t5
    srli t5, \e, 18
    slli ra, \e, 46
    or t5, t5, ra
    xor t4, t4, t5
    srli t5, \e, 41
    slli ra, \e, 23
    or t5, t5, ra
    xor t4, t4, t5
    add \h, \h, t4
    and t4, \e, \f
    not t5, \e
    and t5, t5, \g
    or t4, t4, t5
    add \h, \h, t4
    add \d, \d, \h
    srli t4, \a, 28
    slli t5, \a, 36
    or t4, t4, t5
    srli t5, \a, 34
    slli ra, \a, 30
    or t5, t5, ra
    xor t4, t4, t5
    srli t5, \a, 39
    slli ra, \a, 25
    or t5, t5, ra
    xor t4, t4, t5
    and t5, \a, \b
    or ra, \a, \b
    and ra, \c, ra
    or t5, t5, ra
    add t4, t4, t5
    add \h, \h, t4
.endm

# Rolling 16-word schedule: dst <- dst + sigma0(w1) + w9 + sigma1(w14).
.macro SCHED dst,w1,w9,w14
    srli t4, \w1, 1
    slli t5, \w1, 63
    or t4, t4, t5
    srli t5, \w1, 8
    slli ra, \w1, 56
    or t5, t5, ra
    xor t4, t4, t5
    srli t5, \w1, 7
    xor t4, t4, t5
    srli t5, \w14, 19
    slli ra, \w14, 45
    or t5, t5, ra
    srli ra, \w14, 61
    slli tp, \w14, 3
    or ra, ra, tp
    xor t5, t5, ra
    srli ra, \w14, 6
    xor t5, t5, ra
    add \dst, \dst, t4
    add \dst, \dst, \w9
    add \dst, \dst, t5
.endm

    .text
    .globl sha384_block
    .type sha384_block, @function
    .p2align 2
sha384_block:
    addi sp, sp, -128
    sd ra, 0(sp)
    sd tp, 8(sp)
    sd s0, 16(sp)
    sd s1, 24(sp)
    sd s2, 32(sp)
    sd s3, 40(sp)
    sd s4, 48(sp)
    sd s5, 56(sp)
    sd s6, 64(sp)
    sd s7, 72(sp)
    sd s8, 80(sp)
    sd s9, 88(sp)
    sd s10, 96(sp)
    sd s11, 104(sp)
    sd a0, 112(sp)
    jal ra, .Lload_be64
    mv s0, a0
    jal ra, .Lload_be64
    mv s1, a0
    jal ra, .Lload_be64
    mv s2, a0
    jal ra, .Lload_be64
    mv s3, a0
    jal ra, .Lload_be64
    mv s4, a0
    jal ra, .Lload_be64
    mv s5, a0
    jal ra, .Lload_be64
    mv s6, a0
    jal ra, .Lload_be64
    mv s7, a0
    jal ra, .Lload_be64
    mv s8, a0
    jal ra, .Lload_be64
    mv s9, a0
    jal ra, .Lload_be64
    mv s10, a0
    jal ra, .Lload_be64
    mv s11, a0
    jal ra, .Lload_be64
    mv t0, a0
    jal ra, .Lload_be64
    mv t1, a0
    jal ra, .Lload_be64
    mv t2, a0
    jal ra, .Lload_be64
    mv t3, a0

    ld t6, 112(sp)
    ld a0, 0(t6)
    ld a1, 8(t6)
    ld a2, 16(t6)
    ld a3, 24(t6)
    ld a4, 32(t6)
    ld a5, 40(t6)
    ld a6, 48(t6)
    ld a7, 56(t6)
.Lsha_k_hi0:
    auipc t6, %pcrel_hi(sha384_k)
    addi t6, t6, %pcrel_lo(.Lsha_k_hi0)
    addi t4, t6, 640
    sd t4, 120(sp)
.Lsha_loop:
    ROUND a0,a1,a2,a3,a4,a5,a6,a7,s0
    SCHED s0,s1,s9,t2
    ROUND a7,a0,a1,a2,a3,a4,a5,a6,s1
    SCHED s1,s2,s10,t3
    ROUND a6,a7,a0,a1,a2,a3,a4,a5,s2
    SCHED s2,s3,s11,s0
    ROUND a5,a6,a7,a0,a1,a2,a3,a4,s3
    SCHED s3,s4,t0,s1
    ROUND a4,a5,a6,a7,a0,a1,a2,a3,s4
    SCHED s4,s5,t1,s2
    ROUND a3,a4,a5,a6,a7,a0,a1,a2,s5
    SCHED s5,s6,t2,s3
    ROUND a2,a3,a4,a5,a6,a7,a0,a1,s6
    SCHED s6,s7,t3,s4
    ROUND a1,a2,a3,a4,a5,a6,a7,a0,s7
    SCHED s7,s8,s0,s5
    ROUND a0,a1,a2,a3,a4,a5,a6,a7,s8
    SCHED s8,s9,s1,s6
    ROUND a7,a0,a1,a2,a3,a4,a5,a6,s9
    SCHED s9,s10,s2,s7
    ROUND a6,a7,a0,a1,a2,a3,a4,a5,s10
    SCHED s10,s11,s3,s8
    ROUND a5,a6,a7,a0,a1,a2,a3,a4,s11
    SCHED s11,t0,s4,s9
    ROUND a4,a5,a6,a7,a0,a1,a2,a3,t0
    SCHED t0,t1,s5,s10
    ROUND a3,a4,a5,a6,a7,a0,a1,a2,t1
    SCHED t1,t2,s6,s11
    ROUND a2,a3,a4,a5,a6,a7,a0,a1,t2
    SCHED t2,t3,s7,t0
    ROUND a1,a2,a3,a4,a5,a6,a7,a0,t3
    SCHED t3,s0,s8,t1
    ld t4, 120(sp)
    bne t6, t4, .Lsha_loop
    ld t6, 112(sp)
    ld t4, 0(t6)
    add a0, a0, t4
    sd a0, 0(t6)
    ld t4, 8(t6)
    add a1, a1, t4
    sd a1, 8(t6)
    ld t4, 16(t6)
    add a2, a2, t4
    sd a2, 16(t6)
    ld t4, 24(t6)
    add a3, a3, t4
    sd a3, 24(t6)
    ld t4, 32(t6)
    add a4, a4, t4
    sd a4, 32(t6)
    ld t4, 40(t6)
    add a5, a5, t4
    sd a5, 40(t6)
    ld t4, 48(t6)
    add a6, a6, t4
    sd a6, 48(t6)
    ld t4, 56(t6)
    add a7, a7, t4
    sd a7, 56(t6)
    ld ra, 0(sp)
    ld tp, 8(sp)
    ld s0, 16(sp)
    ld s1, 24(sp)
    ld s2, 32(sp)
    ld s3, 40(sp)
    ld s4, 48(sp)
    ld s5, 56(sp)
    ld s6, 64(sp)
    ld s7, 72(sp)
    ld s8, 80(sp)
    ld s9, 88(sp)
    ld s10, 96(sp)
    ld s11, 104(sp)
    addi sp, sp, 128
    ret
    .size sha384_block, .-sha384_block

# Load one aligned-or-unaligned big-endian 64-bit word from (a1) -> a0; a1 += 8.
.Lload_be64:
    lbu t4, 0(a1)
    lbu t5, 1(a1)
    slli t4, t4, 56
    slli t5, t5, 48
    or a0, t4, t5
    lbu t4, 2(a1)
    lbu t5, 3(a1)
    slli t4, t4, 40
    slli t5, t5, 32
    or t4, t4, t5
    or a0, a0, t4
    lbu t4, 4(a1)
    lbu t5, 5(a1)
    slli t4, t4, 24
    slli t5, t5, 16
    or t4, t4, t5
    or a0, a0, t4
    lbu t4, 6(a1)
    lbu t5, 7(a1)
    slli t4, t4, 8
    or t4, t4, t5
    or a0, a0, t4
    addi a1, a1, 8
    jalr x0, 0(ra)

    .section .rodata
    .p2align 3
sha384_k:
    .quad 0x428a2f98d728ae22
    .quad 0x7137449123ef65cd
    .quad 0xb5c0fbcfec4d3b2f
    .quad 0xe9b5dba58189dbbc
    .quad 0x3956c25bf348b538
    .quad 0x59f111f1b605d019
    .quad 0x923f82a4af194f9b
    .quad 0xab1c5ed5da6d8118
    .quad 0xd807aa98a3030242
    .quad 0x12835b0145706fbe
    .quad 0x243185be4ee4b28c
    .quad 0x550c7dc3d5ffb4e2
    .quad 0x72be5d74f27b896f
    .quad 0x80deb1fe3b1696b1
    .quad 0x9bdc06a725c71235
    .quad 0xc19bf174cf692694
    .quad 0xe49b69c19ef14ad2
    .quad 0xefbe4786384f25e3
    .quad 0x0fc19dc68b8cd5b5
    .quad 0x240ca1cc77ac9c65
    .quad 0x2de92c6f592b0275
    .quad 0x4a7484aa6ea6e483
    .quad 0x5cb0a9dcbd41fbd4
    .quad 0x76f988da831153b5
    .quad 0x983e5152ee66dfab
    .quad 0xa831c66d2db43210
    .quad 0xb00327c898fb213f
    .quad 0xbf597fc7beef0ee4
    .quad 0xc6e00bf33da88fc2
    .quad 0xd5a79147930aa725
    .quad 0x06ca6351e003826f
    .quad 0x142929670a0e6e70
    .quad 0x27b70a8546d22ffc
    .quad 0x2e1b21385c26c926
    .quad 0x4d2c6dfc5ac42aed
    .quad 0x53380d139d95b3df
    .quad 0x650a73548baf63de
    .quad 0x766a0abb3c77b2a8
    .quad 0x81c2c92e47edaee6
    .quad 0x92722c851482353b
    .quad 0xa2bfe8a14cf10364
    .quad 0xa81a664bbc423001
    .quad 0xc24b8b70d0f89791
    .quad 0xc76c51a30654be30
    .quad 0xd192e819d6ef5218
    .quad 0xd69906245565a910
    .quad 0xf40e35855771202a
    .quad 0x106aa07032bbd1b8
    .quad 0x19a4c116b8d2d0c8
    .quad 0x1e376c085141ab53
    .quad 0x2748774cdf8eeb99
    .quad 0x34b0bcb5e19b48a8
    .quad 0x391c0cb3c5c95a63
    .quad 0x4ed8aa4ae3418acb
    .quad 0x5b9cca4f7763e373
    .quad 0x682e6ff3d6b2b8a3
    .quad 0x748f82ee5defb2fc
    .quad 0x78a5636f43172f60
    .quad 0x84c87814a1f0ab72
    .quad 0x8cc702081a6439ec
    .quad 0x90befffa23631e28
    .quad 0xa4506cebde82bde9
    .quad 0xbef9a3f7b2c67915
    .quad 0xc67178f2e372532b
    .quad 0xca273eceea26619c
    .quad 0xd186b8c721c0c207
    .quad 0xeada7dd6cde0eb1e
    .quad 0xf57d4f7fee6ed178
    .quad 0x06f067aa72176fba
    .quad 0x0a637dc5a2c898a6
    .quad 0x113f9804bef90dae
    .quad 0x1b710b35131c471b
    .quad 0x28db77f523047d84
    .quad 0x32caab7b40c72493
    .quad 0x3c9ebe0a15c9bebc
    .quad 0x431d67c49c100d4c
    .quad 0x4cc5d4becb3e42b6
    .quad 0x597f299cfc657e2a
    .quad 0x5fcb6fab3ad6faec
    .quad 0x6c44198c4a475817
