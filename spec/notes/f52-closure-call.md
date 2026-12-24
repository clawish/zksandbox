# F-52 — real-image closure invocation returns 0 (2026-12-25)

**Status:** DONE. Correctness fix in the real runtime-ABI RISC-V code emitter
(`compiler/crates/zkvm-bridge/src/generic.rs`); no proof/receipt/wire/image
format change, no pinned image/vk re-pin.

## Reproduction (real v1 and gc ELFs)

Restored `vectors/extensions/gc/gc-records-closures/script.js`:

```js
let base = 10;
let add = function(x) { return base + x; };
let rec = { a: add(5), b: "hello".toUpperCase() };
let s = "  hi  ".trim() + "|" + "ab".repeat(2);
let out = String(rec.a) + "|" + rec.b + "|" + s;
__call("output.write", [out]);
```

Built script-specific real images with `ZKVM_SCRIPT=... bash images/js-v1/build.sh`
and `images/js-v1-gc/build.sh`, then executed via
`engine/target/release/zks run --elf <runtime.elf> --input <region.bin> --hash sha384
--ram-log-words 24 --input-log-words 18 --output-log-words 8` (region's final
8 bytes set to `run_memory_limit = 67108864`).

Before the fix, both v1 and gc ELFs returned:

```text
exit_code: 0
output_len: 26
output: 00000000000000025b5d302e7c48454c4c4f7c68697c61626162
```

Attested output = outbound `[]` (2 B) + result `0.|HELLO|hi|abab`
(expected `15|HELLO|hi|abab`, hash `b600ab1d…d3bf3ebad3c31f3dd8441a1cd40d061`).
F-16f had masked this by changing `a: add(5)` to `a: 15`.

Isolation on real v1 ELFs showed the break is **not** in AOT closure dispatch,
`call_indirect`, env slot layout, or return type:

| Script | Before | Expected |
|---|---|---|
| `__call(..., [String(10 + 5)])` (top level, no call) | `15` | `15` |
| `function f() { return 15; } ... String(f())` | `0` | `15` |
| `function f(x) { return x + 1; } ... String(f(5))` | `1` (= `0 + 1`) | `6` |
| `function add(x, base) { return base + x; } ... String(add(5, 10))` | `0` | `15` |
| `let add = function(x) { return x + 1; }; ... String(add(5))` | `1` | `6` |
| `let base = 10; let add = function(x) { return base + x; }; ... String(add(5))` | `0` | `15` |

## Root cause

In `zkvm-bridge`'s generic WASM→RV64IM code emitter (`0x10` call case in
`compiler/crates/zkvm-bridge/src/generic.rs`), runtime-ABI images wrap every
local function call with Rust `extern "C"` helpers:

```text
  ld a0, ...            # wasm args loaded into caller-saved a0..a7
  call zkrt_enter_call  # Rust helper -> clobbers a0..a7 with 0/return value
  ...
1:
  call zf_f0            # user function / closure body receives zeros
  call zkrt_leave_call  # Rust void helper -> clobbers a0
  sd a0, ...            # wasm result stored from clobbered a0 -> 0
```

Both `zkrt_enter_call` (`images/js-v1/runtime-abi/src/lib.rs` and the extension
/gc ABI staticlibs) and `zkrt_leave_call` are compiled Rust functions and may
freely clobber caller-saved registers per the RISC-V psABI. The generated code
assumed `a0..a7` survived `enter_call` and `a0` survived `leave_call`, so every
runtime-ABI local function call — not only closures — lost its arguments and
returned 0. This affected both v1 (no GC) and gc real ELFs, not just the gc
profile.

## Fix

Emit wasm argument loads (`a0..a7`) **after** `call zkrt_enter_call`, and store
the `a0` result **before** `call zkrt_leave_call`. Non-runtime-ABI emission
(`vector-adapter.mjs` / Node WebAssembly mirror) and all proof/wire/receipt
formats are unchanged.

Regression coverage:

