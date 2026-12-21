/* F-33b production js-v1 RV64IM runtime ABI trampolines: bridge softfloat/
 * conversion dotted symbols routed to the linked zkvm-runtime ABI staticlib.
 * `tail` keeps the jump range-safe for large lowered scripts. */
.text
.globl wasm_softfloat_f64.abs
wasm_softfloat_f64.abs:
  tail zkrt_f64_abs
.globl wasm_softfloat_f64.neg
wasm_softfloat_f64.neg:
  tail zkrt_f64_neg
.globl wasm_softfloat_f64.ceil
wasm_softfloat_f64.ceil:
  tail zkrt_f64_ceil
.globl wasm_softfloat_f64.floor
wasm_softfloat_f64.floor:
  tail zkrt_f64_floor
.globl wasm_softfloat_f64.trunc
wasm_softfloat_f64.trunc:
  tail zkrt_f64_trunc
.globl wasm_softfloat_f64.nearest
wasm_softfloat_f64.nearest:
  tail zkrt_f64_nearest
.globl wasm_softfloat_f64.min
wasm_softfloat_f64.min:
  tail zkrt_f64_min
.globl wasm_softfloat_f64.max
wasm_softfloat_f64.max:
  tail zkrt_f64_max
.globl wasm_softfloat_f64.copysign
wasm_softfloat_f64.copysign:
  tail zkrt_f64_copysign
.globl wasm_conv_i32.trunc_f64_s
wasm_conv_i32.trunc_f64_s:
  tail zkrt_i32_trunc_f64_s
.globl wasm_conv_i32.trunc_f64_u
wasm_conv_i32.trunc_f64_u:
  tail zkrt_i32_trunc_f64_u
.globl wasm_conv_i64.trunc_f64_s
wasm_conv_i64.trunc_f64_s:
  tail zkrt_i64_trunc_f64_s
.globl wasm_conv_i64.trunc_f64_u
wasm_conv_i64.trunc_f64_u:
  tail zkrt_i64_trunc_f64_u
.globl wasm_conv_f64.convert_i32_s
wasm_conv_f64.convert_i32_s:
  tail zkrt_f64_convert_i32_s
.globl wasm_conv_f64.convert_i32_u
wasm_conv_f64.convert_i32_u:
  tail zkrt_f64_convert_i32_u
.globl wasm_conv_f64.convert_i64_s
wasm_conv_f64.convert_i64_s:
  tail zkrt_i64_trunc_f64_s
.globl wasm_conv_f64.convert_i64_u
wasm_conv_f64.convert_i64_u:
  tail zkrt_f64_convert_i64_u
