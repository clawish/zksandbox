# F-23 evidence — minimal attested output: commitments leave the guest

Non-normative acceptance evidence for `tasks/feature/F-23-tasks.md`,
`spec/zksandbox.md` §3.3.1/§3.3/§3.4/§3.5/§7 V-01. Slices: F-23a `eb35536`
(guest minimal attested output), F-23b `4dcf19e` (native derivation,
verifier/VR-B9 and fixtures), F-23c commit adding this note/evidence. The
single attestation scheme is §3.3.1; no legacy claim-tuple path is kept.
Receipt `v` stays `1`. No wire layout fields beyond the §3.3.1 attested output
and `outbound_requests` digest derivation changed; no A=26/A=28 proofs.

## F-23a — guest emits only the minimal binary attested output

- `compiler/crates/zkvm-runtime/src/lib.rs`: `Step0::parse` validates the
  artifact field length but **ignores its bytes** (no copy/read); added
  `Runtime::outbound_json()` (`[]` when none, canonical array in call order)
  and `Runtime::attested_output()`:
  `u64be(steps_used) || u64be(outbound_len) || outbound_bytes || result_bytes`
  (`result_bytes` = `output.write` bytes on OK, canonical outcome document
  otherwise).
- `images/js-v1/runtime_shim.c`: removed SHA-384, artifact/meta reading,
  hex/claim formatting and all commitment/claim work. It calls `zkrt_init`,
  runs the AOT-lowered script, queries runtime `steps_used`/outbound/output and
  writes the binary attested envelope; returns the status exit code unchanged.
  Runtime counters/limits, slot semantics (canonical outbound JSON), output
  capture and outcome documents stay in the guest. The F-21 assembly SHA file
  is removed from the image build/delete; F-21 LTO/`-Oz`/ICF size flags remain.
- `images/js-v1-a20/runtime_shim.c`: same minimal attestation conversion for
  the low-A V-01 image (`outbound_bytes="[]"`, minimal entry-only step count
  caveat retained; no hashing/claim code).
- `images/js-v1/` production image refreshed to:
  - `image_id = e0d715b56304ad0d24648d9c026d6dc4a824570141a8280cefe4e70f156aa1a058b0342599d7476f987cc47b8bc4f0c4`
  - `artifact_hash = e67e30093f22594a298328b3f40699f1fac5e560269516977261783cd593c3980b5a59045dc131eab74ba89bc011b735`
  - `payload_len = 15800`; `payload_sha384 =
    865293b147a800c9003339ba487d5f5eca3b24ea6befce44acb3cfbcca8e154fa148b26967b6133c804a50f871cbfd9a`;
    `vk.bin` sha384 =
    15cb08865e44a7e01e1847549018cd66cead9774a1c5a5048a497722d32b5803827691a21c93d9204911f9a98c1f4a0e.
- `images/js-v1-a20/` low-A image refreshed to `image_id =
  ab8c093f2dde0735e9c749d623143dde5a78dc3d99ff95d6597e9da8f3c5f87d9a005aba335e30237e6d355f8e6ad8b8`,
  `artifact_hash = 1e7066a5f6b7c546c7cc87529ac9d0cd8cb4183416cd88f1427449da8e08ef00e6240a8f5fbc2e1d9ba9f58c2d516af5`,
  `payload_len = 9336` (ELF 9,336 B), `vk.bin` sha384 =
  e8545f9fb84bf38d7456275bb41ced1c768978912a9571813784d1204d13f65f9990abfa1785eaedc53e4fbef86a1cd6.
- Runtime tests `images/js-v1/test_runtime_integration.py` (F-12b suite) and
  `images/js-v1-a20/test_claim_runtime.py` updated to parse the binary
  envelope and derive hashes natively; both pass. A20 `test_claim_runtime.py`
  verifies exact envelope, deterministic repeat, alternate-script result and
  absence of guest claims/hashes.

## F-23b — native derivation, verifier v2 rules and VR-B9

- `compiler/crates/zkvm-receipt/src/lib.rs`:
  - `parse_attested_output`/`encode_attested_output`/`AttestedOutput` parse the
    §3.3.1 envelope (truncated header / outbound-length overrun -> **VR-B9**);
  - `validate_outbound_bytes` checks canonical JSON array of objects
    (**VR-B5**); `validate_outbound` array path removed;
  - `check_attested_fields` derives `steps_used`, outbound digest
    `SHA-384(outbound_bytes)` (lowercase hex, no domain label), `output_hash`
    over `result_bytes` (**VR-B6** on supplied result mismatch), and compares
    receipt `steps_used`/`outbound_requests` (**VR-B2**);
  - `Receipt.outbound_requests` is now the 96-hex digest string per §3.3.1
    (receipt `v=1` unchanged); `Receipt::from_runtime` takes supplied artifact
    bytes and derives natively; `Receipt::from_attested` added;
  - `ClaimTuple`/`claim_tuple` removed (no legacy path); `verify_receipt`
    verifies the supplied attested envelope against receipt/region/manifest/
    `exit_code`; `VerifyError::MalformedAttested` -> **VR-B9**.
