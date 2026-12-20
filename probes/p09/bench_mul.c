/* P-09 custom RV64IM C probe: one mul + one mulhu per guest. */
int guest_main(void) {
    unsigned long a = 0x12345678ul, b = 0x9abcdef1ul;
    unsigned long lo, hi;
    __asm__ volatile("mul %0, %1, %2" : "=&r"(lo) : "r"(a), "r"(b));
    __asm__ volatile("mulhu %0, %1, %2" : "=&r"(hi) : "r"(a), "r"(b));
    return (int)((lo ^ hi) & 0xfful);
}
