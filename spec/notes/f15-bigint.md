# F-15 evidence — Annex D.2 `bigint` extension, 2.0.0 image and registry dispatch

Non-normative acceptance evidence for `tasks/feature/F-15-tasks.md`,
`spec/language/js.md` §11.0–§11.2 (annex D.2 `bigint`), and
`spec/zksandbox.md` §9.2.1. Slices: F-15a `eb0ba92` (runtime core, parser
literal bridge, extension activation), F-15b `ca684a3` (lowering and runtime
ABI operators/faults/conversions), F-15c in the commit adding this note (oracle
vectors/gate, 2.0.0 image, registry dispatch test, evidence/docs). No
receipt/artifact wire field changed; v1 manifest/vector corpus stays
byte-identical.

## F-15a — literal/type surface and runtime core

- `compiler/crates/zkvm-bigint/src/lib.rs` is a new `no_std` arbitrary-precision
  signed integer crate using canonical little-endian 64-bit limbs and a sign
  bit, with no host bigint library, host FPU, or approximation. It implements
  signed add/sub/mul, truncating div/rem (sign of dividend), BigInt `**` with
  non-negative exponent, two's-complement bitwise `& | ^ ~`, arithmetic
  shifts including negative shift counts, exact radix-2..36 formatting,
  strict decimal-string parsing, exact binary64→BigInt integer conversion,
  and nearest-even BigInt→binary64 rounding (`±Infinity` on overflow).
- `compiler/tools/parser/ast.mjs` serializes BigInt literal AST nodes to the
  JSON parser bridge (BigInt value replacer); `zkvm-subset` removes only
  `BigInt`/BigInt literals from JS-B9 when `--extensions bigint` is active
  (`f15_activation` passes; `Symbol`, `Map`, etc. remain B9).
- Literals: decimal/`0x`/`0o`/`0b` with `n`; fractional/exponent `n` forms are
  parser/compile rejects (`0n` is canonical zero). The lowering encodes
  literal limbs into runtime-allocated canonical blobs using STS-free i64
  stores.
- `typeof` is implemented over static types with the pinned seven results
  (`undefined`, `object`, `boolean`, `number`, `string`, `function`, and
  `"bigint"` for BigInt) — existing v1 type results are unchanged.
- `BigInt(x)` conversion and `new BigInt`/unary `+`/`>>>`/literal-negative-
  exponent compile rejects are wired in lowering. `Number(bigint)` rounds
  nearest-even binary64 exactly.

## F-15b — operators, faults and conversions

- Lowering maps BigInt `+ - * / % ** & | ^ << >>`, unary `-`/`~`, comparisons
  `== != === !== < > <= >=`, `++`/`--`, and compound assignments (`+=` etc.) to
  the runtime ABI; `/` and `%` truncate/sign per ECMAScript. BigInt/BigInt
  comparisons use exact signed compare; BigInt/number comparisons use exact
  mathematical rational comparison (no binary64 rounding of the BigInt),
  `===`/`!==` across types are false/true, and NaN makes relational/equality
  false (`!=` true).
- **Catchable faults** with pinned messages: R-05
  `cannot mix BigInt and other types` for arithmetic/bitwise mixing (including
  compound forms); R-06 `division by zero`; R-07 `invalid BigInt string` for
  invalid strings/non-integer or non-finite numbers; R-10 `radix out of range`;
  R-12 `cannot serialize a BigInt`; R-14 `exponent must be non-negative`
  (computed negative exponent; literal negative exponent is a compile reject).
  Mixed comparisons are allowed per D.2.
- `BigInt.prototype.toString(radix)` (absent/undefined → 10; radix ToInteger,
  integer 2..36 else R-10) returns exact lowercase output with `-` for
  negatives; string concatenation `"x" + 1n` uses the exact decimal form;
  `JSON.parse` never yields BigInt. No other implicit coercion exists; v1
  numeric/softfloat laws are untouched.
- **Metering:** `images/js-v1-bigint/runtime-abi` wraps every operation in a
  fixed-base plus limb-count charge (32+2·work steps, 50,000+2,000·work cycles,
  work = limb/work estimate for the op), deterministic and not dependent on
  the value pattern beyond size. Values live in runtime linear memory and
  count against `run_memory_limit`.
- Lowering/ABI runtime smoke also verified caught R-06/R-05/R-14, compound
  assignment, and postfix/prefix update through a temporary 2.0 image script
  (output matched `true|true`).

## F-15c — oracle vectors, image, runtime and registry evidence

- Independent oracle: `compiler/tools/f15-bigint-oracle.py` evaluates Annex D.2
  directly with Python arbitrary-precision integers (no lowering, runtime
  library, or JS engine), including exact BigInt/number comparison via
  `Fraction`, faults, conversions and radix formatting. `--calls-json` emits
  every BigInt operation/conversion trace entry (119 calls).
