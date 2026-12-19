/* F-12 production A=24 runtime image entry (0.1.x default).
 *
 * Drives the real zkvm-runtime staticlib through the linked C ABI
 * (images/js-v1/runtime-abi, compiled for RV64I-strict):
 *  - reads the §3.5 bound input region once at entry (I=18);
 *  - zkrt_init parses it into Runtime state (artifact/input/seed/limits) and
 *    backs Memory64 with the bridge linear memory at 0x80000000;
 *  - invokes the AOT-lowered script entry (ZKVM_ENTRY), whose readInput(),
 *    __seed(), output.write, crypto.sha256 and outbound.request imports execute
 *    the real runtime slots with no adapter literal substitution;
 *  - the bridge charges one §4.3 step + pinned conservative cycle cost per
 *    executed wasm instruction (zkrt_op) and call-depth enter/leave, and the
 *    runtime enforces step_limit / max_cycles / run_memory_limit /
 *    call-depth / output limits with the pinned statuses and messages;
 *  - queries the runtime's own status, steps_used, program output, outbound
 *    requests and limits, hashes artifact/input+seed/output with the §3.4
 *    domain labels, and writes the canonical ten-field claim tuple (§3.3) to
 *    the backend output region. Program output bytes stay separate in runtime
 *    state and are committed only through output_hash.
 */
#include "om.h"

#ifndef ZKVM_ENTRY
#define ZKVM_ENTRY zf_f0
#endif
#define ZKVM_STR2(x) #x
#define ZKVM_STR(x) ZKVM_STR2(x)
extern unsigned long ZKVM_ENTRY(void) __asm__(ZKVM_STR(ZKVM_ENTRY));

typedef unsigned char u8;
typedef unsigned int u32;
typedef unsigned long long u64;

/* ---------------- freestanding SHA-384 (no libc / no M extension) -------- */
static u64 rotr(u64 x, unsigned n) { return (x >> n) | (x << (64 - n)); }

static const u64 K[80] = {
  0x428a2f98d728ae22ULL,0x7137449123ef65cdULL,0xb5c0fbcfec4d3b2fULL,0xe9b5dba58189dbbcULL,
  0x3956c25bf348b538ULL,0x59f111f1b605d019ULL,0x923f82a4af194f9bULL,0xab1c5ed5da6d8118ULL,
  0xd807aa98a3030242ULL,0x12835b0145706fbeULL,0x243185be4ee4b28cULL,0x550c7dc3d5ffb4e2ULL,
  0x72be5d74f27b896fULL,0x80deb1fe3b1696b1ULL,0x9bdc06a725c71235ULL,0xc19bf174cf692694ULL,
  0xe49b69c19ef14ad2ULL,0xefbe4786384f25e3ULL,0x0fc19dc68b8cd5b5ULL,0x240ca1cc77ac9c65ULL,
  0x2de92c6f592b0275ULL,0x4a7484aa6ea6e483ULL,0x5cb0a9dcbd41fbd4ULL,0x76f988da831153b5ULL,
  0x983e5152ee66dfabULL,0xa831c66d2db43210ULL,0xb00327c898fb213fULL,0xbf597fc7beef0ee4ULL,
  0xc6e00bf33da88fc2ULL,0xd5a79147930aa725ULL,0x06ca6351e003826fULL,0x142929670a0e6e70ULL,
  0x27b70a8546d22ffcULL,0x2e1b21385c26c926ULL,0x4d2c6dfc5ac42aedULL,0x53380d139d95b3dfULL,
  0x650a73548baf63deULL,0x766a0abb3c77b2a8ULL,0x81c2c92e47edaee6ULL,0x92722c851482353bULL,
  0xa2bfe8a14cf10364ULL,0xa81a664bbc423001ULL,0xc24b8b70d0f89791ULL,0xc76c51a30654be30ULL,
  0xd192e819d6ef5218ULL,0xd69906245565a910ULL,0xf40e35855771202aULL,0x106aa07032bbd1b8ULL,
  0x19a4c116b8d2d0c8ULL,0x1e376c085141ab53ULL,0x2748774cdf8eeb99ULL,0x34b0bcb5e19b48a8ULL,
  0x391c0cb3c5c95a63ULL,0x4ed8aa4ae3418acbULL,0x5b9cca4f7763e373ULL,0x682e6ff3d6b2b8a3ULL,
  0x748f82ee5defb2fcULL,0x78a5636f43172f60ULL,0x84c87814a1f0ab72ULL,0x8cc702081a6439ecULL,
  0x90befffa23631e28ULL,0xa4506cebde82bde9ULL,0xbef9a3f7b2c67915ULL,0xc67178f2e372532bULL,
  0xca273eceea26619cULL,0xd186b8c721c0c207ULL,0xeada7dd6cde0eb1eULL,0xf57d4f7fee6ed178ULL,
  0x06f067aa72176fbaULL,0x0a637dc5a2c898a6ULL,0x113f9804bef90daeULL,0x1b710b35131c471bULL,
  0x28db77f523047d84ULL,0x32caab7b40c72493ULL,0x3c9ebe0a15c9bebcULL,0x431d67c49c100d4cULL,
  0x4cc5d4becb3e42b6ULL,0x597f299cfc657e2aULL,0x5fcb6fab3ad6faecULL,0x6c44198c4a475817ULL
};

