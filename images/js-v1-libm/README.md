# Runtime image `js-v1-libm` — 2.0.0 Annex D.3 `libm` released subset

`images/js-v1-libm/` is the F-17c 2.0.0 runtime image recipe for
`language.spec_version = "2.0.0"` with `language.extensions = ["libm"]` and
the top-level `libm` pin (`spec/language/js.md` §11.3; `spec/zksandbox.md`
§9.2.1). It is a new image; other image recipes are untouched.

- Manifest: [`manifest.json`](manifest.json)
- `image_id = SHA-384("zksandbox/image/v1\0" || manifest_bytes)`:
  `4d033f16dc63a97ffed3f815fde915526af276e194d0b651d2954b2c2838e5a07b96ef4a24eca0d6f72d92a7637913b4`
- `language`: `id=js`, `spec_version=2.0.0`, `ecma_edition=ECMA-262-2024`,
  `unicode_version=15.0.0`, `floats=true`, `extensions=["libm"]`.
- `libm`: `id = "zkvm-libm-exact-algebraic-v1"`, `hash =
  "02d81d02e813cee3f9773481122900e716ff527a49f4543b804ad543ee259be524c7a871ebb9552c0529689418f0ac90"`
  (`sha384(compiler/crates/zkvm-libm/src/lib.rs)`).
- `backend`: `rv64i` v0.1.0, `ligerito` / `provable-120` / `sha384`, A=24.
- `compiler_image`:
  `b2ecc7e6bc3de369ae2d3cb51d4463d08aa17b73270fb18e7257af55df53e1b0d437d25851449f04f8283925fa9ddadd`.
- `artifact_hash`:
  `d42adbbbddf768854dd1b741326bee1fb0da5e9cfbc8f13a0e05c24b685d7a35b4208d49c4e2c14ad100273f3b5602ba`.
- `payload_len = 82744`; `payload_sha384` (`sha384(runtime.elf)`) =
  `1000d6167293467c767ca2f534a872c93fbdf0af1286e7ce065320b8cdbc63203889796475191ab68da721c20051e3fb`;
  `vk.bin` sha384 =
  `b9cacc77a8337855cb1190dd1dff8b708ab25328ebff0877b462473da6fb0f28f990b683e475e4569db238714fe5371c`.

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
