# Runtime image `js-v1-number-formats` — 2.0.0 Annex D.4 `number-formats` profile

`images/js-v1-number-formats/` is the F-18c 2.0.0 runtime image recipe for
`language.spec_version = "2.0.0"` with `language.extensions = ["number-formats"]`
(`spec/language/js.md` §11 annex D.4; `spec/zksandbox.md` §9.2.1). It is a new
image; `images/js-v1/` and `images/js-v1-map-set/` are untouched.

- Manifest: [`manifest.json`](manifest.json)
- `image_id = SHA-384("zksandbox/image/v1\0" || manifest_bytes)`:
  `127ca6a151536d89ba0c932af200c71e7c2542917e67606a135c9b40147ff84d8785518970a455aa30efdfad41f0d2cb`
- `language`: `id=js`, `spec_version=2.0.0`, `ecma_edition=ECMA-262-2024`,
  `unicode_version=15.0.0`, `floats=true`, `extensions=["number-formats"]`.
- `backend`: `rv64im` v0.2.0, `ligerito` / `provable-120` / `sha384`, A=24.
- `compiler_image`:
  `f74ccfa6eedc2a19e1e7b720c2697d3a24c4ee5557cca0f81378e4f39369ea500549f971186c61e6f9b686a730e4d933`.
- `artifact_hash`:
  `256251204620f3e57c8cd02410d51efb24aaf4bc4c34763965d5c82cde2c760dbc97ce5ddac72c4d87cdb7f98cfd4f2a`.
- `payload_len = 180776`; `payload_sha384` (`sha384(runtime.elf)`) =
  `eec10f0bd01d478eec6f2e504c3bb78c3f37cb8792ac5c1f1beba5a29bbf5f6f509d388ff6befb7679dfcf3d44792f74`;
  `vk.bin` sha384 =
  `1a25ea5fef4daf17f2019a6af933f27af773dc1bfc4bdf82362b152bddc8a25877b721d2fa996319e391515f6f90073a`.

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
