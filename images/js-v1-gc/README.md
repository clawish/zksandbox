# Runtime image `js-v1-gc` — 2.0.0 Annex D `gc` profile

`images/js-v1-gc/` is the F-16c 2.0.0 runtime image recipe demonstrating
`language.spec_version = "2.0.0"` with `language.extensions = ["gc"]` and the
pinned allocator declaration (`spec/language/js.md` §11.5 annex D.5;
`spec/zksandbox.md` §9.2.1–§9.2.2). It is a new image, never a mutation of the
v1 `images/js-v1/` image.

- Manifest: [`manifest.json`](manifest.json)
- `image_id = SHA-384("zksandbox/image/v1\0" || manifest_bytes)`:
  `b24ab2f796fcaa654156dbed0ca2231ba156fb97c8b47edcfe8eb8b4730a219a9a50a45ca5f0f3829d5d42a5081a10b3`
- `language`: `id=js`, `spec_version=2.0.0`, `extensions=["gc"]`,
  `ecma_edition=ECMA-262-2024`, `unicode_version=15.0.0`, `floats=true`.
- `allocator`: `{"id":"zkvm-runtime-memory64-bump-v1","gc":"zkvm-runtime-ms-v1","gc_threshold_bytes":1048576}`
  (`0 < threshold <= max_image_memory_bytes`; `IO-B11` validated by registry and
  CLI bundle validation).
- Default script [`script.js`](script.js) allocates an array per loop iteration
  (2000 iterations, ~1.04 MiB total) and writes `1999000`; it fits the packaged
  64 MiB `run_memory_limit`. `ZKVM_SCRIPT=<path>` builds an alternate gc-property
  script through the same recipe.
- The recipe reuses the production runtime assets in `../js-v1/` and uses
  `softfloat_symbols.S` `tail` trampolines like the other extension images.

Build:

```bash
bash images/js-v1-gc/build.sh --write-manifest
bash images/js-v1-gc/build.sh /tmp/js-v1-gc
```

The pinned collector implementation and its stress/limit tests live in
`compiler/crates/zkvm-runtime/src/gc.rs` and
`compiler/crates/zkvm-runtime/tests/f16_gc_*.rs`; the strict gate is
`compiler/tools/f16-gc-gate.mjs`. Evidence and the explicit AOT lowering scope
boundary are in [`spec/notes/f16-gc.md`](../../spec/notes/f16-gc.md).