- `compiler/crates/zkvm-bridge/tests/full.rs::runtime_abi_call_preserves_arguments_and_result_across_enter_leave_call`
  asserts the emitted ordering for an f64-argument/result runtime-ABI call.
- `compiler/tools/f16-gc-gate.mjs` restores `gc-records-closures` (`a: add(5)`)
  and checks real gc + real v1 ELF output against the oracle, plus a new
  `real_v1_closure=1` check that builds and executes the v1 corpus vector
  `vectors/control/control-closures-loop` (captured loop variable + closure call)
  as a real v1 ELF against `expected_output_hash`.

Other closure coverage was only via the wasm mirror/interpreter path:
`vector-adapter.mjs` lowers without `ZKVM_RUNTIME_ABI` (no `zkrt_enter_call` /
`zkrt_leave_call`), and `compiler/crates/zkvm-subset/tests/lowering.rs` checks
lowered wasm structure. Both `control-closures-loop` and `gc-records-closures`
are now additionally verified through real ELFs.

## After fix (real v1 and gc ELFs)

```text
exit_code: 0
output_len: 26
output: 00000000000000025b5d31357c48454c4c4f7c68697c61626162
```

Attested result = `15|HELLO|hi|abab`, matching `b600ab1d2c96ba7739e5f27e5a4320fae15c5025c4372d5b51dd24fdd7e572e89d3bf3ebad3c31f3dd8441a1cd40d061`.
`control-closures-loop` real v1 ELF = `012`, matching
`78c72e1c55ac8756567e3ab3d2f9d188c7de1e39d95228c60ff52ad3d253a3a358fbaa40dbd51e91b6fff7e0ca732dca`.

## Image / vk pins (explicit check, no re-pin)

The fix only alters emission of local `call` instructions. Pinned default
scripts (`images/js-v1` hello, `images/js-v1-gc` default, and extension default
scripts) declare no user functions/callbacks, so their emitted ELFs are
unchanged. Rebuilt from this tree and compared byte-for-byte:

- `images/js-v1/build/runtime.elf` sha256 `f9d799a13586d3e6d0c1a668d8210eab052895c5bf878a86f1bd1a1fbc1517cc` — **identical**
  `image_id 4004b3f91976d2473becfd12f524abe1610e878697751755c46af37572e0c361a5869491fe6693c90c6551a4d6b9e28a`,
  `vk` sha384 `f524985bcd249ed5306b71b7924cbc91bcdbc2c1bade6b867ab5e890de2547756edacb76f7d0162d7131d686bcf66776`.
- `images/js-v1-gc/build/runtime.elf` sha256 `2af3f4c7e6262f613e73fa170c36f8c20b954fd77ee9c4e17fa4baafcac0ebf8` — **identical**
  `image_id 7b8cd9fa1adf4dbbd04c47638e9b56d35b3b8bf4ccfc3143aefb07025ceda07823db86aebaedef02ddd598be66f84e08`,
  `vk` sha384 `8cce12adcaa62aa2cc6bc588188205bf562fe91eb89bd5103b99a4c4dde82087fb4842e44e271a319952279214ef41c7`.

No silent or explicit re-pin of pinned images/vk/verifier.wasm.

## Gates

- `cargo test --offline -p zkvm-bridge`: **25 passed / 0 failed** (new
  runtime-ABI call-order regression included).
- `node compiler/tools/f16-gc-gate.mjs`: `F16 GC PASS: conformance=5 ref_identity=4 pressure=1 reject=3 activation=ok runtime_gc=ok real_v1_closure=1 v1_corpus=unchanged`.
- `node compiler/tools/vector-runner.mjs`: `PASS (102/102)`.
- `node compiler/tools/v05-release-gate.mjs`: `PASS (mandatory 10/10; gated/pending 2 not counted)`,
  deterministic `verifier.wasm` sha256 `3e1f19c39e9ac46a062717cf55c58edb242bca53670e86077a32f18b0ebb54a3` unchanged.
