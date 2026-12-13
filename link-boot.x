/* Linker script for boot-select, which U-Boot's SPL loads from the SPI
 * flash and which then loads a program slot into DRAM below it
 * (sunxi_flash::LOAD_RANGE): it runs from the top 16 MiB of the smallest
 * board's 1 GiB, out of the way. */

__load_address = 0x7F000000;
__stack_top = 0x7F800000;

INCLUDE sections.x
