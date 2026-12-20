/* P-09 custom RV64IM C probe: one mul + one divu per guest. */
int guest_main(void) {
    unsigned long a = 0xfedcba98ul, b = 0x12345ul;
    unsigned long lo, q;
    __asm__ volatile("mul %0, %1, %2" : "=&r"(lo) : "r"(a), "r"(b));
    __asm__ volatile("divu %0, %1, %2" : "=&r"(q) : "r"(a), "r"(b));
    return (int)((lo ^ q) & 0xfful);
}
