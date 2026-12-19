# Runtime image `js-v1-map-set` — 2.0.0 Annex D `map-set` profile

`images/js-v1-map-set/` is the F-14c 2.0.0 runtime image recipe demonstrating
`language.spec_version = "2.0.0"` with `language.extensions = ["map-set"]`
(`spec/language/js.md` §11 annex D.1; `spec/zksandbox.md` §9.2.1). It is a new
image (`image_id` below), never a mutation of the v1 `images/js-v1/` image.

- Manifest: [`manifest.json`](manifest.json)
- `image_id = SHA-384("zksandbox/image/v1\0" || manifest_bytes)`:
  `828af588916aea6ce6c696142c26e3420e9cc800cded7df599659aad925013c22a6f807784aa694a9fa620402f37d0db`
- `language`: `id=js`, `spec_version=2.0.0`, `ecma_edition=ECMA-262-2024`,
  `unicode_version=15.0.0`, `floats=true`, `extensions=["map-set"]`.
- `backend`: `rv64i` v0.1.0, `ligerito` / `provable-120` / `sha384`, A=24.
- `artifact_hash`:
  `a33d4c7f1230b55e72f4d26e1cbfbb03739d7cd5487f1c13792e132f3e26cab44c4c261ce48cf48338196ad0f4f6356e`.
- `payload_len = 325080`; `payload_sha384` (`sha384(runtime.elf)`) =
  `9c57fffd8544e9f3686b6494bd4790036448aef7b5533a343483448237a8de89160bff71a3182a921f2bba7a0e9b10ef`;
  `vk.bin` sha384 =
  `7a77302616673a28efbb00feb5935fca015d099c33426ce8f104ef357efe1eab030c8050569aff2b9ce8c6bb43f69e97`.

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
