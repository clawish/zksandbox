# Runtime image `js-v1-gc` — 2.0.0 Annex D `gc` profile

`images/js-v1-gc/` is the F-16 2.0.0 runtime image recipe demonstrating
`language.spec_version = "2.0.0"` with `language.extensions = ["gc"]` and the
pinned allocator declaration (`spec/language/js.md` §11.5 annex D.5;
`spec/zksandbox.md` §9.2.1–§9.2.2). It is a new image, never a mutation of the
v1 `images/js-v1/` image.

- Manifest: [`manifest.json`](manifest.json)
- `image_id = SHA-384("zksandbox/image/v1\0" || manifest_bytes)`:
  `7b8cd9fa1adf4dbbd04c47638e9b56d35b3b8bf4ccfc3143aefb07025ceda07823db86aebaedef02ddd598be66f84e08`
- `language`: `id=js`, `spec_version=2.0.0`, `extensions=["gc"]`,
  `ecma_edition=ECMA-262-2024`, `unicode_version=15.0.0`, `floats=true`.
- `allocator`: `{"id":"zkvm-runtime-memory64-bump-v1","gc":"zkvm-runtime-ms-v1","gc_threshold_bytes":262144}`
  (`0 < threshold <= max_image_memory_bytes`; `IO-B11` validated by registry and
  CLI bundle validation).
- Lowering runs with `ZKVM_RUNTIME_ABI=1 ZKVM_LANGUAGE_EXTENSIONS=gc`: all
  script-heap allocations call `zkrt_gc_alloc` (the pinned mark-sweep raw
  collector in the separate `gc-abi` staticlib / `compiler/crates/zkvm-gc`),
  and allocation/call safepoints spill the lowered root stack. The shared v1
  `runtime-abi` staticlib is untouched, so v1 ELF/vk/manifest bytes stay
  identical.
- Default script [`script.js`](script.js) allocates an array per iteration
  (600 iterations, 312,000 cumulative bytes, crossing the 262,144-byte GC
  threshold) and writes `179700`; it fits the packaged 64 MiB
  `run_memory_limit`. `ZKVM_SCRIPT=<path>` builds an alternate gc-property
  script through the same recipe.
- The recipe reuses the production runtime assets in `../js-v1/` and uses
  `softfloat_symbols.S` `tail` trampolines like the other extension images.

Build/run:

```bash
bash images/js-v1-gc/build.sh --write-manifest
bash images/js-v1-gc/build.sh /tmp/js-v1-gc
./engine/target/release/zks run --elf /tmp/js-v1-gc/runtime.elf \
  --input /tmp/js-v1-gc/region.bin --hash sha384 \
  --ram-log-words 24 --input-log-words 18 --output-log-words 8
# exit_code: 0; output: u64be(2) || "[]" || "179700"
```

The single production collector implementation and stress/limit/root tests
live in `compiler/crates/zkvm-gc/` (`RawGc` over guest linear memory); the
strict gate is `compiler/tools/f16-gc-gate.mjs`. The gate builds each vector's
real gc ELF through this recipe and executes it with `zks run --elf` (no JS
collector mirror). Evidence, real-image pressure
vector results and proof-status notes are in
[`spec/notes/f16-gc.md`](../../spec/notes/f16-gc.md).
