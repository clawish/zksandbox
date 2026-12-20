# Receipts and verification

> User guide. Normative rules: [`../spec/zksandbox.md`](../spec/zksandbox.md) §3.3, §3.4,
> §3.7 and `spec/language/js.md` §4. The current receipt format is **v=2**.

A **receipt** is the public result of a run. It is small JSON plus an opaque proof (`seal`)
and is designed to be verified without re-executing the program.

```json
{
  "v": 2,
  "image_id": "<SHA-384 of the image manifest>",
  "artifact_hash": "<SHA-384 of the artifact bytes>",
  "seal": "<proof bytes, lowercase hex>",
  "input_hash": "<SHA-384 commitment to input_bytes + seed>",
  "run_memory_limit": 67108864,
  "output_hash": "<SHA-384 commitment to output_bytes>",
  "status": "OK",
  "outbound_requests": "<SHA-384 of canonical outbound declarations>"
}
```

Nine fields, in this creation order. There are **no** `step_limit`, `max_cycles` or
`steps_used` fields; guest metering was removed (F-27). The cost of a run is the public
padded trace length `T`, derived from the proof.

## What the seal attests

The seal attests to `(vk digest, T, bound input, attested output, exit_code)`. Receipt
fields are checked against values derived from the attested output, supplied bytes and the
image manifest:

| data | bytes |
|---|---|
| **bound input region** | `u64be(len(artifact)) || artifact || u64be(len(input)) || input || seed(32) || u64be(run_memory_limit)` |
| **attested output** | `u64be(outbound_len) || outbound_bytes || result_bytes` |

The guest does not hash public bytes or build receipt JSON. It writes the minimal attested
output; the host/verifier derive `output_hash`, `outbound_requests`, etc. The proof's
public instance is `T`, the bound input bytes, the attested output, and the backend
`exit_code`.

The status rides on the exit code through a fixed nine-value map:

| status | exit code |
|---|---:|
| `OK` | 0 |
| `ARRAY_BOUNDS` | 1 |
| `SHAPE_MISMATCH` | 2 |
| `STRING_BOUNDARY` | 3 |
| `UNCAUGHT` | 4 |
| `MEMORY_LIMIT` | 6 |
| `CALL_DEPTH_LIMIT` | 7 |
| `OUTPUT_LIMIT` | 8 |
| `INTERNAL_FAULT` | 9 |

Exit code 5 (`STEP_LIMIT`) is retired. On a non-`OK` status, `output_bytes` is a canonical
JSON outcome document written by the runtime.

## Two ways to check a result

1. **Verify by proof** — give the verifier the receipt, artifact bytes, output bytes,
   bound input region and the image manifest/verifying key. It checks the seal and the
   receipt fields. It does **not** re-run the script. This is the path for third parties,
   chains, auditors and future readers.
2. **Verify by re-execution** — rerun the deterministic program on the same artifact,
   input, seed and memory ceiling and compare the output/status. No seal needed.

Because the prover is deterministic (Fiat–Shamir, no RNG), a seal is recomputable; what
must be kept for later re-proof is the small evidence — artifact bytes, input, seed, limit,
image — not necessarily every seal.

## Verification checks / rejects

| reject | meaning |
|---|---|
| `VR-B1` | seal does not validate against the image's verifying key (or is malformed) |
| `VR-B2` | a receipt field disagrees with the value derived from the attested output, supplied bytes or manifest |
| `VR-B3` | unknown or untrusted `image_id` |
| `VR-B4` | unsupported receipt `v` (current verifier: v=2; historical v=1 receipts verify only under their pinned historical verifier/image) |
| `VR-B5` | malformed canonical JSON in `outbound_bytes` / `outbound_requests` |
| `VR-B6` | supplied output bytes do not hash to `output_hash` (output, or outcome document on non-OK) |
| `VR-B7` | unknown exit code, or a non-OK outcome document's `status` disagrees |
| `VR-B8` | receipt `run_memory_limit` disagrees with the bound input region |
| `VR-B9` | malformed attested output (truncated header, length overrun, non-canonical outbound) |

Additional verifier policy: a caller may require `T <= policy_max_T`, using the proof's
public `log_t`. This is the verifier's own policy and has no receipt field (the
`POLICY-T` rejection). Hosts never trust a host-reported step/cycle count.

## Image pins and history

- Every receipt names an `image_id`. The image manifest pins the proving key, machine
  layout, language profile, limits, slot table and precompiles. A verifier must have that
  image (or its pinned verifier) and trust it; a receipt cannot silently switch images.
- Old receipts remain valid under their original image/verifier. Newer images do not
  reinterpret old receipt fields. The v1 receipt format (with `step_limit`, `max_cycles`,
  `steps_used`) is rejected by the current v2 verifier as `VR-B4`; keep v1 verification
  with the historical verifier pin.
- A missing/untrusted image is `VR-B3` — not a reason to guess.
- A host can refuse to prove a run that does not fit its `(A, T)` memory budget. Such a
  refusal is an out-of-model failure: **no proof, no receipt**. A different host with
  enough capacity can prove the same run; the refusal is not a semantic failure.

## What a receipt does not say

- It does not prove the program is *correct* or *safe* — only that the output is what the
  artifact computes on the public input.
- It does not hide the input or output (integrity, not confidentiality).
- It does not carry a price, gas, or step count. Hosts may price a run separately by its
  public padded `T`.
- The backend is unaudited research code; see the audit gate in `spec/zksandbox.md` §8.
