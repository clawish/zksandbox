/* F-12 RV64I runtime ABI trampolines: bridge softfloat/conversion dotted
 * symbols routed to the linked zkvm-runtime ABI staticlib. */
.text
.globl wasm_softfloat_f64.abs
wasm_softfloat_f64.abs:
  j zkrt_f64_abs
.globl wasm_softfloat_f64.neg
wasm_softfloat_f64.neg:
  j zkrt_f64_neg
.globl wasm_softfloat_f64.ceil
wasm_softfloat_f64.ceil:
  j zkrt_f64_ceil
.globl wasm_softfloat_f64.floor
wasm_softfloat_f64.floor:
  j zkrt_f64_floor
.globl wasm_softfloat_f64.trunc
wasm_softfloat_f64.trunc:
  j zkrt_f64_trunc
.globl wasm_softfloat_f64.nearest
wasm_softfloat_f64.nearest:
  j zkrt_f64_nearest
.globl wasm_softfloat_f64.min
wasm_softfloat_f64.min:
  j zkrt_f64_min
.globl wasm_softfloat_f64.max
wasm_softfloat_f64.max:
  j zkrt_f64_max
.globl wasm_softfloat_f64.copysign
wasm_softfloat_f64.copysign:
  j zkrt_f64_copysign
.globl wasm_conv_i32.trunc_f64_s
wasm_conv_i32.trunc_f64_s:
  j zkrt_i32_trunc_f64_s
.globl wasm_conv_i32.trunc_f64_u
wasm_conv_i32.trunc_f64_u:
  j zkrt_i32_trunc_f64_u
.globl wasm_conv_i64.trunc_f64_s
wasm_conv_i64.trunc_f64_s:
  j zkrt_i64_trunc_f64_s
.globl wasm_conv_i64.trunc_f64_u
wasm_conv_i64.trunc_f64_u:
  j zkrt_i64_trunc_f64_u
.globl wasm_conv_f64.convert_i32_s
wasm_conv_f64.convert_i32_s:
  j zkrt_f64_convert_i32_s
.globl wasm_conv_f64.convert_i32_u
wasm_conv_f64.convert_i32_u:
  j zkrt_f64_convert_i32_u
.globl wasm_conv_f64.convert_i64_s
wasm_conv_f64.convert_i64_s:
  j zkrt_i64_trunc_f64_s
.globl wasm_conv_f64.convert_i64_u
wasm_conv_f64.convert_i64_u:
  j zkrt_f64_convert_i64_u
