/* TEMPORARY cycle-accounting harness for fmt2.c — NOT part of the probe tree.
 * Calls fmt_f64 on a bit pattern from the input region and writes the result bytes.
 * op 1: run fmt_f64, write result + string.  op 2: write only len prefix. */
#include "om.h"
typedef unsigned long long u64;
extern int fmt_f64(u64 b, char *buf);

int main(void) {
    u64 len = om_input_len();
    if (len < 17) { om_write_u64(0xBAD); return 1; }
    const unsigned char *in = om_input();
    unsigned char op = in[0];
    u64 b = 0;
    for (int i = 7; i >= 0; i--) b = (b << 8) | in[1 + i];
    static char buf[96];
    int n = fmt_f64(b, buf);
    if (n < 0) return 3;
    om_write_u64((u64)n);
    if (op == 1) om_write(buf, (unsigned)n);
    return 0;
}
