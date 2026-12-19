/* V-01a/F-23 minimal attested-output runtime shim for the low-A A=20 image.
 *
 * Real RV64I entry path (A=20, I=12, O=8):
 *  - reads the §3.5 bound input region once at entry (artifact field ignored);
 *  - invokes the AOT-lowered script entry (ZKVM_ENTRY);
 *  - captures the script's output.write bytes from bridge linear memory;
 *  - emits the §3.3.1 minimal attested output:
 *      u64be(steps_used) || u64be(outbound_len) || outbound_bytes || result_bytes
 *    where outbound_bytes is "[]" and result_bytes is captured program output
 *    (OK) or the canonical outcome document (non-OK);
 *  - returns the status exit code. No module hashing/claim work is done in
 *    the guest; commitments are derived natively by the host/verifier.
 *
 * V-01 minimal integration shim: steps_used is a visible in-guest counter
 * (entry only; NOT the §4.3 per-wasm-op runtime step counter), and
 * step_limit/max_cycles are not enforced over lowered script execution. Real
 * runtime metering/limits are covered by the production `images/js-v1/` image.
 */
#include "om.h"

#ifndef ZKVM_ENTRY
#define ZKVM_ENTRY zf_f0
#endif
#define ZKVM_STR2(x) #x
#define ZKVM_STR(x) ZKVM_STR2(x)
extern unsigned long ZKVM_ENTRY(void) __asm__(ZKVM_STR(ZKVM_ENTRY));

#define LINEAR_MEM_BASE 0x80000000ULL
#define OUTPUT_CAPTURE_OFFSET 0x180000ULL

typedef unsigned char u8;
typedef unsigned int u32;
typedef unsigned long long u64;

static u64 rt_steps;
static u64 rt_step_limit;
static int rt_limit_hit;

static void rt_step(void) {
    if (rt_limit_hit) return;
    if (rt_steps >= rt_step_limit) {
        rt_limit_hit = 1;
        return;
    }
    rt_steps++;
}

static u64 read_be64(const u8 *p) {
    u64 v = 0;
    for (int i = 0; i < 8; i++) v = (v << 8) | p[i];
    return v;
}

static void put_be64(u8 *p, u64 v) {
    for (int i = 0; i < 8; i++) p[i] = (u8)(v >> (56 - 8 * i));
}

static char *put_lit(char *p, const char *s) {
    while (*s) *p++ = *s++;
    return p;
}

static const char *status_name(int code) {
    switch (code) {
        case 0: return "OK";
        case 1: return "ARRAY_BOUNDS";
        case 2: return "SHAPE_MISMATCH";
        case 3: return "STRING_BOUNDARY";
        case 4: return "UNCAUGHT";
        case 5: return "STEP_LIMIT";
        case 6: return "MEMORY_LIMIT";
        case 7: return "CALL_DEPTH_LIMIT";
        case 8: return "OUTPUT_LIMIT";
        default: return "INTERNAL_FAULT";
    }
}

static const char *status_message(int code) {
    switch (code) {
        case 1: return "array index out of bounds";
        case 2: return "shape mismatch: value does not conform to declared shape";
        case 3: return "string offset is not on a codepoint boundary";
        case 4: return "uncaught error";
        case 5: return "step limit exceeded";
        case 6: return "memory limit exceeded";
        case 7: return "call depth limit exceeded";
        case 8: return "output limit exceeded";
        default: return "runtime internal fault";
    }
}

static u32 build_outcome(char *out, int code) {
    char *p = out;
    const char *nm = status_name(code);
    const char *msg = status_message(code);
    p = put_lit(p, "{\"status\":\"");
    p = put_lit(p, nm);
    p = put_lit(p, "\",\"error\":{\"name\":\"Error\",\"message\":\"");
    p = put_lit(p, msg);
    p = put_lit(p, "\"}}");
    return (u32)(p - out);
}

int main(void) {
    const u64 input_region_len = om_input_len();
    const u8 *reg = (const u8 *)om_input();
    if (input_region_len < 8) return 9;

    /* §3.5 bound region: u64be(artifact_len)||artifact||u64be(input_len)||input||
     * seed[32]||u64be(step_limit)||u64be(run_memory_limit)||u64be(max_cycles). */
    u64 pos = 0;
    u64 alen = read_be64(reg + pos); pos += 8;
    if (alen > input_region_len - pos) return 9;
    pos += alen; /* artifact field ignored (§3.3.1) */
    if (input_region_len - pos < 8) return 9;
    u64 ilen = read_be64(reg + pos); pos += 8;
    if (ilen > input_region_len - pos) return 9;
    pos += ilen;
    if (input_region_len - pos < 32 + 24) return 9;
    pos += 32;
    u64 lim_step = read_be64(reg + pos); pos += 8;
    pos += 8; /* run_memory_limit */
    pos += 8; /* max_cycles */
    if (pos != input_region_len) return 9;
    rt_step_limit = lim_step;
    rt_step();

    /* Run the AOT-lowered script. Its output.write capture is in bridge linear
     * memory at LINEAR_MEM_BASE + OUTPUT_CAPTURE_OFFSET (u64le len + bytes). */
    ZKVM_ENTRY();
    const volatile u64 *cap_len =
        (const volatile u64 *)(LINEAR_MEM_BASE + OUTPUT_CAPTURE_OFFSET);
    u64 out_len = *cap_len;
    const u8 *program_output =
        (const u8 *)(LINEAR_MEM_BASE + OUTPUT_CAPTURE_OFFSET + 8);

    int status_code = rt_limit_hit ? 5 : 0;
    u8 outcome_buf[160];
    const u8 *out_bytes = program_output;
    u64 out_bytes_len = out_len;
    if (status_code != 0) {
        out_bytes_len = build_outcome((char *)outcome_buf, status_code);
        out_bytes = outcome_buf;
    }

    /* Minimal attested output (§3.3.1): steps || outbound_len || outbound || result.
     * The A=20 shim supports no outbound declarations, so outbound is "[]". */
    u8 hdr[16];
    put_be64(hdr, rt_steps);
    put_be64(hdr + 8, 2);
    om_write(hdr, 16);
    om_write("[]", 2);
    om_write(out_bytes, (size_t)out_bytes_len);
    return status_code;
}

/* Bridge trap ABI stub: outside the receipt model (not a status exit code). */
void wasm_trap(unsigned long code) {
    (void)code;
    __asm__ volatile("li a0, 255\n  li a7, 0\n  ecall");
    for (;;) {}
}
