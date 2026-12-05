/* Linker script for a program in DRAM, which U-Boot's SPL sets up first:
 * sunxi-run runs SPL over FEL when a program starts at 0x40000000.
 *
 * The program and its stack get the first 16 MiB of DRAM; the rest is free
 * for the program to use. */

__load_address = 0x40000000;
__stack_top = 0x41000000;

INCLUDE sections.x