static void sha384_block(u64 *h, const u8 *p) {
    u64 w[80];
    for (int i = 0; i < 16; i++) {
        u64 v = 0;
        for (int j = 0; j < 8; j++) v = (v << 8) | p[i * 8 + j];
        w[i] = v;
    }
    for (int i = 16; i < 80; i++) {
        u64 s0 = rotr(w[i - 15], 1) ^ rotr(w[i - 15], 8) ^ (w[i - 15] >> 7);
        u64 s1 = rotr(w[i - 2], 19) ^ rotr(w[i - 2], 61) ^ (w[i - 2] >> 6);
        w[i] = w[i - 16] + s0 + w[i - 7] + s1;
    }
    u64 a = h[0], b = h[1], c = h[2], d = h[3], e = h[4], f = h[5], g = h[6], hh = h[7];
    for (int i = 0; i < 80; i++) {
        u64 S1 = rotr(e, 14) ^ rotr(e, 18) ^ rotr(e, 41);
        u64 ch = (e & f) ^ ((~e) & g);
        u64 t1 = hh + S1 + ch + K[i] + w[i];
        u64 S0 = rotr(a, 28) ^ rotr(a, 34) ^ rotr(a, 39);
        u64 maj = (a & b) ^ (a & c) ^ (b & c);
        u64 t2 = S0 + maj;
        hh = g; g = f; f = e; e = d + t1; d = c; c = b; b = a; a = t1 + t2;
    }
    h[0] += a; h[1] += b; h[2] += c; h[3] += d;
    h[4] += e; h[5] += f; h[6] += g; h[7] += hh;
}

typedef struct {
    u64 h[8];
    u8 buf[128];
    u64 total;
    u32 used;
} Sha384;

static void sha_init(Sha384 *s) {
    s->h[0] = 0xcbbb9d5dc1059ed8ULL; s->h[1] = 0x629a292a367cd507ULL;
    s->h[2] = 0x9159015a3070dd17ULL; s->h[3] = 0x152fecd8f70e5939ULL;
    s->h[4] = 0x67332667ffc00b31ULL; s->h[5] = 0x8eb44a8768581511ULL;
    s->h[6] = 0xdb0c2e0d64f98fa7ULL; s->h[7] = 0x47b5481dbefa4fa4ULL;
    s->total = 0; s->used = 0;
}

static void sha_update(Sha384 *s, const u8 *p, u64 n) {
    s->total += n;
    if (s->used > 0) {
        u32 take = 128 - s->used;
        if ((u64)take > n) take = (u32)n;
        for (u32 i = 0; i < take; i++) s->buf[s->used + i] = p[i];
        s->used += take; p += take; n -= take;
        if (s->used < 128) return;
        sha384_block(s->h, s->buf); s->used = 0;
    }
    while (n >= 128) { sha384_block(s->h, p); p += 128; n -= 128; }
    if (n > 0) {
        for (u32 i = 0; i < (u32)n; i++) s->buf[i] = p[i];
        s->used = (u32)n;
    }
}

