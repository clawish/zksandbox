# F-52 — real-image closure invocation returns 0 (correctness bug)

**Status:** OPEN (found during F-16f real-ELF gate, 2026-12-24). **Type:** runtime/
compiler bug; no wire/receipt change intended.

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
