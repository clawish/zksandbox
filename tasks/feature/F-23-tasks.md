# F-23 — minimal attested output: move commitments out of the guest

**Status:** done (2026-12-20). **Type:** feature.

## Job

Implement the 2026-12-20 ruling (`spec/zksandbox.md` §3.3.1): the proof traces only what
the script actually runs. The guest emits a minimal binary attested output and the
backend exit code; all SHA-384 commitments, the outbound digest and the claim fields
are derived **natively** by the host/verifier. Hello's ~1.8M cycles of SHA-384 over the
ELF (of ~1.9M total) must disappear; aim for script-sized cycles and a much smaller T.

## Read first

- `spec/zksandbox.md` §3.3.1 (normative), §3.3 (v1 history), §3.4 (hash formulas), §3.5
  (region layout; unchanged, artifact field ignored by v2 runtimes), §7 V-01 item 2
- `spec/notes/p04-hello-memory.md`, `spec/notes/p05-dense-vs-trace.md` (why: trace ≈420 B/cycle)
- `images/js-v1/runtime_shim.c` (SHA-384 + claim emission to delete), `runtime-abi/`,
  `compiler/crates/zkvm-receipt/`, `verifier/`, `compiler/crates/zkvm-backend/`,
  `verifier/v01-e2e.mjs`

## Deliverables (three slices, one commit each, pushed)

- [x] **F-23a — guest minimal attested output.** Runtime/shim emits exactly
      `u64be(steps_used) || u64be(outbound_len) || outbound_bytes || result_bytes`
      (result_bytes = output bytes on OK / outcome document otherwise), exit code as
      today. Remove SHA-384 (all of it), claim-tuple assembly, outbound digest and
      artifact reading from the guest. Region layout unchanged; artifact field ignored.
      Runtime keeps counters/limits, slot semantics (canonical outbound JSON), output
      capture, outcome documents.
- [x] **F-23b — native derivation + verifier v2.** Host derives receipt fields FROM the
      attested output + supplied bytes: steps_used (header), outbound digest
      SHA-384(outbound_bytes) with canonical-array check (VR-B5), output_hash §3.4 over
      result_bytes (VR-B6 supplied-output equality), artifact_hash/input_hash/image_id
      (§3.4/manifest), status from exit_code (VR-B7), limits from region (VR-B8).
      Receipt `v` stays `1`; **VR-B9** malformed attested output; update `VR-B2`/`B5`/`B8`
      definitions per §3.4. Update `zkvm-receipt`, `zkvm-backend` adapter, `verifier.wasm`,
      harnesses and vectors as required; no other wire changes. No legacy claim-tuple path
      is kept.
- [x] **F-23c — new production image + real proof + evidence.** Rebuild `images/js-v1/`
      (new ELF/image_id), measure hello/outbound cycles & RSS and pick the minimal
      admissible padded T (expect far below 2^22); real A=24 proof verified by
      `om verify`, `zkvm-backend::verify`, F-08 wasm, tamper `VR-B6`; refresh
      V-01/V-05 evidence; evidence note `spec/notes/f23-minimal-attested-output.md`;
      TASKS/PLAN updates. This also closes the F-22 re-proof need (new image).

## Constraints

- No hashing/claim work in the guest; no host-side input dependency beyond what §3.3.1
  names; determinism law (§4) unchanged; step counters still runtime-internal.
- Single attestation scheme only (no legacy claim-tuple path); strict gates
  (102/102, V-02..V-05) stay green; no A=26/A=28 proofs.
- If measurement contradicts the §3.3.1 expectations (e.g. remaining cycles not
  script-sized), report the breakdown rather than papering over it.

## Acceptance

Hello/outbound execute with script-sized cycles (no SHA in trace); v2 receipts derive
every field natively and verify across all three verifier paths with tamper rejects;
new image/proof evidence recorded; v1 fixtures still verify.
