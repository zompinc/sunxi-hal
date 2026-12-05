/* Linker script for a program in the H618's SRAM A1, loaded over FEL.
 *
 * SRAM A1 runs from 0x20000 to 0x53c00 (207 KiB). While the boot ROM's FEL
 * code is running it uses 0x21000-0x22000 and 0x52a00-0x53c00 (sunxi-tools'
 * soc_info.c), so the program is written above the first and its stack ends
 * below the second. Once sunxi-run starts the program, FEL is gone and the
 * whole SRAM is the program's. */

__load_address = 0x28000;

/* The stack grows down from just below FEL's buffers at 0x52a00. */
__stack_top = 0x52000;

INCLUDE sections.x
