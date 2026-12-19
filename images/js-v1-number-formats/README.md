# Runtime image `js-v1-number-formats` — 2.0.0 Annex D.4 `number-formats` profile

`images/js-v1-number-formats/` is the F-18c 2.0.0 runtime image recipe for
`language.spec_version = "2.0.0"` with `language.extensions = ["number-formats"]`
(`spec/language/js.md` §11 annex D.4; `spec/zksandbox.md` §9.2.1). It is a new
image; `images/js-v1/` and `images/js-v1-map-set/` are untouched.

- Manifest: [`manifest.json`](manifest.json)
- `image_id = SHA-384("zksandbox/image/v1\0" || manifest_bytes)`:
  `991f931dec9df6e89774e36d2b831540562dbf7a347d44704081184a1df612606936cd13176695324a43a05a79e1624c`
- `language`: `id=js`, `spec_version=2.0.0`, `ecma_edition=ECMA-262-2024`,
  `unicode_version=15.0.0`, `floats=true`, `extensions=["number-formats"]`.
- `backend`: `rv64i` v0.1.0, `ligerito` / `provable-120` / `sha384`, A=24.
- `compiler_image`:
  `338fe3582568549b643ff3681b673c38fb978bffa312915af5b85619145492edea94d8af328152f8097d9a3cc8ec8c77`.
- `artifact_hash`:
  `bd561b3cb4a773316c4bc690d0f671155039645994d3b846c978fd2e7f9cdaf6fc0df6f5c53bb3f346b33dc0ea4dd9fb`.
- `payload_len = 258592`; `payload_sha384` (`sha384(runtime.elf)`) =
  `062928e55a737f44d4e8e04f5fb1c28461ef512076b18c475b4e7a833e2d22e8a966622fb80a9d61b5cb28409448fc18`;
  `vk.bin` sha384 =
  `cf4a298adc04bee099191f6d56cc875ca79b52cada2353bbbeb1f7b98928d610adb4544853c401cae727b68d894706e3`.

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
