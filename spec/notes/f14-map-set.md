# F-14 evidence — `map-set` Annex D.1 extension, 2.0.0 image and registry dispatch

Non-normative acceptance evidence for `tasks/feature/F-14-tasks.md`,
`spec/language/js.md` §11.0–§11.1 (annex D `map-set`), and
`spec/zksandbox.md` §9.2.1 (`IO-B11`). Slices: F-14a `cfaf3db` (2.0.0 manifest
plumbing/validation), F-14b `26c7940` (lowering, activation, vectors/oracle
gate), F-14c in the commit adding this note (2.0.0 image, runtime execution,
registry dispatch test, evidence/docs). No receipt/artifact wire field changed
beyond the §9.2.1 manifest fields; v1 corpus and images stay at v1.

## F-14a — 2.0.0 manifest support + IO-B11

`zkvm-registry` now accepts `language.spec_version` `1.0.0` and `2.0.0` while
validating the §9.2.1 extension fields:

- `language.extensions` is legal only on non-1.0.0 manifests, must be an array
  of known ids (`map-set`, `bigint`, `libm`, `number-formats`, `gc`) strictly
  sorted with no duplicates; a 1.0.0 manifest carrying the key, an unknown id,
  a duplicate, or an unsorted list rejects **`IO-B11`**.
- `libm` is required iff the `libm` extension is active and forbidden otherwise;
  `gc` requires `allocator.gc = "zkvm-runtime-ms-v1"` and
  `0 < gc_threshold_bytes <= max_image_memory_bytes`; forbidden otherwise
  (`IO-B11`).
- 1.0.0 manifests keep the exact v1 shape/bytes; `io-b4` still rejects
  unsupported language/backend profiles.

Commands/results:

```bash
cd compiler && cargo test -p zkvm-registry
# registry_validation: 3 passed; dispatch: 4 passed
```

## F-14b — Annex D.1 Map/Set implementation, activation, vectors/oracle

- **Compiler lowering** (`compiler/tools/lower/lower.mjs`) implements `Map` and
  `Set` as deterministic in-runtime linear-memory structures:
  - `Map`/`Set` globals and constructors `new Map()`, `new Map([[...]])`,
    `new Set()`, `new Set([...])`; no iterators.
  - Method table exactly D.1: Map `set/get/has/delete/clear/size/forEach/keys/
    values/entries`; Set `add/has/delete/clear/size/forEach/values`.
    `keys/values/entries` (and `Set.values`) return **arrays** (dynarr layout),
    not iterators; `set`/`add` return `this` for chaining.
  - Primitive-only keys/Set values with SameValueZero: keys are encoded as
    tag-prefixed canonical strings (`N`+exact numberToString with `-0`
    normalized to `0`, `S`+UTF-8 bytes, `B0`/`B1`, `Z` null, `U` undefined), so
    `NaN` equals `NaN`, `+0`/`-0` match, `1` and `"1"` differ, and no coercion
    occurs. Insertion order is an entry array; update keeps position, delete
    shifts entries, re-add appends. Static literal non-primitive keys are a
    compile-stage reject (`map key must be a primitive`); dynamic ones raise
    catchable R-04 with pinned message `map key must be a primitive`.
  - `Map`/`Set` in a JSON/slot position raises the existing shape/JSON fault
    (`shape mismatch: value does not conform to declared shape` /
    `slot argument is not JSON-shaped`); never `{}`/`[]`.
  - `String(boolean)` for the Map/Set boolean-returning methods now renders
    `true`/`false` (standard JS intersection; v1 vectors unchanged).
- **Subset validator** (`zkvm-subset`): `validate_*_with_extensions` and
  `zksandbox ... --extensions map-set` remove only `Map`/`Set` from JS-B9;
  `WeakMap`, `Symbol`, `BigInt`, etc. stay JS-B9 rejects.
- **Bridge**: `zkvm-bridge` materializes large stack frames/offsets with a
  temporary register when they exceed the 12-bit `sp` immediate (Map/Set
  lowering produces larger frames; small v1 frames emit byte-identical asm).
- **Vectors**: `vectors/extensions/map-set/` adds 8 conformance cases (including
  SameValueZero, insertion order, array-returning keys/values/entries,
  forEach, caught R-04 and caught JSON shape fault); `vectors/extensions/reject/` adds
  5 reject/activation cases (JS-B9 v1 Map/Set, WeakMap with map-set, static
  literal key rejects). `vectors/` (v1 corpus) is byte-unchanged.