- Vectors: `vectors/extensions/bigint/` — 8 conformance cases (literals/type,
  arithmetic, exponent/bitwise/shifts, mixed comparisons, conversions,
  assignment/update, faults, determinism) checked against the oracle;
  `vectors/extensions/bigint-reject/` — 9 reject cases (v1 JS-B9 literal/`BigInt`,
  JS-B9 `Symbol` under bigint, compile rejects for `new BigInt`, unary `+`,
  `>>>`, literal negative exponent, `>>>=`, `**= -1n`). `vectors/` (v1 corpus)
  is byte-unchanged.
- Gate: `compiler/tools/f15-bigint-gate.mjs` checks oracle hashes, lowers every
  vector under the `bigint` extension, and runs the Rust `zkvm-bigint`
  implementation over all 119 oracle trace calls via
  `compiler/crates/zkvm-bigint/examples/f15_eval.rs`:

```bash
node compiler/tools/f15-bigint-gate.mjs
# F15 BIGINT PASS: conformance=8 oracle_calls=119 rust_diff=ok reject=9 activation=ok v1_corpus=unchanged
node compiler/tools/vector-runner.mjs
# RESULT: PASS (102/102)
```

- New recipe **`images/js-v1-bigint/`** builds a 2.0.0 manifest with
  `language.extensions=["bigint"]`, A=24 profile, from its own runtime-ABI
  staticlib linking `zkvm-bigint` and the real `zkvm-runtime`:
  - `image_id = d35b89afe31048567e48cae5bdae90e38e2de663876796735a953f801a4f6a2cea26e16068914a2261114bee6820a75b`
  - `compiler_image = dbc2266d0cbde4b84d88c38d05c4243fc3076cda3ca0713d201362fde11799db9067970aa11099dcdf7907958a4e1edb`
  - `artifact_hash = 62e40bf74ba19b706a07225493269146555326ff772b4f6dd384fe6bc3dfc03e6c6b4f5c0038569d9d84178fbd0a37cb`
  - `payload_len = 144656`; `payload_sha384 =
    a41562e58b93c833ba77f05b22239bd92aaeb301e2d3f11a180478f01cfd0df2c3f995bed0d9d806dc6a44ab8e169b70`;
    `vk.bin` sha384 =
    0610c2cb435d963d3d442a74c5326411a27ee103985e6687b50f2eeeac06fca8b8f2154acbf8478374885fa33b73edf5.
  - Clean rebuild to a second output directory reproduced the same manifest
    verification/image_id/artifact_hash.

Default script (`images/js-v1-bigint/script.js`) exercises literals, `+ -`,
comparison, radix `toString`, `typeof`, `BigInt()` string parsing and string
concatenation through the real A=24 runtime and writes `true`:

```bash
bash images/js-v1-bigint/build.sh /tmp/f15-repro
ulimit -v 7000000
om run --elf images/js-v1-bigint/build/runtime.elf \
  --input images/js-v1-bigint/build/region.bin --hash sha384 \
  --ram-log-words 24 --input-log-words 18 --output-log-words 8 --max-cycles 40000000
# exit_code: 0; status: OK; steps_used: 1006; output_hash:
# 36399ac39285338ec4a5502b1e62b311b2870d8d4a6be6ec085a68db1147a0e0ea22e5e21be659c3d6d0c5bfb478e1ee
# wall ≈ 16.6 s, peak RSS ≈ 6.49 GiB; two runs had identical claim/output_hash
```

The claim `output_hash` equals `SHA-384("zksandbox/output/v1\0" ||
u64be(4) || "true")`. The 7 GB `ulimit` was used only as a host safety cap
after an earlier larger-script image caused WSL OOM; the final image fits.
No proof was attempted for this larger 2.0 extension image (same host scope as
F-14/F-17/F-18).

- **Registry-selected path (F-19):**

```bash
cd compiler && cargo test -p zkvm-backend --test f15_bigint_image
# 1 passed
```

The test registers the actual 2.0 `js-v1-bigint` manifest
(`spec_version=2.0.0`, `extensions=["bigint"]`) alongside the real v1 A=20
fixture in one `ImageRegistry`: compile/prove dispatch resolve the 2.0 entry
by `image_id`/artifact `meta.image_id`, a 2.0/v1 wrong artifact pairing rejects
`IO-B7`, and the v1 receipt verifies through `BackendReceiptVerifier` under its
own entry while the 2.0 image is loaded.

## v1/gates and refresh note

- `images/js-v1/` manifest/image_id and ELF/vk remain unchanged. The new
  `lower.mjs` change alters `compiler_image`/artifact meta for rebuilt A=20
  proof artifacts (as any compiler change does); V-01 live evidence,
  `images/js-v1-a20/README.md`, and V-05b evidence line were refreshed (A=20
  proof 567,846 B, peak RSS ≈ 1.90 GiB, wall ≈ 45.4 s). Historical F-12 A=24
  proof remains the seal for its committed artifact hash.
- Strict vector runner remains **102/102**; F-15 gate passes (8 conformance,
  119 oracle/Rust differential calls, 9 rejects, activation); V-03 39/39 +
  79/83; V-04 2,700 + 14,981; V-05 release gate mandatory 10/10 (run at
  F-15c). No A=26/A=28 proofs.
