# Runtime image `js-v1-bigint` — 2.0.0 Annex D.2 `bigint` profile

`images/js-v1-bigint/` is the F-15c 2.0.0 runtime image recipe for
`language.spec_version = "2.0.0"` with `language.extensions = ["bigint"]`
(`spec/language/js.md` §11.2; `spec/zksandbox.md` §9.2.1). It is a new image;
all other image recipes are untouched.

- Manifest: [`manifest.json`](manifest.json)
- `image_id = SHA-384("zksandbox/image/v1\0" || manifest_bytes)`:
  `d35b89afe31048567e48cae5bdae90e38e2de663876796735a953f801a4f6a2cea26e16068914a2261114bee6820a75b`
- `language`: `id=js`, `spec_version=2.0.0`, `ecma_edition=ECMA-262-2024`,
  `unicode_version=15.0.0`, `floats=true`, `extensions=["bigint"]`.
- `backend`: `rv64i` v0.1.0, `ligerito` / `provable-120` / `sha384`, A=24.
- `compiler_image`:
  `dbc2266d0cbde4b84d88c38d05c4243fc3076cda3ca0713d201362fde11799db9067970aa11099dcdf7907958a4e1edb`.
- `artifact_hash`:
  `62e40bf74ba19b706a07225493269146555326ff772b4f6dd384fe6bc3dfc03e6c6b4f5c0038569d9d84178fbd0a37cb`.
- `payload_len = 144656`; `payload_sha384` (`sha384(runtime.elf)`) =
  `a41562e58b93c833ba77f05b22239bd92aaeb301e2d3f11a180478f01cfd0df2c3f995bed0d9d806dc6a44ab8e169b70`;
  `vk.bin` sha384 =
  `0610c2cb435d963d3d442a74c5326411a27ee103985e6687b50f2eeeac06fca8b8f2154acbf8478374885fa33b73edf5`.

The recipe uses its own `runtime-abi/` crate linking the new `no_std`
`zkvm-bigint` crate and the real `zkvm-runtime` (leaving
`../js-v1/runtime-abi` and the v1 image untouched); lowering runs with
`ZKVM_RUNTIME_ABI=1 ZKVM_LANGUAGE_EXTENSIONS=bigint`. Default
[`script.js`](script.js) exercises literals, arithmetic, comparison, radix
`toString`, `typeof`, `BigInt()` conversion and string concatenation and writes
`true`. Values are runtime-allocated canonical sign+limb blobs; limb-cost
metering is charged by the ABI. `ZKVM_SCRIPT=<path>` builds an alternate script
through the same recipe.

```bash
bash images/js-v1-bigint/build.sh --write-manifest
bash images/js-v1-bigint/build.sh /tmp/js-v1-bigint  # verify manifest
```

On the 12 GiB WSL host `zks run` for this image was run under a 7 GB virtual
memory cap (peak RSS ≈ 6.49 GiB, ~16.6 s) to avoid host OOM. Evidence/commands:
[`spec/notes/f15-bigint.md`](../../spec/notes/f15-bigint.md).
