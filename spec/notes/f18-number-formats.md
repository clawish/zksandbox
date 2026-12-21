# F-18 evidence — exact Annex D.4 `number-formats` conversions, 2.0.0 image and registry dispatch

Non-normative acceptance evidence for `tasks/feature/F-18-tasks.md`,
`spec/language/js.md` §11.0/§11.4 (annex D.4 `number-formats`), annex A.4, and
`spec/zksandbox.md` §9.2.1. Slices: F-18a `1330016` (exact `toFixed`),
F-18b `f7064ce` (`toPrecision`/`toExponential`/radix `toString`, activation),
F-18c in the commit adding this note (oracle vectors/gate, 2.0.0 image,
registry dispatch test, evidence/docs). No receipt/artifact wire field changed;
v1 manifest/vector corpus and other 2.0 images stay unchanged.

## F-18a — exact `toFixed`

`compiler/crates/zkvm-number-formats/src/lib.rs` (a new crate, leaving the v1
shared runtime crate byte-identical) implements Annex A.4 over
binary64 bit patterns with arbitrary-precision integer (limb) arithmetic and no
host FPU/`dtoa`/`printf`/`Number.toString`:

- `f = ToIntegerOrInfinity(arg)`; range `0..=100` is checked **before**
  special values (R-19 `toFixed digits out of range`, catchable); NaN, ±∞,
  and `-0` follow A.4 (`(-0).toFixed(2) = "0.00"`).
- For `|x| < 10^21`, `n` is the exact nearest integer to `|x|·10^f`, ties
  choosing the larger magnitude (`round_scaled` on exact numerator/denominator);
  `|x| >= 10^21` returns annex A.3 (`number_to_string_bits`).
- Argument/result lowering (`lower.mjs`) calls the runtime ABI helper under the
  `number-formats` 2.0 extension; `undefined` is the sentinel interpreted as 0
  by ToIntegerOrInfinity. Runtime ABI charges a fixed worst-case 256 steps +
  400,000 cycles per call (value-independent digit/limb bound).

## F-18b — `toPrecision`, `toExponential`, radix `toString`

- `toPrecision(p)`: `undefined`/absent returns annex A.3 shortest; non-finite
  values return `"NaN"`/`"±Infinity"` before the range check; `p` outside
  1..100 raises R-11 `precision out of range`; exact significant-digit rounding
  (ties larger magnitude, carry normalization) with ECMAScript fixed/scientific
  placement (`e < -6` or `e >= p`).
- `toExponential(f)`: non-finite values return their special strings before
  the range check; `f` outside 0..100 raises R-11; exact rounding on the exact
  binary64 value with carry to `10^(f+1)` normalized to exponent `e+1`;
  `-0` prints `0...e+0`.
- `toString(radix)`: radix 10 remains annex A.3; radix 2..36 uses the exact
  shortest round-trip representation (minimal digit count `k` whose candidate
  lies in the exact binary64 rounding interval, bounds scaled by `2^1076`;
  closest candidate, tie to even significand), lowercase digits, fixed
  positional formatting (no scientific notation for radix ≠ 10).
  Non-integer/out-of-range radix raises R-10 `radix out of range`; radix 10 is
  unchanged; `-0` → `"0"`, NaN/±∞ preserved.
- **Activation:** the subset validator releases only these D.4 Number methods
  from JS-B17 when `--extensions number-formats` (2.0.0 manifest extension);
  `toLocaleString`, the transcendental `Math` list, `**`/`**=`, and JS-B9
  remain banned. 1.0.0 manifests/scripts keep the v1 bans verbatim.
- **Cost:** every ABI conversion charges 256 steps and 400,000 cycles
  (worst-case path, independent of input data) in addition to the bridge's
  per-wasm-op charge.

## F-18c — oracle vectors, 2.0.0 image, runtime and registry evidence

- Independent oracle: `compiler/tools/f18-number-formats-oracle.py` evaluates
  the vector scripts directly from annex D.4/A.4 with Python `Fraction` /
  integer arithmetic (no lowering, runtime library, or JS engine), and emits
  every conversion call's binary64 operand/argument bits plus expected result
  or pinned fault message.
- Vectors: `vectors/extensions/number-formats/` (18 cases covering rounding ties,
  ±0/NaN/±Infinity, large/small magnitudes, all radix boundaries 2..36,
  radix/extreme outputs, fault boundaries, undefined arguments, determinism)
  and `vectors/extensions/number-formats-reject/` (9 validator rejects for v1
  JS-B17/B9 and still-banned constructs under `number-formats`). `vectors/`
  (v1 corpus) is byte-unchanged.
