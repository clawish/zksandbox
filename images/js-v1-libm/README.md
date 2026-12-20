# Runtime image `js-v1-libm` — 2.0.0 Annex D.3 `libm` released subset

`images/js-v1-libm/` is the F-17c 2.0.0 runtime image recipe for
`language.spec_version = "2.0.0"` with `language.extensions = ["libm"]` and
the top-level `libm` pin (`spec/language/js.md` §11.3; `spec/zksandbox.md`
§9.2.1). It is a new image; other image recipes are untouched.

- Manifest: [`manifest.json`](manifest.json)
- `image_id = SHA-384("zksandbox/image/v1\0" || manifest_bytes)`:
  `d99e6b5ddb5bdab2a4e5af376abfa0082798d5767e6a697a151f59992ebd76e6e213c49ebcf47d4b81b1a1e490c2d18b`
- `language`: `id=js`, `spec_version=2.0.0`, `ecma_edition=ECMA-262-2024`,
  `unicode_version=15.0.0`, `floats=true`, `extensions=["libm"]`.
- `libm`: `id = "zkvm-libm-exact-algebraic-v1"`, `hash =
  "02d81d02e813cee3f9773481122900e716ff527a49f4543b804ad543ee259be524c7a871ebb9552c0529689418f0ac90"`
  (`sha384(compiler/crates/zkvm-libm/src/lib.rs)`).
- `backend`: `rv64im` v0.2.0, `ligerito` / `provable-120` / `sha384`, A=24.
- `compiler_image`:
  `f74ccfa6eedc2a19e1e7b720c2697d3a24c4ee5557cca0f81378e4f39369ea500549f971186c61e6f9b686a730e4d933`.
- `artifact_hash`:
  `ce11bb782023afe1aa162392f993fdc85d36cdd0ff069f54094f79df40275abbd9f1eb20a9afcbf30eb38035cf4f050a`.
- `payload_len = 107192`; `payload_sha384` (`sha384(runtime.elf)`) =
  `06ac7fafc5be2b5d9640d8cea91a2c5abcd81cef1c94857ecc671f65122efd78b1acda1ae2188a52a14480b872dbe6d8`;
  `vk.bin` sha384 =
  `aad940c036f9bd184133f885d5ccc700f0241e7677d4c02f22ea96f3e42e56d9439d348068e7f5f839b4f4b04d81fc83`.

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