- `verifier/src/lib.rs`: `VerifyingCode`/wasm ABI adds `VR-B9`; `verify_seal`
  checks receipt/region/artifact/input natively, calls
  `check_attested_fields`, checks non-OK outcome-document status (**VR-B7**),
  feeds the attested envelope as the public instance output to
  `om_verifier::verify_bytes_strict`, and re-runs `verify_receipt`. The wasm
  `output` buffer is now the supplied minimal attested envelope. Rebuilt
  deterministic `verifier/verifier.wasm`: 724,199 B, sha256
  `33766819d4a7c626a03cf52e22731d489c93d8071844f89c2869ed73e9387599`,
  sha384
  `aa99fc7cc885ddf8b20867fff5a641068a35f0b73613b96cbb3f603da1f4a3d8bff7c1aab703dfbdcb44b612527566bf`.
- `compiler/crates/zkvm-backend` adapter/example and `f19` tests updated to
  verify the attested envelope as public output; registry validation IDs
  updated to the F-23 manifests.
- F-08 fixtures regenerated with a minimal-envelope guest (no SHA/claim in
  fixture guest): `ok` T=256 / 95,734 B proof; `internal_fault` T=1024 /
  146,838 B proof; receipts use outbound digest string and `output.bin` is the
  attested envelope. Shared Node/browser matrix now **20/20** covering
  `VR-B1…VR-B9` (new VR-B9 truncated-header and length-overrun cases, VR-B5
  malformed outbound bytes case, etc.).
- V-05a matrix live line:
  `V05A PASS seed=0x5630354100000001 total=121 matrix=41 malformed=20 fuzz=60 ok=5 reject=116 cross_verifier=wasm+host+backend fixtures=ok,internal_fault,v01`
  (fixture V-01 receipt sha384
  `31111faa003b1df2e2a69e00cff2034b9edc67dbf3797884ee7a1e23b2f7dc81637fb8cf4fa796a1dbbf666f94c51186`).
- V-04a boundary fuzz count is 2,528 after the A20 manifest shrink (same seed,
  categories; V-04b 14,981 checks unchanged); V-04 gate/evidence refreshed.

## F-23c — measurements, new production image and real A=24 seal

### Startup/script cycles and RSS (production `images/js-v1/`)

`om run` with the final production image/region (stdout output is the binary
attested envelope):

| workload | artifact bytes | steps_used | max_cycles threshold | peak RSS (`time -v`) | wall | padded T |
|---|---:|---:|---:|---:|---:|---:|
| hello | 16,209 | 40 | fails 39,170 / passes **39,171** | 80,720 KiB (~78.8 MiB) at 131,072 | 0.41 s | **65,536** (2^16) |
| two-call outbound (`outbound.request([{"b":2,"a":1}]); output.write("ok")`) | 43,569 | 104 | fails 78,245 / passes **78,246** | 107,652 KiB (~105.1 MiB) at 131,072 | 0.27 s | **131,072** (2^17) |

- Guest SHA-384 is gone from the proof trace: hello dropped from
  **1,279,220 cycles** (F-21 image) / **1,835,420** (F-20 image) to **39,171
  cycles** (32.7× vs F-21; 46.9× vs F-20); `steps_used=40` is the runtime §4.3
  wasm-boundary count, not backend T. Outbound dropped from 4,000,340 cycles
  (F-20 target) to 78,246.
- Peak execution RSS dropped from ~1.59 GiB (F-20 outbound/hello) to ~79 MiB
  hello / ~105 MiB outbound.
- `images/js-v1/package.py` default `max_cycles` is now **131,072** so both
  hello and the two-call outbound script fit; a hello proof itself pads to
  **T=65,536** (2^16), and the outbound script pads to T=131,072.

### Fresh real A=24 proof (final production image)

Command (shipping path, real `ligerito`/`provable-120`/`sha384`):

```bash
V01_IMAGE_DIR=images/js-v1 V01_A=24 V01_CAPTURE_DEFAULT_LOWER=1 \
  V01_SAVE_DIR=/tmp/f23-a24-fixture node verifier/v01-e2e.mjs
```

Captured result (local 12 GiB WSL host, 2026-12-20; `ulimit -v 9000000`):

