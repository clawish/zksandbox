/* P-09 direct one-row M probe guest: executes direct mul + mulw and
 * returns exit code 7 iff both match expected RV64M results. */
.section .text
.globl guest_main
guest_main:
  li t0, 0x0123456789abcdef
  li t1, 0xfedcba9876543210
  mul t2, t0, t1
  li t3, 0x2236d88fe5618cf0
  bne t2, t3, 1f
  mulw t4, t0, t1
  li t5, 0xffffffffe5618cf0
  bne t4, t5, 1f
  li a0, 7
  ret
1:
  li a0, 1
  ret
