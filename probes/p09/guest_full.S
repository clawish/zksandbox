/* P-09 direct one-row multiply probe guest: executes all five RV64M
 * multiply instructions and returns a checksum of their results as a0. */
.section .text
.globl guest_main
guest_main:
  li t0, 0x0123456789abcdef
  li t1, 0xfedcba9876543210
  mul    t2, t0, t1
  mulw   t3, t0, t1
  mulhu  t4, t0, t1
  mulhsu t5, t0, t1
  mulh   t6, t0, t1
  xor t2, t2, t3
  xor t2, t2, t4
  xor t2, t2, t5
  xor t2, t2, t6
  mv a0, t2
  ret
