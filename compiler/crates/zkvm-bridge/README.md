# zkvm-bridge (F-04.1 / F-04.2)

`mapping.toml` is the data table of WASM→RV64IM mappings; `check_totality()`
validates its exact op set, instruction shapes, and i32 width law.

## Emitters

- `emit_i32_module` keeps the original straight-line i32 fast path for the F-04.2a
  fixture, and falls back to the generic MVP+memory64 emitter (`src/generic.rs`)
  for control flow, globals, memory64 ops, i64/f32/f64, conversions, etc.

## Register / memory convention (v1)

- Scratch: `t0–t6`, `a0–a7`; return value in `a0`; parameters in `a0..`.
- Frame: locals are 8-byte slots at `0(sp)`, operand stack slots follow, `ra`
  above them. All operand slots are 8 bytes; i32 values are canonical
  sign-extended 32-bit values, f32 values live in the low 32 bits.
- Linear memory: guest address `a` maps to `0x8000_0000 + a` (memory64,
  64 KiB pages). Global memory page count lives at `zf_mem_pages`.
  Out-of-bounds accesses trap. `memory.grow` beyond the arena ceiling traps
  `MEMORY_LIMIT` (code 5). Wasm alignment immediates are hints (validated by
  stage 3, not traps at runtime).
- Mutable globals live in `.data` at `zf_globals`.
- Integer mul/div/rem emit RV64M instructions (`mul/mulw`, `div/divw/divu/divuw`,
  `rem/remw/remu/remuw`) with the existing 32-bit canonical masking/sign-extension
  rules and explicit traps for divide-by-zero and signed `INT_MIN / -1` overflow;
  retired c6 ECALL precompile selectors are not emitted. Float arithmetic/
  comparison/conversion calls `wasm_softfloat_<op>`, `wasm_fcmp_<op>`,
  `wasm_conv_<op>`; bitwise helpers call `wasm_bit_<op>`. NaN constants are
  canonicalized at emit time.
- Artifact-read-once invariant: emitted script code performs no input-region
  reads; the runtime reads the artifact once at step 0.

## Trap ABI v1

`wasm_trap` is called with the reason code in `a0`:
`0 unreachable`, `1 divide-by-zero`, `2 integer overflow`, `3 memory OOB`,
`4 invalid conversion`, `5 memory limit`, `6 call depth`, `7 indirect call`.

## Slot-call ABI v1

Args in `a0/a1`, result in `a0`; call `wasm_slot_v1_<slot>` (see
`emit_slot_call_v1`). No host-supplied fallback exists.
