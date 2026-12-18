/* Bridge ABI wrappers for the pinned softfloat runtime symbols (RT-5b). */
typedef unsigned long long u64;
extern u64 f64_add(u64, u64);
extern u64 f64_sub(u64, u64);
extern u64 f64_mul(u64, u64);
extern u64 f64_div(u64, u64);
extern u64 f64_sqrt(u64);

static int sf_is_nan(u64 b) { return ((b >> 52) & 0x7ff) == 0x7ff && (b & 0xfffffffffffffULL) != 0; }
static int sf_is_zero(u64 b) { return (b & 0x7fffffffffffffffULL) == 0; }
static int sf_eq(u64 a, u64 b) {
    if (sf_is_nan(a) || sf_is_nan(b)) return 0;
    if (sf_is_zero(a) && sf_is_zero(b)) return 1;
    return a == b;
}
static int sf_lt(u64 a, u64 b) {
    if (sf_is_nan(a) || sf_is_nan(b)) return 0;
    if (sf_is_zero(a) && sf_is_zero(b)) return 0;
    int sa = (int)(a >> 63), sb = (int)(b >> 63);
    if (sa != sb) return sa != 0;
    u64 aa = a & 0x7fffffffffffffffULL, bb = b & 0x7fffffffffffffffULL;
    if (aa != bb) return sa ? (aa > bb) : (aa < bb);
    return 0;
}
u64 sf_f64_add(u64 a, u64 b) { return f64_add(a, b); }
u64 sf_f64_sub(u64 a, u64 b) { return f64_sub(a, b); }
u64 sf_f64_mul(u64 a, u64 b) { return f64_mul(a, b); }
u64 sf_f64_div(u64 a, u64 b) { return f64_div(a, b); }
u64 sf_f64_sqrt(u64 a) { return f64_sqrt(a); }
u64 sf_fcmp_eq(u64 a, u64 b) { return (u64)sf_eq(a, b); }
u64 sf_fcmp_ne(u64 a, u64 b) { return (u64)!sf_eq(a, b); }
u64 sf_fcmp_lt(u64 a, u64 b) { return (u64)sf_lt(a, b); }
u64 sf_fcmp_gt(u64 a, u64 b) { return (u64)sf_lt(b, a); }
u64 sf_fcmp_le(u64 a, u64 b) { return (u64)(sf_lt(a, b) || sf_eq(a, b)); }
u64 sf_fcmp_ge(u64 a, u64 b) { return (u64)(sf_lt(b, a) || sf_eq(a, b)); }
