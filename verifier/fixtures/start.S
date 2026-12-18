.section .text
.globl _start
_start:
  la sp, __stack_top
  call guest_main
  li a7, 0
  ecall
