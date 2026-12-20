/* F-05a minimal runtime image entry shim (local reproduction fixture).
 * The bound input region is read once at entry (step 0); the AOT-lowered hello
 * vector script runs from its generated zf_fN entry symbol; output.write
 * capture bytes in bridge linear memory (MEM_BASE + 0x80000) are appended to the
 * backend output region. */
#include "zks.h"

#ifndef ZKVM_ENTRY
#define ZKVM_ENTRY zf_f0
#endif
#define ZKVM_STR2(x) #x
#define ZKVM_STR(x) ZKVM_STR2(x)
extern unsigned long ZKVM_ENTRY(void) __asm__(ZKVM_STR(ZKVM_ENTRY));

#define LINEAR_MEM_BASE 0x80000000ULL
#define OUTPUT_CAPTURE_OFFSET 0x180000ULL

int main(void) {
    volatile unsigned long input_len = zks_input_len();
    (void)input_len;
    ZKVM_ENTRY();
    const volatile unsigned long *cap_len =
        (const volatile unsigned long *)(LINEAR_MEM_BASE + OUTPUT_CAPTURE_OFFSET);
    unsigned long n = *cap_len;
    if (n > 0) {
        const unsigned char *p = (const unsigned char *)(LINEAR_MEM_BASE + OUTPUT_CAPTURE_OFFSET + 8);
        zks_write(p, (size_t)n);
    }
    return 0;
}

/* Bridge trap ABI stub for the minimal local image: halt with exit code 255. */
void wasm_trap(unsigned long code) {
    (void)code;
    __asm__ volatile("li a0, 255\n  li a7, 0\n  ecall");
    for (;;) {}
}