- **Independent oracle**: `compiler/tools/f14-map-set-oracle.py` evaluates the
  oracle-true vectors directly from annex D.1 semantics in Python (no lowering,
  runtime, or JS engine; uses the annex A.3 number formatter from the existing
  oracle helper). Gate:

```bash
node compiler/tools/f14-map-set-gate.mjs
# F14 MAP-SET PASS: conformance=8 oracle=4 reject=5 activation=ok v1_corpus=unchanged
node compiler/tools/vector-runner.mjs
# RESULT: PASS (102/102)
```

## F-14c — 2.0.0 image, runtime execution and registry dispatch

New recipe **`images/js-v1-map-set/`** (v1 `images/js-v1/` untouched) builds a
2.0.0 manifest with `language.extensions = ["map-set"]`, A=24 profile, through
the real `zkvm-runtime` ABI staticlib:

- `image_id = 828af588916aea6ce6c696142c26e3420e9cc800cded7df599659aad925013c22a6f807784aa694a9fa620402f37d0db`
  (new image; distinct from v1 `9521af61…9b91`)
- `compiler_image = 1123af4f83bcad3919d5c28ea1b7a42a74ffba31ce40da26e80252c9f7d1b80422b4e844d7e6bdf95344b84623171472`
- `artifact_hash = a33d4c7f1230b55e72f4d26e1cbfbb03739d7cd5487f1c13792e132f3e26cab44c4c261ce48cf48338196ad0f4f6356e`
- `payload_len = 325080`; `payload_sha384 =
  9c57fffd8544e9f3686b6494bd4790036448aef7b5533a343483448237a8de89160bff71a3182a921f2bba7a0e9b10ef`;
  `vk.bin` sha384 =
  7a77302616673a28efbb00feb5935fca015d099c33426ce8f104ef357efe1eab030c8050569aff2b9ce8c6bb43f69e97.
- Default script (`images/js-v1-map-set/script.js`) exercises `new Map()`,
  `set/get`, `new Set()`, `add`, and `size` through the real runtime image.
  The recipe's `softfloat_symbols.S` uses `tail` trampolines because the larger
  Map/Set lowering text can exceed the ±1 MiB `j` range used by the v1 recipe.

Build/execution command and captured claim (default 2.0 image, A=24, I=18,
O=8; `om run` only — no proof was attempted for this extension image; no
A=26/A=28 proof):

```bash
bash images/js-v1-map-set/build.sh /tmp/js-v1-map-set
om run --elf /tmp/js-v1-map-set/runtime.elf --input /tmp/js-v1-map-set/region.bin \
  --hash sha384 --ram-log-words 24 --input-log-words 18 --output-log-words 8 \
  --max-cycles 40000000
# exit_code: 0; status OK; steps_used: 1382; output_hash:
# 491a0baf685607539a94408e7b9471317a33aeb8cb4d20ed6dd84497d1fc51521b7c628f3d6ca21da5d8a2c2ee785f89
```

The claim `output_hash` equals `SHA-384("zksandbox/output/v1\0" ||
u64be(3) || "1|1")` — the script's program output `1|1` — confirming real
runtime execution of the Map/Set script.

**Registry-selected path (F-19):**

```bash
cd compiler && cargo test -p zkvm-backend --test f14_map_set_image
# 1 passed
```

The test registers the actual 2.0 `js-v1-map-set` manifest alongside the real
v1 A=20 fixture in one `ImageRegistry`: compile/prove dispatch resolve the 2.0
entry by `image_id`/artifact `meta.image_id`, a 2.0/v1 wrong artifact pairing
rejects `IO-B7`, and the v1 receipt verifies through `BackendReceiptVerifier`
under its own entry while the 2.0 image is also loaded (never a global image).

## v1/gates and refresh note

- `images/js-v1/` manifest/image_id and runtime ELF/vk are unchanged; the new
  lowering changes only `compiler_image`/artifact meta for rebuilt hello
  artifacts (as any compiler change does), and the A=20 V-01/V-05b evidence and
  README hashes were refreshed accordingly. The F-12 A=24 proof remains the
  historical seal for its committed artifact_hash/compiler_image.
- Strict vector runner remains **102/102**; F-14 map-set gate passes
  (8 conformance / 4 oracle / 5 reject / activation); V-03 39/39 + 79/83;
  V-04 2,700 + 14,981; V-05 release gate mandatory 10/10 (run at F-14c).
- No A=26/A=28 proofs; `images/js-v1-a28/` retained unchanged.
