/* F-49d single-fault vector fixture guest.
 *
 * Reads its entire run input from the bound input region and emits the exact
 * §3.3.1 minimal attested output envelope plus a chosen exit code, so one
 * pinned image/manifest/vk can produce real seals for many one-fault vectors:
 *
 * input_bytes = u64le(ob_len) || outbound_bytes || u64le(res_len) ||
 *               result_bytes || u64le(exit_code)
 * output      = u64le(attested_len) || u64be(ob_len) || outbound_bytes || result_bytes
 * return      = exit_code (a0)
 *
 * The output region encodes its declared length as a little-endian u64 word
 * followed by the attested bytes (the same canonical region format as
 * verifier/fixtures/guest.c). No hashing or claim JSON in the guest.
 */
#include <stdint.h>

#ifndef A_LOG
#define A_LOG 11
#endif
#ifndef I_LOG
#define I_LOG 8
#endif
#define RAM_BASE 0x80000000ULL
#define IN_BASE_ADDR (RAM_BASE + 8ULL * ((1ULL << A_LOG) - (1ULL << (I_LOG + 1))))
#define OUT_BASE_ADDR (RAM_BASE + 8ULL * (((1ULL << A_LOG) - (1ULL << (I_LOG + 1))) + (1ULL << I_LOG)))
#ifndef ARTIFACT_LEN
#define ARTIFACT_LEN 432ULL /* overridden by gen_f49d.py -DARTIFACT_LEN= */
#endif

static uint64_t rd_le64(const uint8_t *p) {
  uint64_t v = 0;
  for (int i = 0; i < 8; i++) v |= (uint64_t)p[i] << (8 * i);
  return v;
}
static void wr_le64(uint8_t *p, uint64_t v) {
  for (int i = 0; i < 8; i++) p[i] = (uint8_t)(v >> (8 * i));
}

int guest_main(void) {
  const uint8_t *in = (const uint8_t *)IN_BASE_ADDR;
  /* encode_region prepends len(data) as word 0, so raw region byte k lives
   * at in + 8 + k. Region = u64be(artifact_len) || artifact ||
   * u64be(input_len) || input || seed || limit, so input data starts at
   * in + 8 + 16 + ARTIFACT_LEN = in + 24 + ARTIFACT_LEN. */
  const uint8_t *p = in + 24 + ARTIFACT_LEN;
  uint64_t ob_len = rd_le64(p); p += 8;
  const uint8_t *ob = p; p += ob_len;
  uint64_t res_len = rd_le64(p); p += 8;
  const uint8_t *res = p; p += res_len;
  uint64_t exit_code = rd_le64(p);

  uint8_t *out = (uint8_t *)OUT_BASE_ADDR;
  uint64_t attested_len = 8 + ob_len + res_len;
  wr_le64(out, attested_len);
  uint8_t *q = out + 8;
  for (int i = 7; i >= 0; i--) *q++ = (uint8_t)(ob_len >> (8 * i));
  for (uint64_t i = 0; i < ob_len; i++) *q++ = ob[i];
  for (uint64_t i = 0; i < res_len; i++) *q++ = res[i];
  return (int)exit_code;
}
