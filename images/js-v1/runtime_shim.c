/* F-12/F-23 production A=24 runtime image entry (0.1.x default).
 *
 * Drives the real zkvm-runtime staticlib through the linked C ABI
 * (images/js-v1/runtime-abi, compiled for RV64I-strict):
 *  - zkrt_init parses the §3.5 bound region once (artifact field ignored) and
 *    backs Memory64 with the bridge linear memory at 0x80000000;
 *  - invokes the AOT-lowered script entry (ZKVM_ENTRY), whose readInput(),
 *    __seed(), output.write, crypto.sha256 and outbound.request imports execute
 *    the real runtime slots with no adapter literal substitution;
 *  - the bridge charges one §4.3 step + pinned conservative cycle cost per
 *    executed wasm instruction (zkrt_op) and call-depth enter/leave, and the
 *    runtime enforces step_limit / max_cycles / run_memory_limit /
 *    call-depth / output limits with the pinned statuses and messages;
 *  - emits the minimal binary attested output of §3.3.1:
 *      u64be(steps_used) || u64be(outbound_len) || outbound_bytes || result_bytes
 *    and returns the status exit code. All module commitments/hashes are
 *    derived natively by the host/verifier (no SHA/claim work in the guest).
 */
#include "om.h"

#ifndef ZKVM_ENTRY
#define ZKVM_ENTRY zf_f0
#endif
#define ZKVM_STR2(x) #x
#define ZKVM_STR(x) ZKVM_STR2(x)
extern unsigned long ZKVM_ENTRY(void) __asm__(ZKVM_STR(ZKVM_ENTRY));

typedef unsigned char u8;
typedef unsigned long long u64;

static void put_be64(u8 *p, u64 v) {
    for (int i = 0; i < 8; i++) p[i] = (u8)(v >> (56 - 8 * i));
}

/* F-12 real runtime ABI (Rust staticlib over zkvm-runtime). */
extern int zkrt_init(const unsigned char *region, unsigned long len,
                     unsigned long max_output_bytes, unsigned long max_call_depth);
extern unsigned long zkrt_status_code(void);
extern unsigned long zkrt_steps_used(void);
extern const unsigned char *zkrt_output_ptr(void);
extern unsigned long zkrt_output_len(void);
extern unsigned long zkrt_run_memory_limit(void);
extern const unsigned char *zkrt_outbound_json_ptr(void);
extern unsigned long zkrt_outbound_json_len(void);
extern unsigned long zf_mem_pages;

#ifndef MANIFEST_MAX_OUTPUT_BYTES
#define MANIFEST_MAX_OUTPUT_BYTES 16777216ULL
#endif
#ifndef MANIFEST_MAX_CALL_DEPTH
#define MANIFEST_MAX_CALL_DEPTH 1024ULL
#endif

int main(void) {
    const u64 input_region_len = om_input_len();
    const u8 *reg = (const u8 *)om_input();
    if (!zkrt_init(reg, input_region_len, MANIFEST_MAX_OUTPUT_BYTES, MANIFEST_MAX_CALL_DEPTH)) {
        return 9;
    }
    /* Bridge linear-memory bounds use the same run_memory_limit ceiling so
     * script heap growth past the limit halts cleanly with MEMORY_LIMIT. */
    zf_mem_pages = zkrt_run_memory_limit() >> 16;
    ZKVM_ENTRY();

    const u64 status_code = zkrt_status_code();
    const u64 final_steps = zkrt_steps_used();
    const u64 ob_len = zkrt_outbound_json_len();
    const u8 *ob = zkrt_outbound_json_ptr();
    const u64 out_len = zkrt_output_len();
    const u8 *out = zkrt_output_ptr();

    u8 hdr[16];
    put_be64(hdr, final_steps);
    put_be64(hdr + 8, ob_len);
    om_write(hdr, 16);
    if (ob_len) om_write(ob, (size_t)ob_len);
    if (out_len) om_write(out, (size_t)out_len);
    return (int)status_code;
}

/* Bridge trap ABI stub: outside the receipt model (not a status exit code). */
void wasm_trap(unsigned long code) {
    (void)code;
    __asm__ volatile("li a0, 255\n  li a7, 0\n  ecall");
    for (;;) {}
}

/* Single-threaded guest atomic builtins required by Rust core formatting paths
 * (RV64I-strict has no A extension; runtime is single-threaded). */
unsigned long __atomic_load_1(const volatile void *p) { return *(const volatile unsigned char *)p; }
unsigned long __atomic_load_2(const volatile void *p) { return *(const volatile unsigned short *)p; }
unsigned long __atomic_load_4(const volatile void *p) { return *(const volatile unsigned int *)p; }
unsigned long __atomic_load_8(const volatile void *p) { return *(const volatile unsigned long long *)p; }
void __atomic_store_1(volatile void *p, unsigned long v) { *(volatile unsigned char *)p = (unsigned char)v; }
void __atomic_store_2(volatile void *p, unsigned long v) { *(volatile unsigned short *)p = (unsigned short)v; }
void __atomic_store_4(volatile void *p, unsigned long v) { *(volatile unsigned int *)p = (unsigned int)v; }
void __atomic_store_8(volatile void *p, unsigned long v) { *(volatile unsigned long long *)p = (unsigned long long)v; }
