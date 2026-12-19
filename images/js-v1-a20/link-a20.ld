/* A=20 integration link layout: standard backend guest layout (CODE_BASE=0x10000000,
 * RAM_BASE=0x80000000) is addressable with pc-relative auipc at A=20. */
ENTRY(_start)
CODE_BASE = 0x10000000;
RAM_BASE  = 0x80000000;
/* Runtime C data/rodata/bss live above the bridge linear-memory arena
 * (mem_min=32 pages = 0x80000000..0x80200000) and below the stack/IO window. */
RUNTIME_DATA_BASE = 0x807C0000;
PHDRS {
  text PT_LOAD FLAGS(5);
  data PT_LOAD FLAGS(6);
}
SECTIONS {
  . = CODE_BASE;
  .text : { KEEP(*(.text.init)) *(.text .text.*) } :text
  . = RUNTIME_DATA_BASE;
  .rodata : ALIGN(8) { *(.rodata .rodata.* .srodata .srodata.*) } :data
  .data   : ALIGN(8) { *(.data .data.* .sdata .sdata.*) } :data
  .bss    : ALIGN(8) { __bss_start = .; *(.sbss .sbss.* .bss .bss.* COMMON) . = ALIGN(8); __bss_end = .; } :data
  __heap_start = .;
  __heap_end = __stack_top - __stack_size;
  /DISCARD/ : { *(.comment) *(.eh_frame*) *(.riscv.attributes) *(.note*) }
}
