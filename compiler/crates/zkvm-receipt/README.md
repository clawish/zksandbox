# zkvm-receipt (F-06)

Canonical receipt assembly and host-side verification rules for `spec/zksandbox.md`
§3.3–§3.5.

Implemented:

- **Canonical JSON** (`src/canonical.rs`): compact UTF-8, pinned ECMAScript string
  escaping, canonical decimal numbers, `OwnPropertyKeys` integer-key order,
  duplicate-key rejection, nesting depth ≤ 64.
- **Commitments** (`src/hash.rs`): SHA-384 with §3.4 domain labels for
  `image_id`, `artifact_hash`, `input_hash` (binds `len || input || seed`), and
  `output_hash` (`len || output`), plus the plain
  `SHA-384(canonical_json(outbound_requests))` tuple digest. Digests are 48 bytes /
  96 lowercase hex.
- **Bound input region** (`src/region.rs`): strict parse/build of the §3.5
  `u64be(len artifact) || artifact || u64be(len input) || input || seed[32] ||
  u64be(step_limit) || u64be(run_memory_limit) || u64be(max_cycles)` layout.
- **Receipt** (`src/lib.rs`): exact twelve fields in creation order —
  `{v, image_id, artifact_hash, seal, input_hash, step_limit, run_memory_limit,
  max_cycles, output_hash, steps_used, status, outbound_requests}`.
  `Receipt::from_runtime` assembles it from a completed `zkvm-runtime` run;
  `image_id` is always the manifest hash, never a vk digest. `outbound_requests`
  is the canonical JSON array in call order. Every runtime status (all ten,
  including `INTERNAL_FAULT`) produces a receipt; a non-`OK` receipt's output
  bytes are the canonical outcome document.
- **Claim tuple** (`ClaimTuple`): the ten claimed fields encoded as canonical JSON
  in the §3.3 listing order:
  `{image_id, artifact_hash, input_hash, step_limit, run_memory_limit, max_cycles,
  output_hash, status, steps_used, outbound_requests}` where the last field is
  the lowercase-hex `SHA-384(canonical_json(outbound_requests))` digest (matching
  the F-VS probe's field name). `v` is not claimed.
- **Verify rules** (`verify_receipt`): `VR-B1` seal invalid, `VR-B2` claim/receipt
  field disagreement, `VR-B3` untrusted `image_id`, `VR-B4` unsupported `v`,
  `VR-B5` malformed canonical `outbound_requests`, `VR-B6` supplied output bytes
  do not hash to `output_hash`, `VR-B7` exit code outside the total/injective
  ten-status image (0..9) or a non-`OK` outcome document whose `status` differs,
  `VR-B8` limits disagree with the bound input region. The real seal check is
  supplied by the F-05c backend boundary as a `SealStatement` + validity flag.

Tests: `cargo test -p zkvm-receipt` (`tests/receipt.rs`, 7 tests) covers hash
domain separation, input-region strictness, creation-order canonical round-trip,
non-canonical/schema rejects, all ten statuses (synthetic `INTERNAL_FAULT`
included), exit-code totality/injectivity, and every `VR-B1`…`VR-B8` reject.
