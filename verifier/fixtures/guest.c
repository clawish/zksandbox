/* F-08 verifier fixture guest: emits the §3.3.1 minimal binary attested
 * output for a synthetic run of the pinned profile:
 *   u64be(steps_used=42) || u64be(outbound_len=2) || "[]" || result_bytes
 * result_bytes is "fixture-output" (OK) or the canonical INTERNAL_FAULT
 * outcome document (OUTCOME_MODE=1). No hashing or claim JSON in the guest. */
#include <stdint.h>

#define A_LOG 11
#define I_LOG 8
#define O_LOG 8
#define RAM_BASE 0x80000000ULL
#define IN_BASE_ADDR (RAM_BASE + 8ULL * ((1ULL << A_LOG) - (1ULL << (I_LOG + 1))))
#define OUT_BASE_ADDR (RAM_BASE + 8ULL * (((1ULL << A_LOG) - (1ULL << (I_LOG + 1))) + (1ULL << I_LOG)))

#ifndef EXIT_CODE
#define EXIT_CODE 0
#endif
#ifndef OUTCOME_MODE
#define OUTCOME_MODE 0
#endif

int guest_main(void) {
#if OUTCOME_MODE
  const char *res = "{\"status\":\"INTERNAL_FAULT\",\"error\":{\"name\":\"Error\",\"message\":\"runtime internal fault\"}}";
#else
  const char *res = "fixture-output";
#endif
  uint8_t buf[160];
  uint64_t steps = 42;
  uint64_t oblen = 2;
  unsigned n = 0;
  for (int i = 7; i >= 0; i--) buf[n++] = (uint8_t)(steps >> (8 * i));
  for (int i = 7; i >= 0; i--) buf[n++] = (uint8_t)(oblen >> (8 * i));
  buf[n++] = '[';
  buf[n++] = ']';
  for (unsigned i = 0; res[i]; i++) buf[n++] = (uint8_t)res[i];
  uint8_t *out = (uint8_t *)OUT_BASE_ADDR;
  for (int i = 0; i < 8; i++) out[i] = (uint8_t)((uint64_t)n >> (8 * i));
  for (unsigned i = 0; i < n; i++) out[8 + i] = buf[i];
  return EXIT_CODE;
}