```json
{
  "image_id": "e0d715b56304ad0d24648d9c026d6dc4a824570141a8280cefe4e70f156aa1a058b0342599d7476f987cc47b8bc4f0c4",
  "compiler_image": "34a6fcbe4d787814623ff0f515dbe60838e0f3ee1713adfea7df38ae62363ac5e4861b161f842dc3ebcb19de0f693826",
  "artifact_hash": "e67e30093f22594a298328b3f40699f1fac5e560269516977261783cd593c3980b5a59045dc131eab74ba89bc011b735",
  "input_hash": "eee2d140adcda91f5e31ca9615398bbb88d77b04f846efb703f91caeb2799a46e4450c868f14dc8a697f558d9d1d7b5c",
  "output_hash": "f7b380da03a6bcf88bdd66d442589bc535224dd61004f8c598e48ab3722beb9d065063a533301ad8b46345c28970282b",
  "program_output_hex": "68656c6c6f",
  "attested_output_sha384": "d376eafb454f9402168a063d561796f71ef6910ba735df6e7190e349dbf571828d8d77d47eb4228b6200931d6822a4d3",
  "status": "OK",
  "steps_used": 40,
  "step_limit": 10000000,
  "run_memory_limit": 67108864,
  "max_cycles": 131072,
  "backend_T": 65536,
  "exit_code": 0,
  "proof_bytes": 385774,
  "prove_peak_rss_kib": 2209540,
  "prove_peak_rss_mib": 2157.8,
  "prove_wall_seconds": 12.714,
  "proof_sha384": "746559e35761107b896ea60b4a3eb16eb1a94f75e0236641ee95c18527f58c6298e8a7f24876dabe37b470b96e2b867b",
  "instance_sha384": "7958862422617ec0694d993c7a565cf90bb04168d5bb9df33721045196482bd18e7d078cdb158cd29d81b31e3fa3a74f",
  "receipt_bytes": 772234,
  "receipt_sha384": "9ed1c60975ba33026f4fe84444f7cab384df702072fcc15ca0cb9f0df2c2a678a8b0902518d92f274f6e0722654fd8b5",
  "om_verify": "OK",
  "zkvm_backend_verify": "OK input_len=16291 output_len=23 exit_code=0",
  "f08_verifier": "OK seal verified",
  "tamper_output_reject": "VR-B6 VR-B6: supplied output bytes do not hash to output_hash",
  "pack_output": [
    "image_id: e0d715b56304ad0d24648d9c026d6dc4a824570141a8280cefe4e70f156aa1a058b0342599d7476f987cc47b8bc4f0c4",
    "artifact_hash: e67e30093f22594a298328b3f40699f1fac5e560269516977261783cd593c3980b5a59045dc131eab74ba89bc011b735",
    "artifact_bytes: 16209",
    "region_bytes: 16291"
  ],
  "prove_summary": [
    "T: 65536",
    "exit_code: 0",
    "input_len: 16291",
    "output_len: 23",
    "proof_bytes: 385774"
  ]
}
```

- Real `om prove` T=65,536, proof 385,774 B, peak RSS 2,157.8 MiB (~2.11 GiB),
  wall 12.7 s (down from F-21 T=2^21, 3,599.3 MiB, 95.3 s; F-12c T=2^22,
  6,954.1 MiB, 294.1 s).
- Verified by `om verify` OK, `zkvm-backend::verify` OK
  (`input_len=16291 output_len=23 exit_code=0`), and F-08 `verifier.wasm`
  `OK seal verified`; tampered result bytes in the attested envelope reject
  `VR-B6`. `steps_used=40` != backend `T=65,536`.
- `bash images/js-v1/build.sh /tmp/...` verifies the tracked manifest and
  packages `max_cycles=131,072`.

### V-01 A=20 refresh

`node verifier/v01-e2e.mjs` on the refreshed A20 image (`ab8c093f…`) now packs
`max_cycles=1,048,576` and proves with padded **T=2,048**, proof 192,886 B,
peak RSS 261.5 MiB, wall 2.2 s, `steps_used=1` (minimal shim entry-only caveat
retained), attested envelope 23 bytes (`steps=1`, outbound `[]`, result
`hello`), verified by all three verifier paths, tamper `VR-B6`.
`verifier/fixtures/v01/` refreshed; `spec/notes/v01-evidence.md` and
`spec/notes/v05-evidence.md` updated; V-05b clean rebuild line matches the
refreshed A20 manifest/artifact/ELF/vk.

### Gates / preserved evidence

- F-12b `test_runtime_integration.py` PASS; A20 `test_claim_runtime.py` PASS;
  `cargo test -p zkvm-receipt -p zkvm-backend -p zkvm-registry` green; strict
  v1 vector runner **102/102** gap-free; F-20 gate `F20 JSON-NUMBER PASS`.
- V-05 release gate **mandatory 10/10**: V-01 live A=20 evidence matches stored
  JSON, V-02 loader/runner, V-03 oracle/differential, V-04a 2,528 cases +
  V-04b 14,981 checks, V-05a total=121 matrix=41, V-05b clean rebuild matches,
  F-08 dep-check/bundle-scan/Node 20/20/browser 20/20/deterministic verifier
  build all green; F-05b/P-02 remain explicitly gated/pending and uncounted.
- No legacy claim-tuple path remains; v1 vectors/corpus unchanged (102/102);
  no A=26/A=28 proofs.

## Historical note

F-12c/F-21/F-22 seals (`9521af61…`, `7d551e91…`, `38b817de…`) are historical
for earlier images/claim-tuple scheme; this note's image `e0d715b5…` is the
current minimal-attested-output production image.
