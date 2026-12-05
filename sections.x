/* The layout every program shares, included by link.x (SRAM A1) and
 * link-dram.x (DRAM). They define __load_address, where the program starts,
 * and __stack_top, where its stack grows down from. */

ENTRY(_start)

/* One segment, and no FILEHDR or PHDRS in it: left to itself, lld loads the
 * ELF headers in a segment of their own at the 64 KiB page below
 * __load_address (0x20000 for SRAM A1), which FEL cannot be asked to write. */
PHDRS
{
  image PT_LOAD;
}

SECTIONS
{
  . = __load_address;

  .text : {
    KEEP(*(.text._start))
    *(.text .text.*)
  } :image

  .rodata : ALIGN(8) {
    *(.rodata .rodata.*)
  } :image

  .data : ALIGN(8) {
    *(.data .data.*)
  } :image

  .bss (NOLOAD) : ALIGN(16) {
    __bss_start = .;
    *(.bss .bss.*)
    *(COMMON)
    . = ALIGN(16);
    __bss_end = .;
  }

  /DISCARD/ : {
    *(.comment)
    *(.ARM.exidx .ARM.exidx.*)
  }
}

ASSERT(__bss_end <= __stack_top - 0x4000, "the program and 16 KiB of stack do not fit below __stack_top");
