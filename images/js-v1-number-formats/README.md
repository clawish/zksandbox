# Runtime image `js-v1-number-formats` — 2.0.0 Annex D.4 `number-formats` profile

`images/js-v1-number-formats/` is the F-18c 2.0.0 runtime image recipe for
`language.spec_version = "2.0.0"` with `language.extensions = ["number-formats"]`
(`spec/language/js.md` §11 annex D.4; `spec/zksandbox.md` §9.2.1). It is a new
image; `images/js-v1/` and `images/js-v1-map-set/` are untouched.

- Manifest: [`manifest.json`](manifest.json)
- `image_id = SHA-384("zksandbox/image/v1\0" || manifest_bytes)`:
  `ce1dbbfc534d88a4801053d40250be221521525b1914474d120b46e53ca55db75b06b412b72a890208b439627d6e768d`
- `language`: `id=js`, `spec_version=2.0.0`, `ecma_edition=ECMA-262-2024`,
  `unicode_version=15.0.0`, `floats=true`, `extensions=["number-formats"]`.
- `backend`: `rv64im` v0.2.0, `ligerito` / `provable-120` / `sha384`, A=24.
- `compiler_image`:
  `f74ccfa6eedc2a19e1e7b720c2697d3a24c4ee5557cca0f81378e4f39369ea500549f971186c61e6f9b686a730e4d933`.
- `artifact_hash`:
  `dc7151ca3591b5de609dd65192ad2ba0713945de37944317a0260d436004a690cc4f8d6c7dc08083e25761a686d45dda`.
- `payload_len = 180776`; `payload_sha384` (`sha384(runtime.elf)`) =
  `eec10f0bd01d478eec6f2e504c3bb78c3f37cb8792ac5c1f1beba5a29bbf5f6f509d388ff6befb7679dfcf3d44792f74`;
  `vk.bin` sha384 =
  `9dced7516cc371ac607c03e05d755c249a244164a76b331a49b053ca73a618eacd39b91bdf4308b37c32656c7230fd7f`.

The recipe reuses the production runtime assets in `../js-v1/`
(`runtime_shim.c`, `link-a24.ld`, `package.py`) plus its own `runtime-abi/`
crate, which links `zkvm-number-formats` and the real `zkvm-runtime` (leaving
`../js-v1/runtime-abi` and the v1 image untouched); lowering runs with
`ZKVM_RUNTIME_ABI=1 ZKVM_LANGUAGE_EXTENSIONS=number-formats`. It adds a 2.0.0
manifest writer plus `softfloat_symbols.S` trampolines using `tail` (needed by
the larger ELF). Default script: [`script.js`](script.js), exercising
`toFixed`/`toPrecision`/`toExponential`/radix `toString` plus a caught R-19
range fault through the real runtime. `ZKVM_SCRIPT=<path>` builds an alternate
script through the same recipe.

```bash
bash images/js-v1-number-formats/build.sh --write-manifest
bash images/js-v1-number-formats/build.sh /tmp/js-v1-number-formats  # verify manifest
```

Evidence/commands: [`spec/notes/f18-number-formats.md`](../../spec/notes/f18-number-formats.md).
