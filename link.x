/* Linker script for a program in the H618's SRAM A1, loaded over FEL.
 *
 * SRAM A1 runs from 0x20000 to 0x53c00 (207 KiB). While the boot ROM's FEL
 * code is running it uses 0x21000-0x22000 and 0x52a00-0x53c00 (sunxi-tools'
 * soc_info.c), so the program is written above the first and its stack ends
 * below the second. Once sunxi-run starts the program, FEL is gone and the
 * whole SRAM is the program's. */

ENTRY(_start)

PROVIDE(__load_address = 0x28000);

/* The stack grows down from just below FEL's buffers at 0x52a00. */
__stack_top = 0x52000;

/* One segment, and no FILEHDR or PHDRS in it: left to itself, lld loads the
 * ELF headers in a segment of their own at the 64 KiB page below
 * __load_address (0x20000), which FEL cannot be asked to write. */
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

ASSERT(__bss_end <= __stack_top - 0x4000, "program and 16 KiB of stack do not fit in SRAM A1");
