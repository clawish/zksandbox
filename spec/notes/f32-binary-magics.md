# F-32 — binary magic tags renamed out of `om` + residual prefix sweep

**Status:** DONE 2026-12-21 (owner ruling 2026-12-21(k)). Completes the fork
rename after F-28/F-30.

## Magic map

| blob | before | after |
|---|---|---|
| verifying key | `OMVK` | `ZKSV` |
| public instance | `OMIN` | `ZKSI` |
| proof / seal | `OMPF` | `ZKSP` |

`ZKSBART` (packaged artifact) was already fork-named and is unchanged. Header
bytes only — field layout and semantics are unchanged. Because the magic is
inside `encode_vk` / instance / proof bytes, every verifying key, proof,
instance, image ID, fixture, vector and evidence hash is regenerated (pre-release
wire change; no compatibility alias).

## Code + docs updated

- `zks-format` constants/comments, `zks-sdk`, `zks-verifier`,
  `backend/reference/zksref/proof_format.py`, `compiler/crates/zkvm-backend`
  registry/examples/README, `zkvm-registry` vk-profile validation, verifier
  crate/README/harness, `backend/docs/spec/12-proof-format.md`, spec changelog
  and §3.4.
- Legacy `rv64i` manifests (`images/js-v1-a28`, historical) remain parse-only
  in the registry: full vk-profile/magic validation applies only to runnable
  (`rv64im`) manifests, so the historical pinned bytes stay inspectable.
- Residual active `om` prefixes swept: no `OMVK`/`OMIN`/`OMPF` remain in active
  code; active spec prose and the protocol-spec mirror annotation
  `[OM-choice]`→`[ZKS-choice]` were renamed; only intentional retirement notes
  and historical notes/provenance/probe archives keep `om` lineage.

## Rebuilt identities (deterministic)

- `verifier/verifier.wasm`: **756,036 B**, sha256
  `e25b77445fe0da1fe862d8a702c6d4943cf89c12c3d0d713f24d77d074da4fc0`.
- `images/js-v1` (A=24): `image_id=ca197a2602d4bb92c07c92b638ae3d7fcc27cc92463e6602a2c16ee12b36d7cbe88a07a3ea8d7359a02d282e9b220001`,
  `artifact_hash=f9e10d40da83472bac9ed4e31861976097e3090609fd8eb03a717369da8b8abdb1e9afe8b305643d9268c1c2d6e9801b`,
  ELF `396831c8…` (unchanged), `vk` sha384 `491f8244…`.
- `images/js-v1-a20` (A=20): `image_id=54594194588dbd46f9c66cb831a8bc1d5cbf693efa09a0bb8d46450a91d39671d39f1e9dca94dc008d1beb125f7d36a4`,
  `artifact_hash=6ce24fcc23e5a56b729c24b7359972da52b9425c1c971704a8d958a76aa03cc25af9adb3508d431cc3b6872b0971cce1`,
  ELF `c3056028…` (unchanged).
- Active extension images rebuilt: `js-v1-bigint` `4734eea9…`, `js-v1-libm`
  `32e72549…`, `js-v1-map-set` `7dcb8688…`, `js-v1-number-formats`
  `127ca6a1…`. `js-v1-a28` stays the historical RV64I pin.
- Verifier fixtures: `ok` T=64 / 54,910 B proof; `internal_fault` T=1024 /
  145,942 B proof. `verifier/fixtures/v01` + `spec/notes/v01-evidence.md`
  refreshed (`proof_bytes=195,830`, `receipt_bytes=392,287`, `proof_sha384=
  daf6cfdd…`, receipt sha384 `d706a7a9…`).
- `backend/reference/vectors/11-12/fib_ligerito_test.json` regenerated via the
  Rust c6 generator (proof 18,606 B); `10-cpu/cpu.json` unchanged.
- V-05a/V-05b lines and release gate refreshed; pinned image IDs in tests/docs
  updated.

## Verification

- Backend workspace `cargo test --workspace --release` (68 groups, 376 tests).
- Compiler workspace `cargo test --workspace` (62 groups, 187 tests).
- Image integration tests; V-01 live; V-02/V-03/V-04; V-05a; V-05b clean
  rebuild; V-05c release gate; F-08 dep/bundle/Node/browser/deterministic.

V-05b clean-rebuild line:

```
V05B PASS builds=2 clean_checkout=true image_id=54594194588dbd46f9c66cb831a8bc1d5cbf693efa09a0bb8d46450a91d39671d39f1e9dca94dc008d1beb125f7d36a4 artifact_hash=6ce24fcc23e5a56b729c24b7359972da52b9425c1c971704a8d958a76aa03cc25af9adb3508d431cc3b6872b0971cce1 compiler_image=f74ccfa6eedc2a19e1e7b720c2697d3a24c4ee5557cca0f81378e4f39369ea500549f971186c61e6f9b686a730e4d933 payload_len=8176 payload_sha384=c3056028d85e6405183ed9e4faf27eb71f2ad4b40dce0943be8eab720da84c36008a32e74a185a76bdd0035cd00dbf38 elf_sha384=c3056028d85e6405183ed9e4faf27eb71f2ad4b40dce0943be8eab720da84c36008a32e74a185a76bdd0035cd00dbf38 vk_sha384=d25722a60b5d2ca945921f7a8b6dfb041cae3090bdb568b701c213263a770613459a512d53dab0597d8869f1c1877a79
```
