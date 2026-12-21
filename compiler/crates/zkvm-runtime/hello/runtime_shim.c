/* Minimal RT-6a hello-world runtime artifact shim.
 *  - the input region is read once at step 0 (to establish startup marker)
 *  - script body is the AOT-lowered function zf_f0 (lower.mjs -> bridge)
 *  - output region records the hello marker "hello"
 */
#include "zks.h"
extern unsigned long zf_f0(void);
int main(void) {
    volatile unsigned long in_len = zks_input_len();
    (void)in_len;
    zf_f0();
    zks_write("hello", 5);
    return 0;
}
