# Runtime image `js-v1-map-set` — 2.0.0 Annex D `map-set` profile

`images/js-v1-map-set/` is the F-14c 2.0.0 runtime image recipe demonstrating
`language.spec_version = "2.0.0"` with `language.extensions = ["map-set"]`
(`spec/language/js.md` §11 annex D.1; `spec/zksandbox.md` §9.2.1). It is a new
image (`image_id` below), never a mutation of the v1 `images/js-v1/` image.

- Manifest: [`manifest.json`](manifest.json)
- `image_id = SHA-384("zksandbox/image/v1\0" || manifest_bytes)`:
  `7dcb868849d5152d389c618aa50110c6f5427bdcb9d973ae2fc23c066865ab26b11301cbe135593c937ce0b0badaa5fd`
- `language`: `id=js`, `spec_version=2.0.0`, `ecma_edition=ECMA-262-2024`,
  `unicode_version=15.0.0`, `floats=true`, `extensions=["map-set"]`.
- `backend`: `rv64im` v0.2.0, `ligerito` / `provable-120` / `sha384`, A=24.
- `artifact_hash`:
  `1eb105a1fcc60d6e5aff2188678697aa4ffc4f8e9c05f87b4f4997533ba626ec4cd029aa376f54d7bb4e00994bc4e419`.
- `payload_len = 106848`; `payload_sha384` (`sha384(runtime.elf)`) =
  `b36eee68e7c73cd86c7a07f5eb8b94249e64785324520f7ce6edea16ceb518ba5fcbfb0aa11588590d6b22c4d8c1ea7d`;
  `vk.bin` sha384 =
  `395f7679b3bac9031cb9ff69107dc180a507952d95acd46e10d6f060a5f5bff6005151b05367e3079a8e379f7ca54ebc`.

The recipe reuses the production runtime assets in `../js-v1/` (`runtime-abi/`,
`runtime_shim.c`, `link-a24.ld`, `package.py`) and adds a 2.0.0 manifest writer
plus `softfloat_symbols.S` trampolines using `tail` (the larger Map/Set lowering
text can exceed the ±1 MiB `j` range). Default script:
[`script.js`](script.js) (Map set/get + Set add/size through the real runtime).
`ZKVM_SCRIPT=<path>` builds an alternate Map/Set script through the same recipe.

```bash
bash images/js-v1-map-set/build.sh --write-manifest
bash images/js-v1-map-set/build.sh /tmp/js-v1-map-set   # default: verify manifest
```

Evidence/commands: [`spec/notes/f14-map-set.md`](../../spec/notes/f14-map-set.md).
