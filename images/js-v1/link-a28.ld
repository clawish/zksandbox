/* Local A=28 link layout: keep the executable segment just below RAM_BASE so
 * the backend guest's pc-relative la (__stack_top/__input_base/__output_base
 * near 0xFFFFC000, RAM_BASE 0x80000000) is within the +/-2 GiB auipc range,
 * while code remains outside the 2 GiB RAM window [0x80000000,0x100000000). */
ENTRY(_start)
CODE_BASE = 0x7FFFC900;
RAM_BASE  = 0x80000000;
PHDRS {
  text PT_LOAD FLAGS(5);
  data PT_LOAD FLAGS(6);
}
SECTIONS {
  . = CODE_BASE;
  .text : { KEEP(*(.text.init)) *(.text .text.*) } :text
  . = RAM_BASE;
  .rodata : ALIGN(8) { *(.rodata .rodata.* .srodata .srodata.*) } :data
  .data   : ALIGN(8) { *(.data .data.* .sdata .sdata.*) } :data
  .bss    : ALIGN(8) { __bss_start = .; *(.sbss .sbss.* .bss .bss.* COMMON) . = ALIGN(8); __bss_end = .; } :data
  __heap_start = .;
  __heap_end = __stack_top - __stack_size;
  /DISCARD/ : { *(.comment) *(.eh_frame*) *(.riscv.attributes) *(.note*) }
}
