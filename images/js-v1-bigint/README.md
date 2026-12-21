# Runtime image `js-v1-bigint` — 2.0.0 Annex D.2 `bigint` profile

`images/js-v1-bigint/` is the F-15c 2.0.0 runtime image recipe for
`language.spec_version = "2.0.0"` with `language.extensions = ["bigint"]`
(`spec/language/js.md` §11.2; `spec/zksandbox.md` §9.2.1). It is a new image;
all other image recipes are untouched.

- Manifest: [`manifest.json`](manifest.json)
- `image_id = SHA-384("zksandbox/image/v1\0" || manifest_bytes)`:
  `4734eea9f314ef1870902de214e4e9daedef0ccba06197f2107d40b1b140cc3b187f3e41d688ec2282d968b449685d2c`
- `language`: `id=js`, `spec_version=2.0.0`, `ecma_edition=ECMA-262-2024`,
  `unicode_version=15.0.0`, `floats=true`, `extensions=["bigint"]`.
- `backend`: `rv64im` v0.2.0, `ligerito` / `provable-120` / `sha384`, A=24.
- `compiler_image`:
  `f74ccfa6eedc2a19e1e7b720c2697d3a24c4ee5557cca0f81378e4f39369ea500549f971186c61e6f9b686a730e4d933`.
- `artifact_hash`:
  `5993474da0b823aeec90312596fa30e0bd89a8a3244c153c2ad164844c6f86bb7709903009b286c3c29fdfa4a7bb81c4`.
- `payload_len = 124584`; `payload_sha384` (`sha384(runtime.elf)`) =
  `5ae3017d5c3b6fd7fc8bb32c9bd3746f38ffc14b2f3b70882381405a0568af26923aaed0a1f178f78156079c3acc914d`;
  `vk.bin` sha384 =
  `59f986b53196be163320cecc18a7936446e869440d52d6ec85be456fcf50b9754a5ee0a3ad5b4a370db818f0717774ac`.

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
