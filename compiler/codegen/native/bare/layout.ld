OUTPUT_FORMAT(elf64-x86-64)
ENTRY(_start)
PHDRS {
  code PT_LOAD FLAGS(5);
  state PT_LOAD FLAGS(6);
}
SECTIONS {
  . = 0x100000;
  .text : { KEEP(*(.text.start)) *(.text .text.*) *(.rodata .rodata.*) } :code
  ASSERT(SIZEOF(.text) <= 0x100000, "code too large")
  . = 0x200000;
  .data : { *(.data .data.*) } :state
  .bss (NOLOAD) : {
    *(.bss .bss.*)
    . = ALIGN(4096);
    idt = .; . += 4096;
    stack_bottom = .; . += 65536; stack_top = .;
    arena = .; . += arena_bytes; arena_end = .;
  } :state
  ASSERT((stack_top & 15) == 0, "stack alignment")
  ASSERT(arena_end <= 0x4300000, "state too large")
  /DISCARD/ : { *(.note.GNU-stack) *(.comment) }
}
