# F-16f — retire JS GC host mirror into test support (or replace with RawGc)

**Status:** OPEN (owner 2026-12-24): **use the real `RawGc` path and delete the
JS host GC mirror** — it is a test-only duplicate; a few seconds slower is fine
for a real test and no second copy to maintain. (No test-support extraction
needed if the mirror is gone.) **Type:** test tooling
cleanup; no production runtime/image change.

## Context

`f16-gc-gate.mjs` contains `makeJsGc(...)`, a JS reimplementation of the raw
mark-sweep collector used to run lowered gc WASM vectors in Node without
linking `zkvm-gc-abi`/the real gc ELF. Production is `zkvm-gc::RawGc` only.
Keeping a hand-written replica risks drift and is confusing next to the real
implementation.

## Required (owner ruling 2026-12-24: real RawGc only)

1. **Remove `makeJsGc`** from `f16-gc-gate.mjs` entirely — no JS collector copy
   remains in the repo.
2. **Run the gc conformance/pressure/reject vectors through the real `RawGc`
   path**: build the gc ELF/image from the lowered vector script (gc-abi
   staticlib + bridge, as `images/js-v1-gc/build.sh` does) and execute it via
   `zks run --elf` (or an equivalent harness that actually links `zkvm-gc`),
   keeping: output hash vs oracle, no-GC reference identity, repeated-run
   determinism, `require_collections`/collection evidence, and reject/activation
   checks.
3. Accept the slower gate (a few seconds to ~a minute per vector is fine);
   keep the cargo `zkvm-gc` unit tests. No production collector/lowerer/image
   change; `verifier.wasm` untouched; if real-ELF gate runtime is materially
   slower, record the timing in the note.

## Acceptance

Mirror is either gone (real RawGc path) or isolated in test-support with no
logic in the gate; gc gate PASS (`conformance=5 ref_identity=4 pressure=1
reject=3 activation=ok runtime_gc=ok v1_corpus=unchanged`), zkvm-gc tests,
vector runner 102/102 and V-05 gate stay green; docs/notes updated.
