/* F-08 verifier fixture guest: computes and writes the canonical 10-field claim
 * tuple for a synthetic run of the pinned profile. It reads the bound input
 * region (A=11,I=8,O=8) and writes the canonical claim tuple to the output
 * region. The fixture generator computes the matching receipt from the proof's
 * public instance. */
#include <stdint.h>

#define A_LOG 11
#define I_LOG 8
#define O_LOG 8
#define RAM_BASE 0x80000000ULL
#define IN_BASE_ADDR (RAM_BASE + 8ULL * ((1ULL << A_LOG) - (1ULL << (I_LOG + 1))))
#define OUT_BASE_ADDR (RAM_BASE + 8ULL * (((1ULL << A_LOG) - (1ULL << (I_LOG + 1))) + (1ULL << I_LOG)))

#ifndef STATUS_NAME
#define STATUS_NAME "OK"
#endif
#ifndef EXIT_CODE
#define EXIT_CODE 0
#endif
#ifndef OUTCOME_MODE
#define OUTCOME_MODE 0
#endif

static uint64_t rotr(uint64_t x, unsigned n) { return (x >> n) | (x << (64 - n)); }

static const uint64_t K[80] = {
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

static void sha384_block(uint64_t *h, const uint8_t *p) {
  uint64_t w[80];
  for (int i = 0; i < 16; i++) {
    uint64_t v = 0;
    for (int j = 0; j < 8; j++) v = (v << 8) | p[i * 8 + j];
    w[i] = v;
  }
  for (int i = 16; i < 80; i++) {
    uint64_t s0 = rotr(w[i - 15], 1) ^ rotr(w[i - 15], 8) ^ (w[i - 15] >> 7);
    uint64_t s1 = rotr(w[i - 2], 19) ^ rotr(w[i - 2], 61) ^ (w[i - 2] >> 6);
    w[i] = w[i - 16] + s0 + w[i - 7] + s1;
  }
  uint64_t a = h[0], b = h[1], c = h[2], d = h[3], e = h[4], f = h[5], g = h[6], hh = h[7];
  for (int i = 0; i < 80; i++) {
    uint64_t S1 = rotr(e, 14) ^ rotr(e, 18) ^ rotr(e, 41);
    uint64_t ch = (e & f) ^ ((~e) & g);
    uint64_t t1 = hh + S1 + ch + K[i] + w[i];
    uint64_t S0 = rotr(a, 28) ^ rotr(a, 34) ^ rotr(a, 39);
    uint64_t maj = (a & b) ^ (a & c) ^ (b & c);
    uint64_t t2 = S0 + maj;
    hh = g; g = f; f = e; e = d + t1; d = c; c = b; b = a; a = t1 + t2;
  }
  h[0] += a; h[1] += b; h[2] += c; h[3] += d;
  h[4] += e; h[5] += f; h[6] += g; h[7] += hh;
}

typedef struct { uint64_t h[8]; uint8_t buf[128]; uint64_t total; unsigned used; } Sha384;

static void sha_init(Sha384 *s) {
  s->h[0]=0xcbbb9d5dc1059ed8ULL; s->h[1]=0x629a292a367cd507ULL;
  s->h[2]=0x9159015a3070dd17ULL; s->h[3]=0x152fecd8f70e5939ULL;
  s->h[4]=0x67332667ffc00b31ULL; s->h[5]=0x8eb44a8768581511ULL;
  s->h[6]=0xdb0c2e0d64f98fa7ULL; s->h[7]=0x47b5481dbefa4fa4ULL;
  s->total = 0; s->used = 0;
}

static void sha_update(Sha384 *s, const uint8_t *p, uint64_t n) {
  s->total += n;
  while (n > 0) {
    unsigned take = 128 - s->used;
    if ((uint64_t)take > n) take = (unsigned)n;
    for (unsigned i = 0; i < take; i++) s->buf[s->used + i] = p[i];
    s->used += take; p += take; n -= take;
    if (s->used == 128) { sha384_block(s->h, s->buf); s->used = 0; }
  }
}

static void sha_final(Sha384 *s, uint8_t out[48]) {
  uint64_t bits = s->total << 3;
  s->buf[s->used++] = 0x80;
  if (s->used > 112) {
    while (s->used < 128) s->buf[s->used++] = 0;
    sha384_block(s->h, s->buf); s->used = 0;
  }
  while (s->used < 112) s->buf[s->used++] = 0;
  for (int i = 0; i < 16; i++) s->buf[112 + i] = 0;
  for (int i = 0; i < 8; i++) s->buf[120 + i] = (uint8_t)(bits >> (56 - 8 * i));
  sha384_block(s->h, s->buf);
  for (int i = 0; i < 6; i++) {
    uint64_t v = s->h[i];
    for (int j = 0; j < 8; j++) out[i * 8 + j] = (uint8_t)(v >> (56 - 8 * j));
  }
}

static const char HEX[16] = "0123456789abcdef";
static void hex_str(char *dst, const uint8_t *src, unsigned n) {
  for (unsigned i = 0; i < n; i++) {
    dst[2*i] = HEX[src[i] >> 4];
    dst[2*i+1] = HEX[src[i] & 15];
  }
}

static uint64_t read_be64(const uint8_t *p) {
  uint64_t v = 0;
  for (int i = 0; i < 8; i++) v = (v << 8) | p[i];
  return v;
}

static char *put_u64(char *p, uint64_t v) {
  static const uint64_t pow10[20] = {
    10000000000000000000ULL, 1000000000000000000ULL, 100000000000000000ULL,
    10000000000000000ULL, 1000000000000000ULL, 100000000000000ULL,
    10000000000000ULL, 1000000000000ULL, 100000000000ULL, 10000000000ULL,
    1000000000ULL, 100000000ULL, 10000000ULL, 1000000ULL, 100000ULL,
    10000ULL, 1000ULL, 100ULL, 10ULL, 1ULL
  };
  int started = 0;
  for (int i = 0; i < 20; i++) {
    uint64_t q = 0, d = pow10[i];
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

static unsigned claim_len;

static void build_claim(char *out, const uint8_t *artifact, uint64_t alen,
                        const uint8_t *input, uint64_t ilen, const uint8_t *seed,
                        uint64_t step_limit, uint64_t mem_limit, uint64_t max_cycles) {
  uint8_t d[48]; char hx[97];
  char *p = out;
  Sha384 s;
  uint8_t z = 0;
  /* Fixture input_bytes is the 96-hex image_id string; copy it into the claim
   * tuple. (No manifest self-reference: the guest code is fixed independent of
   * the key manifest; the generator supplies this run input after keygen.) */
  p = put_lit(p, "{\"image_id\":\"");
  for (uint64_t i = 0; i < 96; i++) *p++ = (i < ilen) ? (char)input[i] : '0';
  /* artifact_hash */
  sha_init(&s); sha_update(&s, (const uint8_t *)"zksandbox/artifact/v1", 21);
  sha_update(&s, &z, 1); sha_update(&s, artifact, alen);
  sha_final(&s, d); hex_str(hx, d, 48); hx[96] = 0;
  p = put_lit(p, "\",\"artifact_hash\":\""); for (int i = 0; i < 96; i++) *p++ = hx[i];
  /* input_hash = H(label || u64be(len input) || input || seed) */
  uint8_t lenbe[8];
  for (int i = 0; i < 8; i++) lenbe[i] = (uint8_t)(ilen >> (56 - 8 * i));
  sha_init(&s); sha_update(&s, (const uint8_t *)"zksandbox/input/v1", 18);
  sha_update(&s, &z, 1); sha_update(&s, lenbe, 8); sha_update(&s, input, ilen); sha_update(&s, seed, 32);
  sha_final(&s, d); hex_str(hx, d, 48); hx[96] = 0;
  p = put_lit(p, "\",\"input_hash\":\""); for (int i = 0; i < 96; i++) *p++ = hx[i];
  p = put_lit(p, "\",\"step_limit\":"); p = put_u64(p, step_limit);
  p = put_lit(p, ",\"run_memory_limit\":"); p = put_u64(p, mem_limit);
  p = put_lit(p, ",\"max_cycles\":"); p = put_u64(p, max_cycles);
#if OUTCOME_MODE
  const char *ob = "{\"status\":\"INTERNAL_FAULT\",\"error\":{\"name\":\"Error\",\"message\":\"runtime internal fault\"}}";
#else
  const char *ob = "fixture-output";
#endif
  uint64_t olen = 0; while (ob[olen]) olen++;
  for (int i = 0; i < 8; i++) lenbe[i] = (uint8_t)(olen >> (56 - 8 * i));
  sha_init(&s); sha_update(&s, (const uint8_t *)"zksandbox/output/v1", 19);
  sha_update(&s, &z, 1); sha_update(&s, lenbe, 8); sha_update(&s, (const uint8_t *)ob, olen);
  sha_final(&s, d); hex_str(hx, d, 48); hx[96] = 0;
  p = put_lit(p, ",\"output_hash\":\""); for (int i = 0; i < 96; i++) *p++ = hx[i];
  p = put_lit(p, "\",\"status\":\""); p = put_lit(p, STATUS_NAME);
  p = put_lit(p, "\",\"steps_used\":42,\"outbound_requests\":\"");
  sha_init(&s); sha_update(&s, (const uint8_t *)"[]", 2);
  sha_final(&s, d); hex_str(hx, d, 48); hx[96] = 0;
  for (int i = 0; i < 96; i++) *p++ = hx[i];
  p = put_lit(p, "\"}");
  claim_len = (unsigned)(p - out);
}

int guest_main(void) {
  /* Input region layout: word 0 = byte length, bound input bytes start at +8. */
  const uint8_t *reg = (const uint8_t *)(IN_BASE_ADDR + 8);
  uint64_t alen = read_be64(reg);
  const uint8_t *artifact = reg + 8;
  const uint8_t *p = artifact + alen;
  uint64_t ilen = read_be64(p);
  const uint8_t *input = p + 8;
  const uint8_t *seed = input + ilen;
  const uint8_t *lim = seed + 32;
  uint64_t step_limit = read_be64(lim);
  uint64_t mem_limit = read_be64(lim + 8);
  uint64_t max_cycles = read_be64(lim + 16);
  char buf[1024];
  build_claim(buf, artifact, alen, input, ilen, seed, step_limit, mem_limit, max_cycles);
  uint8_t *out = (uint8_t *)OUT_BASE_ADDR;
  uint64_t n = claim_len;
  for (int i = 0; i < 8; i++) out[i] = (uint8_t)(n >> (8 * i));
  for (unsigned i = 0; i < claim_len; i++) out[8 + i] = (uint8_t)buf[i];
  return EXIT_CODE;
}
