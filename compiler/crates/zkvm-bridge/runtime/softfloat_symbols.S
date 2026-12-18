/* Exact dotted symbol trampolines expected by zkvm-bridge generic.rs. */
.text
.globl wasm_softfloat_f64.add
.type wasm_softfloat_f64.add, @function
wasm_softfloat_f64.add:
  j sf_f64_add
.size wasm_softfloat_f64.add, .-wasm_softfloat_f64.add
.globl wasm_softfloat_f64.sub
.type wasm_softfloat_f64.sub, @function
wasm_softfloat_f64.sub:
  j sf_f64_sub
.size wasm_softfloat_f64.sub, .-wasm_softfloat_f64.sub
.globl wasm_softfloat_f64.mul
.type wasm_softfloat_f64.mul, @function
wasm_softfloat_f64.mul:
  j sf_f64_mul
.size wasm_softfloat_f64.mul, .-wasm_softfloat_f64.mul
.globl wasm_softfloat_f64.div
.type wasm_softfloat_f64.div, @function
wasm_softfloat_f64.div:
  j sf_f64_div
.size wasm_softfloat_f64.div, .-wasm_softfloat_f64.div
.globl wasm_softfloat_f64.sqrt
.type wasm_softfloat_f64.sqrt, @function
wasm_softfloat_f64.sqrt:
  j sf_f64_sqrt
.size wasm_softfloat_f64.sqrt, .-wasm_softfloat_f64.sqrt
.globl wasm_fcmp_f64.eq
.type wasm_fcmp_f64.eq, @function
wasm_fcmp_f64.eq:
  j sf_fcmp_eq
.size wasm_fcmp_f64.eq, .-wasm_fcmp_f64.eq
.globl wasm_fcmp_f64.ne
.type wasm_fcmp_f64.ne, @function
wasm_fcmp_f64.ne:
  j sf_fcmp_ne
.size wasm_fcmp_f64.ne, .-wasm_fcmp_f64.ne
.globl wasm_fcmp_f64.lt
.type wasm_fcmp_f64.lt, @function
wasm_fcmp_f64.lt:
  j sf_fcmp_lt
.size wasm_fcmp_f64.lt, .-wasm_fcmp_f64.lt
.globl wasm_fcmp_f64.gt
.type wasm_fcmp_f64.gt, @function
wasm_fcmp_f64.gt:
  j sf_fcmp_gt
.size wasm_fcmp_f64.gt, .-wasm_fcmp_f64.gt
.globl wasm_fcmp_f64.le
.type wasm_fcmp_f64.le, @function
wasm_fcmp_f64.le:
  j sf_fcmp_le
.size wasm_fcmp_f64.le, .-wasm_fcmp_f64.le
.globl wasm_fcmp_f64.ge
.type wasm_fcmp_f64.ge, @function
wasm_fcmp_f64.ge:
  j sf_fcmp_ge
.size wasm_fcmp_f64.ge, .-wasm_fcmp_f64.ge
