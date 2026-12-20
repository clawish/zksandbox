/* P-09 custom RV64IM C probe: ALU/text loop (no M instructions). */
int guest_main(void) {
    unsigned long x = 0x12345678ul;
    unsigned long y = 0x5aul;
    unsigned long n = 12ul;
    __asm__ volatile(
        "1:\n\t"
        "xor %0, %0, %1\n\t"
        "add %0, %1, %0\n\t"
        "srli %1, %1, 3\n\t"
        "andi %1, %1, 255\n\t"
        "addi %1, %1, 17\n\t"
        "addi %2, %2, -1\n\t"
        "bnez %2, 1b\n\t"
        : "+r"(x), "+r"(y), "+r"(n));
    return (int)(x & 0xfful);
}
