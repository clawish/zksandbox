# F-30 — protocol domain labels and test labels renamed for the fork

**Status:** DONE 2026-12-21 (owner ruling 2026-12-21(i)). Fork cleanup after F-28:
all active `openmagnetar` / `open-magnetar` protocol hash domains and opaque
transcript test labels are now `zksandbox` / `zks`. No layout, circuit, witness,
receipt-format, `backend.id`, or wire-structure change. Historical notes,
changelog rows, `LICENSE*`, `PROVENANCE.md` and the upstream protocol-spec
mirror keep the old lineage labels.

## Rename map

| before | after | where |
|---|---|---|
| `openmagnetar/transcript/v1` | `zksandbox/transcript/v1` | host transcript `VERSION_LABEL`, Python `zksref.transcript` |
| `openmagnetar/zkvm/v1` | `zksandbox/zkvm/v1` | protocol `LABEL`, Python `zksref.protocol` |
| `openmagnetar/transparent-G/v1` | `zksandbox/transparent-G/v1` | transparent mock G root, host + reference |
| `openmagnetar/vk/v1` | `zksandbox/vk/v1` | `vk_digest`, host + reference |
| `open-magnetar/program/v1` | `zksandbox/program/v1` | ELF `DIGEST_DOMAIN`, host + reference |
| `om/test`, `om/sc`, `om/x`, `om/t`, `om/sc/skip` | `zks/test`, `zks/sc`, `zks/x`, `zks/t`, `zks/sc/skip` | transcript/sumcheck tests, vector generators, pinned vectors |

Active code + tests + reference vectors + fixtures + evidence were updated; the
old labels remain only in historical records.

## Rebuilt identities (all deterministic)

- All reference vectors `02-transcript` … `11-12` regenerated from the Python
  reference (the transcript init label, `vk_digest`, `program_digest` and
  transparent-G root all move).
- `verifier/verifier.wasm`: rebuilt (label strings inside the shared closure),
  **756,036 B**, sha256
  `81cb389202bf82c94c9103a945fad357e9b7f52f41ce09f1f7e208dd4dd893b6`.
- `images/js-v1` (A=24): `image_id=aaee24149108892b0008edad8fb08b1f66e3043f567e2f4aa23ba4f0f4d4c391ffba8249f18083bf567c6a0135857230`,
  `artifact_hash=90dcc54ff13efee3bf1ea752489314199b33232e38708a9841e7c84f9d94ada0ab86666cf87892dd2b0e6a6cf6a46550`,
  ELF `396831c8…` (unchanged payload), vk sha384 `ade61346…`.
- `images/js-v1-a20` (A=20): `image_id=03b747124a0fcdc76b0892fdc42a0a040a38781fff0153f0f972948a58ab0f8afaf0479bdb16f64bee955ba4038f2b42`,
  `artifact_hash=ef35a445307ebc38425f83decbc0df1e46cf4772e57688f02a0fd9d6af0b401d7794318b63d75da0838f20fb32df0f7a`,
  ELF `c3056028…` (unchanged payload), vk sha384 `7713a8ef…`.
- Active extension images (`js-v1-bigint`, `js-v1-libm`, `js-v1-map-set`,
  `js-v1-number-formats`) rebuilt on the current RV64IM 0.2.0 backend with new
  `image_id`s; manifests/tests/READMEs updated. `images/js-v1-a28` stays the
  historical pinned RV64I manifest (parse-only legacy example) and is not
  rebuilt.
- Verifier fixtures `ok` / `internal_fault` regenerated (`ok` T=64 / 53,374 B
  proof, `internal_fault` T=1024 / 147,830 B proof). `verifier/fixtures/v01`
  and `spec/notes/v01-evidence.md` refreshed: `proof_bytes=195,782`,
  `receipt_bytes=392,191`, `proof_sha384=6ad17b38…`, receipt sha384
  `690acd3e…`.
- Image-ID assertions in `zkvm-backend`/`zkvm-registry` tests and active pins in
  docs updated. `spec/notes/v05-evidence.md` carries the new V-05a and V-05b
  lines; release gate rerun PASS.

## Verification

- Backend workspace `cargo test --workspace --release`; compiler workspace tests;
  reference conformance; V-01 live; V-02/V-03/V-04; V-05a matrix; V-05b clean
  rebuild; V-05c release gate; F-08 dep/bundle/Node/browser/deterministic.

V-05b clean-rebuild line:

```
V05B PASS builds=2 clean_checkout=true image_id=03b747124a0fcdc76b0892fdc42a0a040a38781fff0153f0f972948a58ab0f8afaf0479bdb16f64bee955ba4038f2b42 artifact_hash=ef35a445307ebc38425f83decbc0df1e46cf4772e57688f02a0fd9d6af0b401d7794318b63d75da0838f20fb32df0f7a compiler_image=f74ccfa6eedc2a19e1e7b720c2697d3a24c4ee5557cca0f81378e4f39369ea500549f971186c61e6f9b686a730e4d933 payload_len=8176 payload_sha384=c3056028d85e6405183ed9e4faf27eb71f2ad4b40dce0943be8eab720da84c36008a32e74a185a76bdd0035cd00dbf38 elf_sha384=c3056028d85e6405183ed9e4faf27eb71f2ad4b40dce0943be8eab720da84c36008a32e74a185a76bdd0035cd00dbf38 vk_sha384=7713a8ef691997e6e118a93dcc82f0e94fc1d31136baedc5c6656158b9b7008ae985e3553197a1f61a99cf123082a72a
```
