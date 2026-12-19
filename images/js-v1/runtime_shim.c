/* F-11 production A=24 claim-emitting runtime shim (0.1.x default image).
 *
 * Real RV64I entry path (A=24, I=12, O=8):
 *  - reads the §3.5 bound input region once at entry;
 *  - invokes the AOT-lowered script entry (ZKVM_ENTRY);
 *  - captures the script's output.write bytes from bridge linear memory;
 *  - hashes artifact / input+seed / program output with the §3.4 SHA-384
 *    domain labels, takes image_id from the §3.2 artifact meta, reads the
 *    run limits from the region, and records a minimal visibly self-counted
 *    value (entry + one per SHA-384 block; NOT the §4.3 per-wasm-op runtime
 *    step counter, and step_limit/max_cycles are not enforced over the lowered
 *    script's execution);
 *  - writes the canonical ten-field claim tuple (§3.3) to the backend output
 *    region and returns the status exit code. Program output bytes remain
 *    separate (captured in bridge memory / supplied to verifier consumers).
 *
 * V-01 claim plumbing only: real runtime metering/limits belong to V-02/V-04
 * or a full runtime-library image.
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
    rt_step();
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
    while (n > 0) {
        u32 take = 128 - s->used;
        if ((u64)take > n) take = (u32)n;
        for (u32 i = 0; i < take; i++) s->buf[s->used + i] = p[i];
        s->used += take; p += take; n -= take;
        if (s->used == 128) { sha384_block(s->h, s->buf); s->used = 0; }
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

static u64 read_be64(const u8 *p) {
    u64 v = 0;
    for (int i = 0; i < 8; i++) v = (v << 8) | p[i];
    return v;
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

int main(void) {
    const u64 input_region_len = om_input_len();
    const u8 *reg = (const u8 *)om_input();
    if (input_region_len < 8) return 9;

    /* §3.5 bound region: u64be(artifact_len)||artifact||u64be(input_len)||input||
     * seed[32]||u64be(step_limit)||u64be(run_memory_limit)||u64be(max_cycles). */
    u64 pos = 0;
    u64 alen = read_be64(reg + pos); pos += 8;
    if (alen > input_region_len - pos) return 9;
    const u8 *artifact = reg + pos; pos += alen;
    if (input_region_len - pos < 8) return 9;
    u64 ilen = read_be64(reg + pos); pos += 8;
    if (ilen > input_region_len - pos) return 9;
    const u8 *input = reg + pos; pos += ilen;
    if (input_region_len - pos < 32 + 24) return 9;
    const u8 *seed = reg + pos; pos += 32;
    u64 lim_step = read_be64(reg + pos); pos += 8;
    u64 lim_mem = read_be64(reg + pos); pos += 8;
    u64 lim_cycles = read_be64(reg + pos); pos += 8;
    if (pos != input_region_len) return 9;
    (void)lim_mem;
    rt_step_limit = lim_step;

    char image_id[96];
    int image_ok = extract_image_id(artifact, alen, image_id);
    rt_step();

    /* Run the AOT-lowered script. Its output.write capture is in bridge linear
     * memory at LINEAR_MEM_BASE + OUTPUT_CAPTURE_OFFSET (u64le len + bytes). */
    ZKVM_ENTRY();
    const volatile u64 *cap_len =
        (const volatile u64 *)(LINEAR_MEM_BASE + OUTPUT_CAPTURE_OFFSET);
    u64 out_len = *cap_len;
    const u8 *program_output =
        (const u8 *)(LINEAR_MEM_BASE + OUTPUT_CAPTURE_OFFSET + 8);

    int status_code = 0;
    if (!image_ok) status_code = 9;
    if (rt_limit_hit) status_code = 5;
    if (status_code == 5) out_len = 0; /* replaced by outcome document below */

    u8 outcome_buf[160];
    const u8 *out_bytes = program_output;
    u64 out_bytes_len = out_len;
    if (status_code != 0) {
        out_bytes_len = build_outcome((char *)outcome_buf, status_code);
        out_bytes = outcome_buf;
    }

    /* Commitments (§3.4) and in-runtime step count. */
    u8 ah[48], ih[48], oh[48], obh[48];
    u8 lenbe[8];

    sha_domain_hash("zksandbox/artifact/v1", 21, 0, artifact, alen, 0, 0, ah);

    put_be64(lenbe, ilen);
    sha_domain_hash("zksandbox/input/v1", 18, lenbe, input, ilen, seed, 32, ih);

    put_be64(lenbe, out_bytes_len);
    sha_domain_hash("zksandbox/output/v1", 19, lenbe, out_bytes, out_bytes_len, 0, 0, oh);

    /* outbound_requests digest = SHA-384(canonical_json([])) = SHA-384("[]"). */
    Sha384 obs;
    sha_init(&obs);
    sha_update(&obs, (const u8 *)"[]", 2);
    sha_final(&obs, obh);

    /* Finalize self-count after all hashing; claim formatting is logical output. */
    u64 final_steps = rt_steps;
    char ahx[96], ihx[96], ohx[96], obx[96];
    hex_str(ahx, ah, 48);
    hex_str(ihx, ih, 48);
    hex_str(ohx, oh, 48);
    hex_str(obx, obh, 48);

    char claim[1024];
    char *p = claim;
    p = put_lit(p, "{\"image_id\":\"");
    for (int i = 0; i < 96; i++) *p++ = image_ok ? image_id[i] : '0';
    p = put_lit(p, "\",\"artifact_hash\":\"");
    for (int i = 0; i < 96; i++) *p++ = ahx[i];
    p = put_lit(p, "\",\"input_hash\":\"");
    for (int i = 0; i < 96; i++) *p++ = ihx[i];
    p = put_lit(p, "\",\"step_limit\":"); p = put_u64(p, lim_step);
    p = put_lit(p, ",\"run_memory_limit\":"); p = put_u64(p, lim_mem);
    p = put_lit(p, ",\"max_cycles\":"); p = put_u64(p, lim_cycles);
    p = put_lit(p, ",\"output_hash\":\"");
    for (int i = 0; i < 96; i++) *p++ = ohx[i];
    p = put_lit(p, "\",\"status\":\""); p = put_lit(p, status_name(status_code));
    p = put_lit(p, "\",\"steps_used\":"); p = put_u64(p, final_steps);
    p = put_lit(p, ",\"outbound_requests\":\"");
    for (int i = 0; i < 96; i++) *p++ = obx[i];
    p = put_lit(p, "\"}");

    om_write(claim, (size_t)(p - claim));
    return status_code;
}

/* Bridge trap ABI stub: outside the receipt model (not a status exit code). */
void wasm_trap(unsigned long code) {
    (void)code;
    __asm__ volatile("li a0, 255\n  li a7, 0\n  ecall");
    for (;;) {}
}