static void sha_final(Sha384 *s, u8 out[48]) {
    u64 bits = s->total << 3;
    s->buf[s->used++] = 0x80;
    if (s->used > 112) {
        while (s->used < 128) s->buf[s->used++] = 0;
        sha384_block(s->h, s->buf); s->used = 0;
    }
    while (s->used < 112) s->buf[s->used++] = 0;
    for (int i = 0; i < 16; i++) s->buf[112 + i] = 0;
    for (int i = 0; i < 8; i++) s->buf[120 + i] = (u8)(bits >> (56 - 8 * i));
    sha384_block(s->h, s->buf);
    for (int i = 0; i < 6; i++) {
        u64 v = s->h[i];
        for (int j = 0; j < 8; j++) out[i * 8 + j] = (u8)(v >> (56 - 8 * j));
    }
}

static const char HEX[16] = "0123456789abcdef";

static void hex_str(char *dst, const u8 *src, u32 n) {
    for (u32 i = 0; i < n; i++) {
        dst[2 * i] = HEX[src[i] >> 4];
        dst[2 * i + 1] = HEX[src[i] & 15];
    }
}

static void put_be64(u8 *p, u64 v) {
    for (int i = 0; i < 8; i++) p[i] = (u8)(v >> (56 - 8 * i));
}

