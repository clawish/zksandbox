/* Minimal F-49d boundary guest for T=64 (log_t=6) exact-minimum proofs.
 *
 * Ignores input_bytes and emits a constant §3.3.1 attested envelope:
 *   u64be(2) || "[]" || "minT-result-1234"
 * (empty canonical outbound array, 16-byte result), exits 0 so status OK.
 * Kept under 64 cycles so the prover pads to T = 64 = 2^LOG_CYCLES.
 */
#include <stdint.h>

#ifndef A_LOG
#define A_LOG 9
#endif
#ifndef I_LOG
#define I_LOG 7
#endif
#define RAM_BASE 0x80000000ULL
#define OUT_BASE_ADDR (RAM_BASE + 8ULL * (((1ULL << A_LOG) - (1ULL << (I_LOG + 1))) + (1ULL << I_LOG)))

static void wr_le64(uint8_t *p, uint64_t v) {
  for (int i = 0; i < 8; i++) p[i] = (uint8_t)(v >> (8 * i));
}

int guest_main(void) {
  uint8_t *out = (uint8_t *)OUT_BASE_ADDR;
  wr_le64(out, 26);
  out[8] = 0; out[9] = 0; out[10] = 0; out[11] = 0;
  out[12] = 0; out[13] = 0; out[14] = 0; out[15] = 2;
  out[16] = '['; out[17] = ']';
  static const char res[16] = "minT-result-1234";
  for (int i = 0; i < 16; i++) out[18 + i] = (uint8_t)res[i];
  return 0;
}
