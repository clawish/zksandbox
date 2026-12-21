# Runtime image `js-v1-libm` — 2.0.0 Annex D.3 `libm` released subset

`images/js-v1-libm/` is the F-17c 2.0.0 runtime image recipe for
`language.spec_version = "2.0.0"` with `language.extensions = ["libm"]` and
the top-level `libm` pin (`spec/language/js.md` §11.3; `spec/zksandbox.md`
§9.2.1). It is a new image; other image recipes are untouched.

- Manifest: [`manifest.json`](manifest.json)
- `image_id = SHA-384("zksandbox/image/v1\0" || manifest_bytes)`:
  `32e7254929ef5e8e53029049c79fdbddeb651fabfc38552137df7535716b2e74cf1c48289442f2d4d8f83fa0d93f1505`
- `language`: `id=js`, `spec_version=2.0.0`, `ecma_edition=ECMA-262-2024`,
  `unicode_version=15.0.0`, `floats=true`, `extensions=["libm"]`.
- `libm`: `id = "zkvm-libm-exact-algebraic-v1"`, `hash =
  "02d81d02e813cee3f9773481122900e716ff527a49f4543b804ad543ee259be524c7a871ebb9552c0529689418f0ac90"`
  (`sha384(compiler/crates/zkvm-libm/src/lib.rs)`).
- `backend`: `rv64im` v0.2.0, `ligerito` / `provable-120` / `sha384`, A=24.
- `compiler_image`:
  `f74ccfa6eedc2a19e1e7b720c2697d3a24c4ee5557cca0f81378e4f39369ea500549f971186c61e6f9b686a730e4d933`.
- `artifact_hash`:
  `fcb7e7bcf993d82c23a5b394e48bd4eabd6cea04b4920f8ec07bdf9842351fd92b34e55c7c674b67b6b02624e2960408`.
- `payload_len = 107192`; `payload_sha384` (`sha384(runtime.elf)`) =
  `06ac7fafc5be2b5d9640d8cea91a2c5abcd81cef1c94857ecc671f65122efd78b1acda1ae2188a52a14480b872dbe6d8`;
  `vk.bin` sha384 =
  `8ad4b11622f5f1236865fadf2802caf00499e1695fce41fd6ca92b645294b3e4b9b130c1503b8aa4891fc4de731dedd7`.

The recipe uses its own `runtime-abi/` crate linking `zkvm-libm` and the real
`zkvm-runtime` (leaving `../js-v1/runtime-abi` and the v1 image untouched);
lowering runs with `ZKVM_RUNTIME_ABI=1 ZKVM_LANGUAGE_EXTENSIONS=libm`. Released
by this image: `Math.cbrt` and `Math.hypot`. All other Annex D.3 functions and
`**`/`**=` remain JS-B17 rejects (see `spec/notes/f17-libm.md`). Default
[`script.js`](script.js) checks exact `cbrt`/`hypot` results through the real
runtime and writes `true`.

```bash
bash images/js-v1-libm/build.sh --write-manifest
bash images/js-v1-libm/build.sh /tmp/js-v1-libm  # default: verify manifest
```

Evidence/commands: [`spec/notes/f17-libm.md`](../../spec/notes/f17-libm.md).
