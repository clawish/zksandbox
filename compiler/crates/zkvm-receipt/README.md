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
  receipt-v2 `u64be(len artifact) || artifact || u64be(len input) || input || seed[32] ||
  u64be(run_memory_limit)` layout.
- **Receipt** (`src/lib.rs`): exact nine fields in creation order (`v=2`) —
  `{v, image_id, artifact_hash, seal, input_hash, run_memory_limit, output_hash,
  status, outbound_requests}`. Historical v1 receipts are rejected `VR-B4`, never
  reinterpreted. `Receipt::from_runtime` assembles it from a completed runtime run;
  `image_id` is always the manifest hash, never a vk digest. `outbound_requests` is
  the lowercase-hex SHA-384 digest of the attested `outbound_bytes`. All nine
  runtime statuses (synthetic `INTERNAL_FAULT` included) produce a receipt.
- **Attested output** (`parse_attested_output`/`encode_attested_output`):
  `u64be(outbound_len) || outbound_bytes || result_bytes` (no `steps_used`).
- **Verify rules** (`verify_receipt` / `verify_receipt_with_policy`): `VR-B1` seal
  invalid, `VR-B2` claim/receipt field disagreement, `VR-B3` untrusted `image_id`,
  `VR-B4` unsupported `v`, `VR-B5` malformed canonical `outbound_requests`,
  `VR-B6` supplied output bytes do not hash to `output_hash`, `VR-B7` exit code
  outside the total/injective nine-status image (codes 0..4,6..9; code 5 retired)
  or a non-`OK` outcome document whose `status` differs, `VR-B8`
  `run_memory_limit` disagrees with the bound input region. Optional
  `POLICY-T` enforces `T <= policy_max_T` from the proof-authenticated statement.
  The real seal check is supplied by the F-05c backend boundary as a
  `SealStatement` + validity flag.

Tests: `cargo test -p zkvm-receipt` covers hash domain separation, input-region
strictness, creation-order canonical round-trip, non-canonical/schema rejects,
all nine statuses (synthetic `INTERNAL_FAULT` included), exit-code
totality/injectivity, every `VR-B1`…`VR-B9` reject, optional T policy, and the
pre-proof host memory gate.
