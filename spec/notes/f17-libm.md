# F-17 evidence — Annex D.3 `libm` pinned subset (`Math.cbrt`, `Math.hypot`), 2.0.0 image and registry dispatch

Non-normative acceptance evidence for `tasks/feature/F-17-tasks.md`,
`spec/language/js.md` §11.0/§11.3 (annex D.3 `libm`), and `spec/zksandbox.md`
§9.2.1. Slices: F-17a `613ceac` (pinned implementation, ABI lowering, manifest
wiring), F-17b `42ccb4a` (independent oracle, vectors, differential gate),
F-17c in the commit adding this note (registry test, image evidence, docs).
No receipt/artifact wire field changed; v1 manifest/vector corpus stays
byte-identical.

## Scope and unreleased functions (normative Annex D.3 rule)

Annex D.3 requires correct rounding for every released function and states:
"A function whose correct rounding cannot be established stays banned." This
slice's pinned runtime implementation establishes exact correct rounding for
the algebraic subset:

- **Released:** `Math.cbrt(x)`, `Math.hypot(...args)`.
- **Left unreleased (stay JS-B17 rejects under `libm`):** `Math.sin`, `cos`,
  `tan`, `asin`, `acos`, `atan`, `atan2`, `sinh`, `cosh`, `tanh`, `asinh`,
  `acosh`, `atanh`, `exp`, `expm1`, `log`, `log1p`, `log2`, `log10`, `pow`,
  and the `**`/`**=` operators. The pinned implementation does not yet carry a
  ≥122-bit fixed-point polynomial + argument-reduction algorithm whose
  correct rounding is established for these functions (and `pow`/`**`), so
  they are not released and no approximation is counted as passing. No
  unresolved approximation gaps are reported as released.

## F-17a — pinned implementation and manifest wiring

- `compiler/crates/zkvm-libm/src/lib.rs` is a new `no_std` crate (separate
  from the shared v1 runtime crate so v1 images remain byte-identical). It
  uses only unsigned arbitrary-precision integer arithmetic; there is no host
  libm, host FPU, floating-point operator, or host formatting.
  - `cbrt_bits`: preserves signed zero/±Infinity, canonicalizes NaN, and for
    finite non-zero `x = m·2^e` performs a monotone binary search over positive
    binary64 magnitude encodings. Each step compares the exact rational
    `x` with `(candidate value)^3` using Big integers; the final adjacent-bin
    choice compares against the exact dyadic midpoint, ties choosing the even
    significand (binary64 ties-to-even). This includes subnormal inputs,
    max finite, and exact cubes (`cbrt(27) = 3`, `cbrt(-8) = -2`).
  - `hypot_bits`: returns `+Infinity` if any argument is ±Infinity (even with
    NaN), else canonical NaN if any argument is NaN, `+0` for empty/all-zero
    args; otherwise computes the exact binary-rational sum of squares in one
    Big integer, then correctly rounds its square root by the same exact-bin
    midpoint search. There is no intermediate overflow/underflow; `-0` inputs
    produce `+0`.
- **Metering:** `images/js-v1-libm/runtime-abi` exposes `zkrt_libm_cbrt` and
  `zkrt_libm_hypot`; every call charges a fixed worst-case 256 steps +
  400,000 cycles (value-independent) before the exact computation.
- **Manifest wiring:** `build.sh` emits `language.extensions=["libm"]` plus
  top-level `"libm": {"id": "zkvm-libm-exact-algebraic-v1", "hash":
  "<sha384(compiler/crates/zkvm-libm/src/lib.rs)>"}`; `zkvm-registry` already
  enforces the `IO-B11` `libm` presence/absence and shape rules.
- **Activation:** `zkvm-subset` releases only `Math.cbrt`/`Math.hypot` from
  JS-B17 under the `libm` extension; `lower.mjs` lowers only those two calls
  to the runtime ABI imports. `Math.sin` etc., `**`/`**=`, other extensions'
  bans (e.g. JS-B9), and v1 behavior are unchanged.

Commands/tests:

```bash
cd compiler && cargo test -p zkvm-libm
# 2 passed
cargo test -p zkvm-subset --test f17_activation --test checks
# f17_activation: 1 passed; checks: 4 passed
```

## F-17b — independent oracle, vectors and differential gate

- `compiler/tools/f17-libm-oracle.py` is an independent from-spec oracle using
  exact Python integers/`Fraction` arithmetic (no runtime, lowering, libm, or
  JS engine): exact binary-rational value of inputs, exact cube/square
  root bin binary search with midpoint tie-to-even, special values and signs.
  `--calls-json` emits every `Math` call's argument/result bit patterns.
- Vectors:
  - `vectors/extensions/libm/` — 7 conformance cases (cbrt basic/special/rounding,
    hypot basic/special/rounding, determinism) with 74 oracle calls covering
    ±0, NaN, ±Infinity, subnormals, max finite, large/small scales, multi-arg
    hypot, overflow-safe sums, exact results and hard-to-round random values.
  - `vectors/extensions/libm-reject/` — 11 validator rejects: v1 `cbrt`/`hypot`
    JS-B17, residual `sin`/`cos`/`tan`/`exp`/`log`/`pow`/`**`/`**=` under
    `libm`, and JS-B9 `Map` under `libm`.
  - `vectors/` (v1 corpus) is byte-unchanged.