- Differential gate: `compiler/tools/f18-number-formats-gate.mjs` checks the
  independent oracle hashes, lowers every vector under the 2.0 extension, runs
  the Rust `zkvm-number-formats` implementation over all 146 oracle conversion
  calls (`compiler/crates/zkvm-number-formats/examples/f18_convert.rs`), and checks
  validator rejects/activation:

```bash
node compiler/tools/f18-number-formats-gate.mjs
# F18 NUMBER-FORMATS PASS: conformance=18 oracle_calls=146 rust_diff=ok reject=9 activation=ok v1_corpus=unchanged
node compiler/tools/vector-runner.mjs
# RESULT: PASS (102/102)
```

- New recipe **`images/js-v1-number-formats/`** builds a 2.0.0 manifest with
  `language.extensions = ["number-formats"]`, A=24 profile, from its own
  `runtime-abi/` crate (linking `zkvm-number-formats` and the real
  `zkvm-runtime`) staticlib:
  - `image_id = 991f931dec9df6e89774e36d2b831540562dbf7a347d44704081184a1df612606936cd13176695324a43a05a79e1624c`
  - `compiler_image = 338fe3582568549b643ff3681b673c38fb978bffa312915af5b85619145492edea94d8af328152f8097d9a3cc8ec8c77`
  - `artifact_hash = bd561b3cb4a773316c4bc690d0f671155039645994d3b846c978fd2e7f9cdaf6fc0df6f5c53bb3f346b33dc0ea4dd9fb`
  - `payload_len = 258592`; `payload_sha384 =
    062928e55a737f44d4e8e04f5fb1c28461ef512076b18c475b4e7a833e2d22e8a966622fb80a9d61b5cb28409448fc18`;
    `vk.bin` sha384 =
    cf4a298adc04bee099191f6d56cc875ca79b52cada2353bbbeb1f7b98928d610adb4544853c401cae727b68d894706e3.
  - Clean rebuild to a second output directory reproduced the same manifest
    verification/image_id/artifact_hash.

Default script (`images/js-v1-number-formats/script.js`) executes `toFixed`,
`toPrecision`, `toExponential`, radix `toString`, and a caught R-19 fault
through the real A=24 runtime:

```bash
bash images/js-v1-number-formats/build.sh /tmp/f18-repro
om run --elf images/js-v1-number-formats/build/runtime.elf   --input images/js-v1-number-formats/build/region.bin --hash sha384   --ram-log-words 24 --input-log-words 18 --output-log-words 8 --max-cycles 40000000
# exit_code: 0; status: OK; steps_used: 5460; output_hash:
# c27f1bc6aec94f078447a0f71abda90112cb8cbaf362e828b15f3c907b9c1c1495005446fa6ac09af430dd4c6ae074ef
# wall ≈ 64.9 s, peak RSS ≈ 10.27 GiB on the 12 GiB WSL host
```

The claim `output_hash` equals `SHA-384("zksandbox/output/v1\0" ||
u64be(42) || "1.3|1.23|1.23e+2|ff|toFixed digits out of range")`, confirming
real-runtime execution and caught R-19 propagation. No proof was attempted for
this larger 2.0 extension image (host memory limit; matches F-14 scope).

- **Registry-selected path (F-19):**

```bash
cd compiler && cargo test -p zkvm-backend --test f18_number_formats_image
# 1 passed
```

The test registers the actual 2.0 `js-v1-number-formats` manifest alongside
the real v1 A=20 fixture in one `ImageRegistry`: compile/prove dispatch resolve
the 2.0 entry by `image_id`/artifact `meta.image_id`, a 2.0/v1 wrong artifact
pairing rejects `IO-B7`, and the v1 receipt verifies through
`BackendReceiptVerifier` under its own entry while the 2.0 image is loaded.

## v1/gates and refresh note

- `images/js-v1/` manifest/image_id and ELF/vk remain unchanged. The new
  `lower.mjs`/`zkvm-runtime` changes alter `compiler_image`/artifact meta for
  rebuilt A=20 proof artifacts (as any compiler change does); the V-01 live
  pipeline, `images/js-v1-a20/README.md`, and V-05b evidence line were
  refreshed accordingly (A=20 proof 571,094 B, peak RSS ≈ 1.90 GiB, wall
  ≈ 40.9 s). Historical F-12 A=24 proof remains the seal for its committed
  artifact hash.
- Strict vector runner remains **102/102**; F-18 gate passes (18 conformance,
  146 oracle/Rust differential calls, 9 rejects, activation); V-03 39/39 +
  79/83; V-04 2,700 + 14,981; V-05 release gate mandatory 10/10 (run at
  F-18c). No A=26/A=28 proofs.