static char *put_u64(char *p, u64 v) {
    static const u64 pow10[20] = {
        10000000000000000000ULL, 1000000000000000000ULL, 100000000000000000ULL,
        10000000000000000ULL, 1000000000000000ULL, 100000000000000ULL,
        10000000000000ULL, 1000000000000ULL, 100000000000ULL, 10000000000ULL,
        1000000000ULL, 100000000ULL, 10000000ULL, 1000000ULL, 100000ULL,
        10000ULL, 1000ULL, 100ULL, 10ULL, 1ULL
    };
    int started = 0;
    for (int i = 0; i < 20; i++) {
        u64 q = 0, d = pow10[i];
        while (v >= d) { v -= d; q++; }
        if (q || started || i == 19) {
            *p++ = (char)('0' + q);
            started = 1;
        }
    }
    return p;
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

/* Extract "image_id":"<96 hex>" from the §3.2 artifact meta. */
static int extract_image_id(const u8 *artifact, u64 alen, char out[96]) {
    if (alen < 12) return 0;
    static const u8 magic[8] = { 'Z','K','S','B','A','R','T',1 };
    for (int i = 0; i < 8; i++) if (artifact[i] != magic[i]) return 0;
    u32 meta_len = ((u32)artifact[10] << 8) | artifact[11];
    if ((u64)12 + meta_len > alen) return 0;
    const u8 *meta = artifact + 12;
    static const char needle[] = "\"image_id\":\"";
    for (u32 i = 0; i + 12 + 96 <= meta_len; i++) {
        int ok = 1;
        for (int j = 0; j < 12; j++) {
            if (meta[i + j] != (u8)needle[j]) { ok = 0; break; }
        }
        if (ok) {
            for (int j = 0; j < 96; j++) out[j] = (char)meta[i + 12 + j];
            return 1;
        }
    }
    return 0;
}

static void sha_domain_hash(const char *label, u32 label_len,
                            const u8 *lenbe_or_null, const u8 *data, u64 data_len,
                            const u8 *extra, u64 extra_len, u8 out[48]) {
    Sha384 s;
    sha_init(&s);
    sha_update(&s, (const u8 *)label, label_len);
    u8 z = 0;
    sha_update(&s, &z, 1);
    if (lenbe_or_null) sha_update(&s, lenbe_or_null, 8);
    if (data_len) sha_update(&s, data, data_len);
    if (extra_len) sha_update(&s, extra, extra_len);
    sha_final(&s, out);
}

/* F-12 real runtime ABI (Rust staticlib over zkvm-runtime). */
extern int zkrt_init(const unsigned char *region, unsigned long len,
                     unsigned long max_output_bytes, unsigned long max_call_depth);
extern unsigned long zkrt_status_code(void);
extern unsigned long zkrt_steps_used(void);
extern const unsigned char *zkrt_output_ptr(void);
extern unsigned long zkrt_output_len(void);
extern const unsigned char *zkrt_artifact_ptr(void);
extern unsigned long zkrt_artifact_len(void);
extern const unsigned char *zkrt_input_ptr(void);
extern unsigned long zkrt_input_len(void);
extern const unsigned char *zkrt_seed_ptr(void);
extern unsigned long zkrt_step_limit(void);
extern unsigned long zkrt_run_memory_limit(void);
extern unsigned long zkrt_max_cycles(void);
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
    /* The F-12 image runtime parsed the §3.5 region once in zkrt_init and
     * provides readInput/__seed/slots/meters through the real zkvm-runtime.
     * Bridge linear-memory bounds use the same run_memory_limit ceiling so
     * script heap growth past the limit halts cleanly with MEMORY_LIMIT. */
    zf_mem_pages = zkrt_run_memory_limit() >> 16;
    ZKVM_ENTRY();

    const u64 status_code = zkrt_status_code();
    const u64 alen = zkrt_artifact_len();
    const u8 *artifact = zkrt_artifact_ptr();
    const u64 ilen = zkrt_input_len();
    const u8 *input = zkrt_input_ptr();
    const u8 *seed = zkrt_seed_ptr();
    const u64 lim_step = zkrt_step_limit();
    const u64 lim_mem = zkrt_run_memory_limit();
    const u64 lim_cycles = zkrt_max_cycles();
    const u64 out_bytes_len = zkrt_output_len();
    const u8 *out_bytes = zkrt_output_ptr();
    const u64 final_steps = zkrt_steps_used();

    char image_id[96];
    int image_ok = extract_image_id(artifact, alen, image_id);
    if (!image_ok) {
        om_write("{\"status\":\"INTERNAL_FAULT\",\"error\":{\"name\":\"Error\",\"message\":\"runtime internal fault\"}}", 87);
        return 9;
    }

    /* Commitments (§3.4) over actual runtime fields/output. */
    u8 ah[48], ih[48], oh[48], obh[48];
    u8 lenbe[8];
    sha_domain_hash("zksandbox/artifact/v1", 21, 0, artifact, alen, 0, 0, ah);
    put_be64(lenbe, ilen);
    sha_domain_hash("zksandbox/input/v1", 18, lenbe, input, ilen, seed, 32, ih);
    put_be64(lenbe, out_bytes_len);
    sha_domain_hash("zksandbox/output/v1", 19, lenbe, out_bytes, out_bytes_len, 0, 0, oh);
    const u8 *ob_json = zkrt_outbound_json_ptr();
    u64 ob_len = zkrt_outbound_json_len();
    Sha384 obs;
    sha_init(&obs);
    sha_update(&obs, ob_json, ob_len);
    sha_final(&obs, obh);

    char ahx[96], ihx[96], ohx[96], obx[96];
    hex_str(ahx, ah, 48);
    hex_str(ihx, ih, 48);
    hex_str(ohx, oh, 48);
    hex_str(obx, obh, 48);

    char claim[1024];
    char *p = claim;
    p = put_lit(p, "{\"image_id\":\"");
    for (int i = 0; i < 96; i++) *p++ = image_id[i];
    p = put_lit(p, "\",\"artifact_hash\":\"");
    for (int i = 0; i < 96; i++) *p++ = ahx[i];
    p = put_lit(p, "\",\"input_hash\":\"");
    for (int i = 0; i < 96; i++) *p++ = ihx[i];
    p = put_lit(p, "\",\"step_limit\":"); p = put_u64(p, lim_step);
    p = put_lit(p, ",\"run_memory_limit\":"); p = put_u64(p, lim_mem);
    p = put_lit(p, ",\"max_cycles\":"); p = put_u64(p, lim_cycles);
    p = put_lit(p, ",\"output_hash\":\"");
    for (int i = 0; i < 96; i++) *p++ = ohx[i];
    p = put_lit(p, "\",\"status\":\"");
    p = put_lit(p, status_name((int)status_code));
    p = put_lit(p, "\",\"steps_used\":"); p = put_u64(p, final_steps);
    p = put_lit(p, ",\"outbound_requests\":\"");
    for (int i = 0; i < 96; i++) *p++ = obx[i];
    p = put_lit(p, "\"}");

    om_write(claim, (size_t)(p - claim));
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
