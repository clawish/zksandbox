# F-15 — BigInt language extension (0.2.x backlog)

**Status:** DONE (F-15a `eb0ba92`, F-15b `ca684a3`, F-15c commit adding `spec/notes/f15-bigint.md`). **Type:** feature.

## Job

Add deterministic `BigInt` as a 0.2.x JavaScript language extension with pinned
literal/operator/conversion/JSON semantics, replacing its current JS-B9 ban.
The amendment is pre-written in `spec/language/js.md` §11.2 and activates for
a 2.0.0 manifest carrying the `bigint` extension; the work is runtime/compiler
support and vectors.

## Read first

- `spec/language/js.md` §11.0–§11.2 (annex D `bigint`), §2.1 (numeric law),
  §3 (JS-B9/JS-B17), §5, annex A; `spec/zksandbox.md` §9.2.1
- `spec/zksandbox.md` §4 (determinism/memory), §8 (versioning)
- Existing number conversion/softfloat implementation and oracle tools

## Activation note

A 2.0.0 manifest with sorted `language.extensions: ["bigint"]` (§9.2.1). Requires
the generic 2.0.0 manifest plumbing from F-14a (if not yet landed, implement the
generic plumbing first or share it); v1 (`1.0.0`) manifests, images and the
existing vector corpus stay byte-identical.

## Deliverables (three slices, one commit each, pushed to origin/develop)

- [x] **F-15a — literal/type surface.** `bigint` primitive, `n`-suffixed decimal/
      `0x`/`0o`/`0b` literals (fractional/exponent literal reject), `typeof`
      gains `"bigint"` (seven results), `BigInt(x)` conversion, compile rejects
      for `new BigInt`/unary `+`/`>>>`/literal negative exponent.
- [x] **F-15b — operators + faults.** `+ - * / % **`, unary `-`/`~`, bitwise,
      `<< >>`, `++`/`--` and compound forms; truncating `/`, sign of `%`;
      bigint/number comparison law; faults R-05 (mixing), R-06 (div zero), R-07
      (parse), R-10 (radix), R-12 (JSON.stringify), R-14 (negative exponent) with
      pinned messages; `Number(bigint)` rounding.
- [x] **F-15c — conversions, vectors, image, evidence.** `toString(radix)` 2..36
      exact; string concatenation; JSON policy; conformance/reject/oracle vectors;
      runtime/compiler support with deterministic limb-cost metering; a 2.0.0
      `bigint` image executed end-to-end through the registry path; evidence note
      `spec/notes/f15-bigint.md`; TASKS/PLAN updates.

## Do

- [x] Take annex D.2 as the spec: activate it through the 2.0.0 manifest
      extension `bigint`; report contradictions instead of inventing semantics.
- [x] Implement exact integer semantics and deterministic size/limit handling.
- [x] Add vectors for boundaries, conversions, mixing errors, JSON behavior and
      determinism; update oracle/differential coverage.
- [x] Record proof/determinism evidence and update task docs.

## Constraints

- Exact deterministic semantics; no approximation or host bigint big-bang.
- Keep existing `number` law unchanged except explicitly ruled mixing rules.
- No silent wire/spec version bump; follow versioning rules.

## Acceptance

Amended spec + complete vectors/rejects + deterministic implementation pass all
strict gates with oracle coverage recorded.

## Completion summary

- **F-15a (`eb0ba92`):** new `no_std` `zkvm-bigint` crate with canonical signed limbs and exact arithmetic/bitwise/shift/comparison/radix/conversion algorithms; parser BigInt literal bridge; subset activation removes only BigInt from JS-B9.
- **F-15b (`ca684a3`):** lowering and runtime ABI for literals, `typeof`, `BigInt()`/`Number()`, `toString(radix)`, all operators/compound/update, string concatenation, JSON R-12, catchable R-05/R-06/R-07/R-10/R-12/R-14 and compile rejects; limb-cost metering.
- **F-15c:** independent Python-integer oracle, 8 conformance vectors (119 Rust differential trace calls) + 9 reject cases, gate `F15 BIGINT PASS`, new 2.0.0 `images/js-v1-bigint/` image (`image_id=d35b89af…a75b`, real-runtime `om run` twice identical, `steps_used=1006`, output `true`), registry dispatch test, refreshed V-01/V-05b evidence, evidence note `spec/notes/f15-bigint.md`; v1 corpus 102/102; V-05 mandatory 10/10; no A=26/A=28 proofs; no wire/version changes.
