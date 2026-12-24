# F-16f — retire JS GC host mirror into test support (or replace with RawGc)

**Status:** OPEN (owner 2026-12-24): the JS host GC mirror in
`compiler/tools/f16-gc-gate.mjs` is a test-only convenience, not production;
move it to clearly-named test support and/or replace it with the real Rust
`RawGc` path so there is no duplicate collector logic. **Type:** test tooling
cleanup; no production runtime/image change.

## Context

`f16-gc-gate.mjs` contains `makeJsGc(...)`, a JS reimplementation of the raw
mark-sweep collector used to run lowered gc WASM vectors in Node without
linking `zkvm-gc-abi`/the real gc ELF. Production is `zkvm-gc::RawGc` only.
Keeping a hand-written replica risks drift and is confusing next to the real
implementation.

## Required (pick the clean path; owner prefers test placement)

1. **Minimum:** extract `makeJsGc` out of the gate into a clearly test-only
   module under `compiler/tools/test-support/` (e.g. `js-gc-mirror.mjs`, with a
   top-of-file TEST-ONLY warning), import it from `f16-gc-gate.mjs`, and keep
   the gate's gc conformance coverage unchanged.
2. **Preferred (if feasible in this slice):** remove the JS mirror and run the
   gc conformance vectors through the **real `RawGc` path** — either the built
   gc ELF via `zks run --elf` or a wasm/native test harness linked against
   `zkvm-gc` — accepting a slower gate; keep no-GC reference identity,
   determinism and `require_collections` checks.
3. Do not change production collector, lowerer, image bytes, or gates'
   semantics; `verifier.wasm` untouched. If replacing with real RawGc changes
   gate runtime significantly, note the new timing.

## Acceptance

Mirror is either gone (real RawGc path) or isolated in test-support with no
logic in the gate; gc gate PASS (`conformance=5 ref_identity=4 pressure=1
reject=3 activation=ok runtime_gc=ok v1_corpus=unchanged`), zkvm-gc tests,
vector runner 102/102 and V-05 gate stay green; docs/notes updated.
