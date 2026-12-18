ENTRY(_start)
MEMORY {
  CODE (rx) : ORIGIN = 0x10000000, LENGTH = 0x100000
  RAM  (rw) : ORIGIN = 0x80000000, LENGTH = 0x3000
}
SECTIONS {
  .text : { *(.text*) } > CODE
  .rodata : { *(.rodata*) } > RAM
  .data : { *(.data*) } > RAM
  .bss : { *(.bss*) *(COMMON) } > RAM
  __stack_top = 0x80002F00;
}
