/* A=24 production link layout (0.1.x default): standard backend guest layout
 * (CODE_BASE=0x10000000, RAM_BASE=0x80000000) addressable with pc-relative
 * auipc at A=24. Runtime C data/rodata/bss live above the bridge linear-memory
 * arena (mem_min=32 pages) and below the stack/IO window (I=18: stack_top 0x87C00000, output 0x87E00000); runtime data sits at 0x87900000 below the 64 KiB stack (0x87B00000..0x87C00000) and above the Rust heap (0x87000000..0x87800000). */
ENTRY(_start)
CODE_BASE = 0x10000000;
RAM_BASE  = 0x80000000;
RUNTIME_DATA_BASE = 0x87900000;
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
