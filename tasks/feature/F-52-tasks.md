# F-52 — real-image closure invocation returns 0 (correctness bug)

**Status:** DONE 2026-12-25 (found during F-16f real-ELF gate, 2026-12-24).
**Type:** runtime-ABI compiler/codegen bug; no wire/receipt/image format change.
Report `spec/notes/f52-closure-call.md`.

## Problem

When F-16f switched `gc-records-closures` to execute the **real v1 and gc ELF**
(via images build + `zks run --elf`), the script that calls a captured closure:

```js
let base = 10;
let add = function(x) { return base + x; };
let rec = { a: add(5), b: "hello".toUpperCase() };
```

produced `0.` (instead of `15|HELLO|...`). F-16f worked around this by editing
the vector script to `a: 15` (avoiding the closure call). That masks a real
runtime/closure-invocation bug in real images; the vector must be restored and
the bug fixed.

## Job

- Reproduce on the real v1 image ELF (`zks run --elf`) and gc image ELF:
  closure assigned to local, called with argument, reading captured `base`
  variable; record exact output/exit/where it breaks (lowerer AOT closure call
  / runtime `call_indirect`/closure env slot / argument passing / return).
- Determine whether this is v1-only or gc-relevant, and whether other closure
  vectors/tests were only passing via wasm mirror/interpreter path.
- Fix in the real path (lowering/runtime), keeping proof/wire/receipt formats
  unchanged; add a proper v1 vector for closure capture/call so it is covered in
  the real-image gate/regression corpus (JS-B/annex behavior per spec).
- Restore `vectors/extensions/gc/gc-records-closures/script.js` to `add(5)`
  (oracle `15|HELLO|hi|abab`) once fixed; update case hash if needed.
- Keep `v1` ELF/vk/image_id unchanged if the fix is runtime-side? If it changes
  runtime code, expect a new v1 image id/vk/evidence — report and update pins
  explicitly (this is a real correctness fix, not silent re-pin).

## Acceptance

Real-ELF closure-call script outputs the correct value on both v1 and gc
images; `gc-records-closures` restored and gc gate PASS; vector runner 102/102
(or updated count if new vector), V-05 gate, verifier wasm unchanged; note in
`spec/notes/`.

## Close evidence (2026-12-25)

- Root cause: `zkvm-bridge` `generic.rs` `0x10` call emission loaded `a0..a7`
  before `zkrt_enter_call` and stored `a0` after `zkrt_leave_call`; both Rust
  `extern "C"` helpers clobber caller-saved registers. Not a closure-env or
  `call_indirect` bug; affected all runtime-ABI local function calls on v1+gc.
- Fix: load args after `enter_call`, store result before `leave_call`; added
  `zkvm-bridge` codegen-order regression + real v1 ELF closure regression in
  `f16-gc-gate.mjs` (`real_v1_closure=1`, `control-closures-loop`).
- Before/after real v1+gc ELF result: `0.|HELLO|hi|abab` → `15|HELLO|hi|abab`
  (hash `b600ab1d…`); `gc-records-closures` restored to `a: add(5)`.
- Pinned images/vk unchanged (default scripts have no local calls; rebuilt v1
  and gc ELFs byte-identical): v1 `4004b3f9…` / vk `f524985b…`, gc
  `7b8cd9fa…` / vk `8cce12ad…`.
- Gates: `cargo test --offline -p zkvm-bridge` 25/25; `f16-gc-gate.mjs`
  `F16 GC PASS: conformance=5 ref_identity=4 pressure=1 reject=3 activation=ok runtime_gc=ok real_v1_closure=1 v1_corpus=unchanged`;
  vector-runner 102/102; V-05 mandatory 10/10; `verifier.wasm` sha256
  `3e1f19c3…` unchanged.