- Gate: `compiler/tools/f17-libm-gate.mjs` checks oracle expected hashes,
  lowers every vector under the `libm` extension, runs the Rust implementation
  over all 74 oracle calls (`compiler/crates/zkvm-libm/examples/f17_eval.rs`),
  and checks rejects/activation:

```bash
node compiler/tools/f17-libm-gate.mjs
# F17 LIBM PASS: conformance=7 oracle_calls=74 rust_diff=ok reject=11 activation=ok v1_corpus=unchanged
node compiler/tools/vector-runner.mjs
# RESULT: PASS (102/102)
```

## F-17c — 2.0.0 image, runtime execution, registry path and evidence

New recipe **`images/js-v1-libm/`** builds a 2.0.0 manifest with
`language.extensions=["libm"]`, top-level `libm` pin, A=24 profile from its own
runtime-ABI staticlib linking `zkvm-libm` and the real `zkvm-runtime`:

- `image_id = 4d033f16dc63a97ffed3f815fde915526af276e194d0b651d2954b2c2838e5a07b96ef4a24eca0d6f72d92a7637913b4`
- `compiler_image = b2ecc7e6bc3de369ae2d3cb51d4463d08aa17b73270fb18e7257af55df53e1b0d437d25851449f04f8283925fa9ddadd`
- `artifact_hash = d42adbbbddf768854dd1b741326bee1fb0da5e9cfbc8f13a0e05c24b685d7a35b4208d49c4e2c14ad100273f3b5602ba`
- `payload_len = 82744`; `payload_sha384 =
  1000d6167293467c767ca2f534a872c93fbdf0af1286e7ce065320b8cdbc63203889796475191ab68da721c20051e3fb`;
  `vk.bin` sha384 =
  b9cacc77a8337855cb1190dd1dff8b708ab25328ebff0877b462473da6fb0f28f990b683e475e4569db238714fe5371c.
- `libm.id = "zkvm-libm-exact-algebraic-v1"`, `libm.hash =
  02d81d02e813cee3f9773481122900e716ff527a49f4543b804ad543ee259be524c7a871ebb9552c0529689418f0ac90`
  (matches `sha384(compiler/crates/zkvm-libm/src/lib.rs)`).
- Clean rebuild to a second output directory reproduced the same manifest
  verification/image_id/artifact_hash.

Default script (`images/js-v1-libm/script.js`) checks exact equality of
`cbrt`/`hypot` results (including 1e308 hypot overflow safety) through the real
A=24 runtime and writes `true`:

```bash
bash images/js-v1-libm/build.sh /tmp/f17-repro
om run --elf images/js-v1-libm/build/runtime.elf \
  --input images/js-v1-libm/build/region.bin --hash sha384 \
  --ram-log-words 24 --input-log-words 18 --output-log-words 8 --max-cycles 40000000
# exit_code: 0; status: OK; steps_used: 1422; output_hash:
# 36399ac39285338ec4a5502b1e62b311b2870d8d4a6be6ec085a68db1147a0e0ea22e5e21be659c3d6d0c5bfb478e1ee
# wall ≈ 7.6 s, peak RSS ≈ 3.12 GiB on the 12 GiB WSL host; two runs had identical claim/output_hash
```

The claim `output_hash` equals `SHA-384("zksandbox/output/v1\0" ||
u64be(4) || "true")`, confirming real-runtime execution. No proof was attempted
for this 2.0 extension image (host memory ceiling, same scope as F-14/F-18).

- **Registry-selected path (F-19):**

```bash
cd compiler && cargo test -p zkvm-backend --test f17_libm_image
# 1 passed
```

The test registers the actual 2.0 `js-v1-libm` manifest (asserting
`spec_version=2.0.0`, `extensions=["libm"]`, exact `libm {id,hash}`) alongside
the real v1 A=20 fixture in one `ImageRegistry`: compile/prove dispatch resolve
the 2.0 entry by `image_id`/artifact `meta.image_id`, a 2.0/v1 wrong artifact
pairing rejects `IO-B7`, and the v1 receipt verifies through
`BackendReceiptVerifier` under its own entry while the 2.0 image is loaded.

## v1/gates and refresh note

- `images/js-v1/` manifest/image_id and ELF/vk remain unchanged. The new
  `lower.mjs` change alters `compiler_image`/artifact meta for rebuilt A=20
  proof artifacts (as any compiler change does); V-01 live evidence,
  `images/js-v1-a20/README.md`, and V-05b evidence line were refreshed (A=20
  proof 569,174 B, peak RSS ≈ 1.91 GiB, wall ≈ 40.0 s). Historical F-12 A=24
  proof remains the seal for its committed artifact hash.
- Strict vector runner remains **102/102**; F-17 gate passes (7 conformance,
  74 oracle/Rust differential calls, 11 rejects, activation); V-03 39/39 +
  79/83; V-04 2,700 + 14,981; V-05 release gate mandatory 10/10 (run at
  F-17c). No A=26/A=28 proofs.
