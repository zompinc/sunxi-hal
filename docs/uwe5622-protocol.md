# UWE5622 host protocol over SDIO

Written from Unisoc's GPL-2.0 Linux driver as a description of the hardware protocol; contains no driver code. It states facts (addresses, values, bit meanings, byte layouts, sequences and timings) so that a host driver can be written from this page alone. Where a fact is inferred rather than stated by the source, or where the source is ambiguous, it is marked **unverified** with the reason.

## Provenance

Unless the second table says otherwise, files are from the Orange Pi kernel tree, branch `orange-pi-6.1-sun50iw9`, commit `71144529b0334d1488624c41d0d3ba0cb03dd4c1`. Paths are below `drivers/net/wireless/uwe5622/`. Function names are given only to say where a fact came from.

| File                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                 | What it contributed                                                                              |
| ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | ------------------------------------------------------------------------------------------------ |
| [unisocwcn/platform/wcn_boot.c](https://github.com/orangepi-xunlong/linux-orangepi/blob/71144529b0334d1488624c41d0d3ba0cb03dd4c1/drivers/net/wireless/uwe5622/unisocwcn/platform/wcn_boot.c)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                         | Sync block layout, config word, boot handshake, bind verify, firmware image format, chip ID read |
| [unisocwcn/include/uwe562x_glb.h](https://github.com/orangepi-xunlong/linux-orangepi/blob/71144529b0334d1488624c41d0d3ba0cb03dd4c1/drivers/net/wireless/uwe5622/unisocwcn/include/uwe562x_glb.h)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     | Chip addresses, sync states, sleep registers (the header used by the Allwinner build)            |
| [unisocwcn/include/uwe5622_glb.h](https://github.com/orangepi-xunlong/linux-orangepi/blob/71144529b0334d1488624c41d0d3ba0cb03dd4c1/drivers/net/wireless/uwe5622/unisocwcn/include/uwe5622_glb.h)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     | UWE5622-specific overrides (sleep status values, sizes)                                          |
| [unisocwcn/include/wcn_bus.h](https://github.com/orangepi-xunlong/linux-orangepi/blob/71144529b0334d1488624c41d0d3ba0cb03dd4c1/drivers/net/wireless/uwe5622/unisocwcn/include/wcn_bus.h)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             | Packet header bit layout, vendor IDs                                                             |
| [unisocwcn/sdio/sdiohal.h](https://github.com/orangepi-xunlong/linux-orangepi/blob/71144529b0334d1488624c41d0d3ba0cb03dd4c1/drivers/net/wireless/uwe5622/unisocwcn/sdio/sdiohal.h)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                   | SDIO addresses, function 0 vendor registers, block and packet sizes                              |
| [unisocwcn/sdio/sdiohal_main.c](https://github.com/orangepi-xunlong/linux-orangepi/blob/71144529b0334d1488624c41d0d3ba0cb03dd4c1/drivers/net/wireless/uwe5622/unisocwcn/sdio/sdiohal_main.c)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                         | Direct window access, FIFO transfers, CMD53 argument, interrupts, abort                          |
| [unisocwcn/sdio/sdiohal_common.c](https://github.com/orangepi-xunlong/linux-orangepi/blob/71144529b0334d1488624c41d0d3ba0cb03dd4c1/drivers/net/wireless/uwe5622/unisocwcn/sdio/sdiohal_common.c)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     | Channel to header mapping, end-of-frame marker, TX packing                                       |
| [unisocwcn/sdio/sdiohal_tx.c](https://github.com/orangepi-xunlong/linux-orangepi/blob/71144529b0334d1488624c41d0d3ba0cb03dd4c1/drivers/net/wireless/uwe5622/unisocwcn/sdio/sdiohal_tx.c)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             | TX aggregation and padding                                                                       |
| [unisocwcn/sdio/sdiohal_rx.c](https://github.com/orangepi-xunlong/linux-orangepi/blob/71144529b0334d1488624c41d0d3ba0cb03dd4c1/drivers/net/wireless/uwe5622/unisocwcn/sdio/sdiohal_rx.c)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             | RX read sizing, RX trailer, RX parsing, polling                                                  |
| [unisocwcn/sdio/sdio_v3.c](https://github.com/orangepi-xunlong/linux-orangepi/blob/71144529b0334d1488624c41d0d3ba0cb03dd4c1/drivers/net/wireless/uwe5622/unisocwcn/sdio/sdio_v3.c)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                   | Which operations map to which register accessors                                                 |
| [unisocwcn/sleep/slp_mgr.c](https://github.com/orangepi-xunlong/linux-orangepi/blob/71144529b0334d1488624c41d0d3ba0cb03dd4c1/drivers/net/wireless/uwe5622/unisocwcn/sleep/slp_mgr.c), [slp_sdio.c](https://github.com/orangepi-xunlong/linux-orangepi/blob/71144529b0334d1488624c41d0d3ba0cb03dd4c1/drivers/net/wireless/uwe5622/unisocwcn/sleep/slp_sdio.c), [slp_sdio.h](https://github.com/orangepi-xunlong/linux-orangepi/blob/71144529b0334d1488624c41d0d3ba0cb03dd4c1/drivers/net/wireless/uwe5622/unisocwcn/sleep/slp_sdio.h), [sdio_int.c](https://github.com/orangepi-xunlong/linux-orangepi/blob/71144529b0334d1488624c41d0d3ba0cb03dd4c1/drivers/net/wireless/uwe5622/unisocwcn/sleep/sdio_int.c), [sdio_int.h](https://github.com/orangepi-xunlong/linux-orangepi/blob/71144529b0334d1488624c41d0d3ba0cb03dd4c1/drivers/net/wireless/uwe5622/unisocwcn/sleep/sdio_int.h) | Sleep and wakeup, host-to-chip and chip-to-host interrupt registers                              |
| [unisocwcn/platform/loopcheck.c](https://github.com/orangepi-xunlong/linux-orangepi/blob/71144529b0334d1488624c41d0d3ba0cb03dd4c1/drivers/net/wireless/uwe5622/unisocwcn/platform/loopcheck.c), [wcn_procfs.c](https://github.com/orangepi-xunlong/linux-orangepi/blob/71144529b0334d1488624c41d0d3ba0cb03dd4c1/drivers/net/wireless/uwe5622/unisocwcn/platform/wcn_procfs.c), [wcn_txrx.h](https://github.com/orangepi-xunlong/linux-orangepi/blob/71144529b0334d1488624c41d0d3ba0cb03dd4c1/drivers/net/wireless/uwe5622/unisocwcn/platform/wcn_txrx.h), [wcn_misc.c](https://github.com/orangepi-xunlong/linux-orangepi/blob/71144529b0334d1488624c41d0d3ba0cb03dd4c1/drivers/net/wireless/uwe5622/unisocwcn/platform/wcn_misc.c)                                                                                                                                                  | AT command bytes, debug channel numbers                                                          |
| [unisocwcn/Makefile](https://github.com/orangepi-xunlong/linux-orangepi/blob/71144529b0334d1488624c41d0d3ba0cb03dd4c1/drivers/net/wireless/uwe5622/unisocwcn/Makefile), [unisocwcn/Kconfig](https://github.com/orangepi-xunlong/linux-orangepi/blob/71144529b0334d1488624c41d0d3ba0cb03dd4c1/drivers/net/wireless/uwe5622/unisocwcn/Kconfig), [Kconfig](https://github.com/orangepi-xunlong/linux-orangepi/blob/71144529b0334d1488624c41d0d3ba0cb03dd4c1/drivers/net/wireless/uwe5622/Kconfig)                                                                                                                                                                                                                                                                                                                                                                                       | Which build options the Allwinner (Orange Pi) build turns on                                     |
| [tty-sdio/tty.h](https://github.com/orangepi-xunlong/linux-orangepi/blob/71144529b0334d1488624c41d0d3ba0cb03dd4c1/drivers/net/wireless/uwe5622/tty-sdio/tty.h), [tty-sdio/tty.c](https://github.com/orangepi-xunlong/linux-orangepi/blob/71144529b0334d1488624c41d0d3ba0cb03dd4c1/drivers/net/wireless/uwe5622/tty-sdio/tty.c)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                       | Bluetooth channels and framing                                                                   |
| [unisocwifi/wl_intf.h](https://github.com/orangepi-xunlong/linux-orangepi/blob/71144529b0334d1488624c41d0d3ba0cb03dd4c1/drivers/net/wireless/uwe5622/unisocwifi/wl_intf.h), [unisocwifi/wl_intf.c](https://github.com/orangepi-xunlong/linux-orangepi/blob/71144529b0334d1488624c41d0d3ba0cb03dd4c1/drivers/net/wireless/uwe5622/unisocwifi/wl_intf.c)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                               | Wi-Fi channels                                                                                   |

Bluetooth (section 8) also draws on these files. The Orange Pi ones are at the commit above; the others are pinned to the commit in their URL.

| File                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          | What it contributed                                                                                                                                                        |
| ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| [tty-sdio/alignment/sitm.c](https://github.com/orangepi-xunlong/linux-orangepi/blob/71144529b0334d1488624c41d0d3ba0cb03dd4c1/drivers/net/wireless/uwe5622/tty-sdio/alignment/sitm.c), [sitm.h](https://github.com/orangepi-xunlong/linux-orangepi/blob/71144529b0334d1488624c41d0d3ba0cb03dd4c1/drivers/net/wireless/uwe5622/tty-sdio/alignment/sitm.h) (Orange Pi)                                                                                                                                                                                                                                                                                           | How the tty write path splits the H4 stream into packets and pads them                                                                                                     |
| [tty-sdio/woble.c](https://github.com/orangepi-xunlong/linux-orangepi/blob/71144529b0334d1488624c41d0d3ba0cb03dd4c1/drivers/net/wireless/uwe5622/tty-sdio/woble.c), [woble.h](https://github.com/orangepi-xunlong/linux-orangepi/blob/71144529b0334d1488624c41d0d3ba0cb03dd4c1/drivers/net/wireless/uwe5622/tty-sdio/woble.h), [rfkill.c](https://github.com/orangepi-xunlong/linux-orangepi/blob/71144529b0334d1488624c41d0d3ba0cb03dd4c1/drivers/net/wireless/uwe5622/tty-sdio/rfkill.c), [lpm.c](https://github.com/orangepi-xunlong/linux-orangepi/blob/71144529b0334d1488624c41d0d3ba0cb03dd4c1/drivers/net/wireless/uwe5622/tty-sdio/lpm.c) (Orange Pi) | In-kernel HCI command send and event match, suspend-time vendor commands, rfkill power path, BT sleep hooks                                                                |
| [unisocwcn/platform/wcn_boot.c](https://github.com/orangepi-xunlong/linux-orangepi/blob/71144529b0334d1488624c41d0d3ba0cb03dd4c1/drivers/net/wireless/uwe5622/unisocwcn/platform/wcn_boot.c) (Orange Pi)                                                                                                                                                                                                                                                                                                                                                                                                                                                      | What powering Bluetooth on does once the firmware runs (`start_marlin`, `marlin_set_power`, `marlin_set_sleep`, `marlin_set_wakeup`)                                       |
| [armbian/uwe5622 tty-sdio/bt_init.c](https://github.com/armbian/uwe5622/blob/5c07ece40fdb6868fc6e013afb24c9fd02a3fb46/tty-sdio/bt_init.c), [Kconfig](https://github.com/armbian/uwe5622/blob/5c07ece40fdb6868fc6e013afb24c9fd02a3fb46/tty-sdio/Kconfig), [rfkill.c](https://github.com/armbian/uwe5622/blob/5c07ece40fdb6868fc6e013afb24c9fd02a3fb46/tty-sdio/rfkill.c), [tty.c](https://github.com/armbian/uwe5622/blob/5c07ece40fdb6868fc6e013afb24c9fd02a3fb46/tty-sdio/tty.c), [woble.c](https://github.com/armbian/uwe5622/blob/5c07ece40fdb6868fc6e013afb24c9fd02a3fb46/tty-sdio/woble.c)                                                               | Armbian's in-kernel vendor init (replaces `hciattach_opi`): .ini parsing, PSKEY and RF layouts, BD address choice, status checks, timeouts, re-init after a firmware reset |
| [orangepi-build hcitools/hciattach_sprd.c](https://github.com/orangepi-xunlong/orangepi-build/blob/7f24222b928eab94780f2af03289ce527e07241e/external/cache/sources/hcitools/hciattach_sprd.c), [hciattach.c](https://github.com/orangepi-xunlong/orangepi-build/blob/7f24222b928eab94780f2af03289ce527e07241e/external/cache/sources/hcitools/hciattach.c)                                                                                                                                                                                                                                                                                                    | Source of the vendor `hciattach_opi` "sprd" init: the original field layouts, .ini paths, BD address source, the event bytes it reads                                      |
| [armbian/build extensions/uwe5622-allwinner.sh](https://github.com/armbian/build/blob/6e6e3d098cb62377e7be4327857e898eb35e4690/extensions/uwe5622-allwinner.sh), [packages/bsp/sunxi/aw859a-bt-attach](https://github.com/armbian/build/blob/6e6e3d098cb62377e7be4327857e898eb35e4690/packages/bsp/sunxi/aw859a-bt-attach), [aw859a-bluetooth.service](https://github.com/armbian/build/blob/6e6e3d098cb62377e7be4327857e898eb35e4690/packages/bsp/sunxi/aw859a-bluetooth.service)                                                                                                                                                                            | How Armbian brings Bluetooth up on these boards (order, `btattach -P h4`, fallback to `hciattach_opi`)                                                                     |
| [armbian/build drv-misc-sunxi-add-addr-mgt-driver-uwe5622.patch](https://github.com/armbian/build/blob/6e6e3d098cb62377e7be4327857e898eb35e4690/patch/kernel/archive/sunxi-6.18/patches.armbian/drv-misc-sunxi-add-addr-mgt-driver-uwe5622.patch), [drv-nvmem-sunxi-add-chipid-serial-helpers.patch](https://github.com/armbian/build/blob/6e6e3d098cb62377e7be4327857e898eb35e4690/patch/kernel/archive/sunxi-6.18/patches.armbian/drv-nvmem-sunxi-add-chipid-serial-helpers.patch)                                                                                                                                                                          | How Linux derives the default BD address (`sunxi_addr`, `/sys/class/addr_mgt/addr_bt`)                                                                                     |
| [armbian/firmware bt_configure_pskey.ini](https://github.com/armbian/firmware/blob/85521a44f05d300b70f1e48e3dbda3c03f0a4231/bt_configure_pskey.ini), [bt_configure_rf.ini](https://github.com/armbian/firmware/blob/85521a44f05d300b70f1e48e3dbda3c03f0a4231/bt_configure_rf.ini)                                                                                                                                                                                                                                                                                                                                                                             | Text format only (line syntax, value notation, value counts); no values are reproduced here                                                                                |

### Which build this describes

The Orange Pi build selects the Allwinner board variant of the driver (`AW_WIFI_DEVICE_UWE5622`, which also selects `AW_BIND_VERIFY`). That variant turns on: SDIO bus, sleep manager, chip detection by chip ID (the `uwe562x_glb.h` header with run-time selection by chip model), Bluetooth wake-host pin, Wi-Fi wake-host pin, loop check, TX in ADMA (scatter list) mode, RX in ADMA mode, and in-band (DAT1) SDIO interrupt. It does not set block size 512, so the block size is 840. It does not set a power sequence (`pwrseq` is false) and does not parse device tree, so no public interrupt GPIO is used. The UWE5622 is called "Marlin3 Lite" (M3L) in the source; where a value differs between chip models, the M3L value is given.

## Conventions

- All multi-byte values on the wire and in chip memory are little-endian.
- Bit 0 is the least significant bit of a 32-bit little-endian word. The driver describes several words as C bit-fields; they are given here as bit ranges, assuming the usual little-endian bit-field allocation of GCC on Arm (first field in the lowest bits). The source's own comments give the same bit ranges for the config word, which confirms this.
- "F0 register" means an SDIO function 0 register reached with CMD52 at that 17-bit address. "F1" means function 1.
- "Chip address" means a 32-bit address in the chip's own memory map, reached through the direct window (section 1.2).
- `ALIGN4(n)` is n rounded up to a multiple of 4. `ALIGNBLK(n)` is n rounded up to a multiple of the block size (840).

## 1. SDIO access model

### 1.1 Functions and sizes

| Item                                         | Value                                                                                 | Source                             |
| -------------------------------------------- | ------------------------------------------------------------------------------------- | ---------------------------------- |
| Functions used                               | Function 0 (CCCR and vendor registers) and function 1 (everything else)               | `sdiohal.h`                        |
| SDIO vendor/device ID match                  | The driver matches vendor 0, device 0                                                 | `sdiohal_main.c` device table      |
| F1 block size                                | 840 bytes (512 only if built with the 512 option; then config bits 7:5 = 1)           | `sdiohal.h`                        |
| Max blocks per CMD53                         | 511                                                                                   | `sdiohal.h` (`MAX_IO_RW_BLK`)      |
| Max payload per packet slot (`MAX_PAC_SIZE`) | 1680 bytes for block size 840 (2 x 840); 2048 for block size 512                      | `sdiohal.h`                        |
| Max packets aggregated per transfer          | 100                                                                                   | `sdiohal.h` (`MAX_CHAIN_NODE_NUM`) |
| Host TX/RX staging buffer                    | 100 x 2048 = 204800 bytes on a 64-bit host; RX capped at 16384 bytes on a 32-bit host | `sdiohal.h`                        |

Function 1 is enabled and its block size set to 840 at probe time, before firmware download. This matches what already works on our board.

### 1.2 Direct window (chip memory access)

Confirmed by the source, and matching our board:

1. Write the 32-bit chip address to F0 registers 0x15C (bits 7:0), 0x15D (15:8), 0x15E (23:16), 0x15F (31:24), one CMD52 each, in that order.
1. Transfer data with CMD53 to F1 address 0x0F. The Linux driver uses incrementing-address CMD53 here (OP code 1).
1. For a 4-byte register read or write, one 4-byte CMD53 in byte mode.
1. For bulk transfers, the address is set once, then the data is moved in consecutive CMD53s: whole 840-byte blocks (block mode, 1 block per CMD53) while at least 840 bytes remain, then byte-mode CMD53s of at most 512 bytes for the rest. The chip address therefore auto-advances across consecutive CMD53s to 0x0F. Firmware download uses chunks of 32 KiB (0x8000), setting the address anew for each chunk.

### 1.3 Packet FIFO

F1 address 0x20 is the packet FIFO. All packet transfers use **fixed-address** CMD53 (OP code 0) in **block mode**, and every FIFO transfer length is a multiple of 840. The CMD53 argument the driver builds for scatter-list transfers is: bit 31 R/W flag (1 = write), bits 30:28 function number (1), bit 27 block mode (1), bit 26 OP code (0 = fixed address), bits 25:9 register address (0x20), bits 8:0 block count.

### 1.4 Function 0 vendor registers (0x100 - 0x1FF)

| F0 address    | Name in source            | Use                                                                                                                                   |
| ------------- | ------------------------- | ------------------------------------------------------------------------------------------------------------------------------------- |
| 0x140 - 0x14F | 128-bit state registers   | Diagnostic status. 0x140 = PMU status, 0x144 - 0x147 = bus ready status (read on error dumps only)                                    |
| 0x148         | BTWF sleep status (M3L)   | Bits 7:4 give the Bluetooth/Wi-Fi subsystem sleep state; see section 7                                                                |
| 0x15C - 0x15F | SYSADDR0 - 3              | Direct window chip address, LSB first                                                                                                 |
| 0x180 - 0x183 | APBRW0 - 3                | Diagnostic only (printed in a status dump)                                                                                            |
| 0x1A0 - 0x1AF | 128-bit control registers | 0x1A2 = CP sleep control (M3L); 0x1A4 = debug signal select; 0x1A8 = reset slave / reset chip. Only 0x1A2 is used in normal operation |
| 0x1A2         | CP_SLP_CTL (M3L)          | Bit 0: 1 = host allows chip sleep, 0 = host requests chip wakeup                                                                      |
| 0x1B0         | AP_INT_CP0                | Host-to-chip interrupt, one bit per event; see section 7                                                                              |
| 0x1BC - 0x1BF | STBBA0 - 3                | 32-bit LE count of packets successfully transferred before a failed TX. Read only after a CMD53 error                                 |
| 0x1C0         | PUB_INT_EN0               | Chip-to-host public interrupt enable (only used with a public interrupt GPIO)                                                         |
| 0x1CA         | DEINT_EN                  | Dedicated interrupt enable; the driver ORs in 0x03 only when using a dedicated GPIO interrupt line                                    |
| 0x1D0         | PUB_INT_CLR0              | Write 1s to clear public interrupt status bits                                                                                        |
| 0x1E8         | PUBINT_RAW4               | Diagnostic only                                                                                                                       |
| 0x1F0         | PUB_INT_STS0              | Public interrupt status                                                                                                               |

There is **no RX length or packet-count register** in this driver. The host learns RX sizes from a trailer at the end of each FIFO read (section 4.4).

### 1.5 Standard CCCR registers the driver touches

| CCCR               | Use                                                                                                                                                           |
| ------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 0x04 (Int Enable)  | Set by the Linux SDIO core when the driver claims the function 1 interrupt (in-band interrupt mode, after boot): master enable (bit 0) and function 1 (bit 1) |
| 0x05 (Int Pending) | Read by the in-band interrupt handler; the source comment says this read "clears cp int status"                                                               |
| 0x06 (I/O Abort)   | Write 0x01 to abort after a failed CMD53. On Allwinner (`CONFIG_ARCH_SUNXI`) builds the driver skips the abort and instead marks the card dead                |

## 2. Chip addresses (UWE5622 / M3L)

| Address    | Meaning                                                                                                                                                                                                                      |
| ---------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 0x4083C208 | Chip ID. 0x2355B000 - 0x2355B003 = M3L revisions AA - AD (ours reads 0x2355B001 = AB). The chip-ID build first reads 0x4082C208 (the Marlin3E chip ID register) and only if the top 20 bits are not 0x56630 reads 0x4083C208 |
| 0x40500000 | Firmware load address (`CP_START_ADDR`)                                                                                                                                                                                      |
| 0x000E7400 | Max firmware size for M3L                                                                                                                                                                                                    |
| 0x40088288 | CP reset register. Bit 0 set = CPU held, clear = CPU runs                                                                                                                                                                    |
| 0x405E73B0 | Sync block (`SYNC_ADDR` for M3L), 80 bytes                                                                                                                                                                                   |
| 0x408A0000 | RF SPI access register (used once, informational; section 3.6)                                                                                                                                                               |
| 0x40130150 | "SDIO priority" register (defined, not used in the boot path)                                                                                                                                                                |

Our board's observations (chip ID, load address, reset bit, 0xF0F0F0F1 at the sync address) all match the source.

### 2.1 Firmware image format

The driver accepts three forms of `wcnmodem.bin`:

1. **Plain image** (neither magic below): the whole file is written to 0x40500000.
1. **"WCNM" pack**: 12-byte header (4-byte ASCII magic "WCNM", 32-bit version, 32-bit image count), followed by that many 12-byte entries (4-byte ASCII tag, 32-bit file offset, 32-bit size). The driver picks the entry whose tag matches the chip ID and writes only that slice to 0x40500000. Tags for M3L in the chip-ID build: "3LAA", "3LAB", "3LAC", "3LAD" for chip IDs 0x2355B000 - 0x2355B003. (The non-chip-ID UWE5622 build uses "MLAA" / "MLAB".)
1. **"WCNE" combined pack**: same 12-byte header with magic "WCNE", followed by 12-byte entries (32-bit target chip address, 32-bit file offset, 32-bit size). Each slice is written to its own target address.

Our board already boots by writing the file to 0x40500000, so our file is either plain or we are lucky; checking its first four bytes for "WCNM" or "WCNE" is cheap.

## 3. Boot handshake

### 3.1 Full sequence, as the Linux driver runs it

1. Power, chip enable, reset release (board-specific GPIOs; ours already works).
1. SDIO enumeration; enable F1; set F1 block size 840.
1. Read the chip ID (section 2).
1. Write the firmware to 0x40500000 through the direct window, 32 KiB at a time.
1. Release the CPU: read 0x40088288, clear bit 0, write it back, read it back (the read-back is only logged).
1. (Informational) RF clock mode check, section 3.6.
1. Handshake part 1 (section 3.3): wait for 0xF0F0F0F1, write the SDIO config word, write 0xF0F0F0F2.
1. Handshake part 2 (section 3.4): wait for 0xF0F0F0FF, answering a bind-verify challenge if 0xF0F0F0F6 appears.
1. Post-boot host setup (section 3.7): enable the in-band interrupt; send `at+spatgetcp2info` and wait for its reply; send `at+armlog=0` and wait for its reply.
1. The chip is now ready for Wi-Fi and Bluetooth traffic.

Before the CPU is released, the Linux driver also resets its own idea of the chip sleep state to "awake" and, only if a public interrupt GPIO exists (not on this board), enables public interrupts in PUB_INT_EN0. Nothing else is written to the chip between download and release.

### 3.2 Sync block at 0x405E73B0 (80 bytes)

All fields are 32-bit little-endian words.

| Offset      | Field                       | Written by      | Meaning                                                                                                                                         |
| ----------- | --------------------------- | --------------- | ----------------------------------------------------------------------------------------------------------------------------------------------- |
| 0x00        | init_status                 | Both            | Handshake state word, values in section 3.5                                                                                                     |
| 0x04        | mem_pd_bt_start_addr        | Chip            | Bluetooth memory power-down region start (used only by the optional memory power-down feature, which this build does not enable)                |
| 0x08        | mem_pd_bt_end_addr          | Chip            | Same, end                                                                                                                                       |
| 0x0C        | mem_pd_wifi_start_addr      | Chip            | Wi-Fi memory power-down region start (same feature)                                                                                             |
| 0x10        | mem_pd_wifi_end_addr        | Chip            | Same, end                                                                                                                                       |
| 0x14        | prj_type                    | Chip            | Project type; the driver only logs it                                                                                                           |
| 0x18        | tsx_dac_data                | Host (disabled) | Crystal (TSX) AFC calibration value. The write is compiled out in this tree ("ott product cali data read from efuse"); the host leaves it alone |
| 0x1C        | sdio_config                 | Host            | SDIO config word, section 3.3.1                                                                                                                 |
| 0x20        | dcache_status               | Unused by host  | Name suggests chip data cache state; never read or written by the driver                                                                        |
| 0x24        | dcache_start_addr           | Unused by host  | Same                                                                                                                                            |
| 0x28        | dcache_end_addr             | Unused by host  | Same                                                                                                                                            |
| 0x2C        | mem_pd_status               | Unused by host  | Same                                                                                                                                            |
| 0x30        | mem_ap_cmd                  | Unused by host  | Same                                                                                                                                            |
| 0x34 - 0x3F | reserved (3 words)          | -               | -                                                                                                                                               |
| 0x40 - 0x4F | bind_verify_data (16 bytes) | Chip, then host | Bind-verify challenge from the chip; the host overwrites it with the response (section 3.4.1)                                                   |

The meanings of the "unused by host" fields come only from their names: **unverified**.

### 3.3 Handshake part 1: config word

1. Poll the word at sync+0x00 with a 4-byte direct-window read. If it is not 0xF0F0F0F1, wait 20 ms and read again.
1. When it reads 0xF0F0F0F1, write the 32-bit config word to sync+0x1C (4-byte write).
1. Then write 0xF0F0F0F2 to sync+0x00 (4-byte write).

Order matters: the config word is written before the state word, and nothing else is written in between.

Timeout: the Linux driver reads at most 11 times (about 200 ms of 20 ms sleeps). If 0xF0F0F0F1 never appears it gives up **silently and continues** to part 2 without writing the config word (an apparent driver bug; a new host should treat it as an error). On our board 0xF0F0F0F1 appears within about 60 ms, which fits.

#### 3.3.1 Config word bits

| Bits  | Field                     | Values                                                                                                                                                                                              |
| ----- | ------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 31:24 | reserved                  | 0                                                                                                                                                                                                   |
| 23    | wake_host_data_separation | 0: when either wake-host pin is enabled, both Wi-Fi and BT packets may pulse it. 1: BT wake pin only for BT packets, WL wake pin only for Wi-Fi packets                                             |
| 22:18 | wake_host_level_duration  | Wake-host pulse length in units of 10 ms (0 = 0 ms, 3 = 30 ms, 20 = 200 ms)                                                                                                                         |
| 17:16 | wl_wake_host_trigger_type | WL_WAKEUP_HOST pin: 00 low, 01 rising, 10 falling, 11 high. Parsed only if bit 15 = 1                                                                                                               |
| 15    | wl_wake_host_en           | 1 = chip drives WL_WAKEUP_HOST to wake the host                                                                                                                                                     |
| 14:13 | sdio_irq_trigger_type     | GPIO interrupt polarity when bits 12:11 = 10 or 11: 00 low, 11 high (01 and 10 "NOT support")                                                                                                       |
| 12:11 | sdio_irq_type             | 00: dedicated interrupt on chip GPIO1. 01: in-band SDIO DAT1 interrupt. 10: use the BT_WAKEUP_HOST (pubint) pin as the data interrupt. 11: use the WL_WAKEUP_HOST (esmd3) pin as the data interrupt |
| 10:9  | bt_wake_host_trigger_type | BT_WAKEUP_HOST pin: 00 low, 01 rising, 10 falling, 11 high. Parsed only if bit 8 = 1                                                                                                                |
| 8     | bt_wake_host_en           | 1 = chip drives BT_WAKEUP_HOST                                                                                                                                                                      |
| 7:5   | sdio_blk_size             | 000: block size 840. 001: block size 512                                                                                                                                                            |
| 4     | sdio_rx_mode              | 0: ADMA (per-packet slots, section 4.4.2). 1: SDMA (packed, section 4.4.1)                                                                                                                          |
| 3:1   | vendor_id                 | 000: default (Unisoc). 001: Hisilicon, chip enable pulled after resume. 010: Hisilicon, power kept and SDIO reset after resume                                                                      |
| 0     | sdio_config_en            | 1: the chip applies this word. 0: the chip ignores it and keeps its defaults                                                                                                                        |

How the Linux driver composes it on the vendor boards (Allwinner, Rockchip, Amlogic, Hisilicon): bit 0 = 1; vendor_id = 0 unless a Hisilicon resume option is built; bit 4 = 0 if RX ADMA is enabled, else 1; bits 7:5 = 1 only for block size 512; bit 8 and bits 10:9 = 11 (high) if the BT wake-host pin is enabled (Allwinner default); bits 12:11 = 01 whenever the driver's interrupt mode is anything other than "dedicated GPIO", which **includes polling mode** (polling also sends 01, in-band); bits 14:13 are set only on Amlogic; bit 15 and bits 17:16 = 11 (high) if the Wi-Fi wake-host pin is enabled (Allwinner default); bits 22:18 = 2 (20 ms) on Allwinner and Rockchip; bit 23 = 1 only on Amlogic and Rockchip. On any other (non-vendor) board the whole word is 0, meaning "use chip defaults"; what those defaults are is not stated (**unverified**).

Concrete values:

| Configuration                                                                                                            | Value          |
| ------------------------------------------------------------------------------------------------------------------------ | -------------- |
| What Linux writes on this board (Allwinner build: RX ADMA, 840, in-band, BT and WL wake pins high, 20 ms, no separation) | **0x000B8F01** |
| Same, but polling instead of in-band (identical: polling also selects in-band)                                           | 0x000B8F01     |
| Suggested for a bare-metal host: RX SDMA (packed RX, simpler), 840, in-band/polling, wake pins off, 20 ms                | 0x00080811     |
| Same but keeping RX ADMA                                                                                                 | 0x00080801     |

Derivation of 0x000B8F01: 0x1 (bit 0) + 0x100 (bit 8) + 0x600 (bits 10:9 = 3) + 0x800 (bits 12:11 = 1) + 0x8000 (bit 15) + 0x30000 (bits 17:16 = 3) + 0x80000 (bits 22:18 = 2).

Bit 4 is the only setting that changes what the host sees on the FIFO (section 4.4). TX framing is the same in both modes. Whether the wake-host pins are wired to the H618 on our board does not matter if bits 8 and 15 are 0.

### 3.4 Handshake part 2: wait for "all finished"

1. Read the full 80-byte sync block (one byte-mode CMD53 of 80 bytes through the direct window).
1. If word 0 is 0xF0F0F0FF, the chip is ready; stop.
1. If word 0 is 0xF0F0F0F6 (bind-verify challenge; only handled in builds with `AW_BIND_VERIFY`, which the Orange Pi build has), compute the response from bytes 0x40 - 0x4F of the block just read (section 3.4.1), write the 16 response bytes to sync+0x40, then write 0xF0F0F0F7 to sync+0x00. Go back to step 1 **without** sleeping.
1. Otherwise wait 20 ms and go back to step 1.

Timeout: at most 11 reads (about 200 ms of sleeps in total, measured from the 0xF0F0F0F2 write). On timeout Linux marks the card as crashed and stops. If this proves too short on our board, a longer bare-metal timeout costs nothing.

#### 3.4.1 Bind-verify response

Notation: bytes are unsigned 8-bit; AND, OR, XOR, NOT are bitwise on bytes. MAJ(a, b, c) = (a AND b) XOR (a AND c) XOR (b AND c). CH(a, b, c) = (a AND b) XOR ((NOT a) AND c). C[0..15] is the 16-byte challenge in chip memory order (sync+0x40 is C[0]).

EXPAND(s) takes four bytes s[0..3] and gives 36 bytes E[0..35]: let D[0..31] be the SHA-256 digest of the 4-byte message s[0], s[1], s[2], s[3]; for each j from 0 to 3, E[9j .. 9j+7] = D[8j .. 8j+7] and E[9j+8] = s[j].

The response R[0..15] is:

1. S1[j] = MAJ(C[3j], C[3j+1], C[3j+2]) XOR C[12+j], for j = 0..3.
1. E1 = EXPAND(S1).
1. T[i] = MAJ(E1[3i], E1[3i+1], E1[3i+2]), for i = 0..11.
1. S2[j] = CH(T[3j], T[3j+1], T[3j+2]), for j = 0..3.
1. E2 = EXPAND(S2).
1. R[i] = CH(E2[3i], E2[3i+1], E2[3i+2]), for i = 0..11.
1. R[12+j] = MAJ(R[3j], R[3j+1], R[3j+2]) XOR S2[j], for j = 0..3 (using R[0..11] from step 6).

Write R[0..15] in order to sync+0x40.

Whether the firmware on our board ever enters 0xF0F0F0F6 is **unverified**: the challenge exists only in the Allwinner build, which suggests the Allwinner-distributed firmware may require it. Watch for 0xF0F0F0F6 in the poll loop; if it appears and is not answered, the chip will presumably never reach 0xF0F0F0FF.

### 3.5 State values at sync+0x00

| Value      | Name in source    | Who sets it | Notes                                                                                                                                                                                  |
| ---------- | ----------------- | ----------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 0xF0F0F0F0 | IN_PROGRESS       | Chip        | Not referenced by the host                                                                                                                                                             |
| 0xF0F0F0F1 | CALI_WAITING      | Chip        | Chip waits for the host's config word                                                                                                                                                  |
| 0xF0F0F0F2 | CALI_WRITE_DONE   | Host        | Config (and calibration) written                                                                                                                                                       |
| 0xF0F0F0F3 | CALI_FINISHED     | Chip        | Not referenced by the host                                                                                                                                                             |
| 0xF0F0F0F4 | SDIO_REINIT_DONE  | Chip        | Not referenced by the host. The name suggests the chip re-initialises its SDIO slave according to the config word at this point; avoid FIFO traffic before 0xF0F0F0FF (**unverified**) |
| 0xF0F0F0F5 | SDIO_IS_READY     | Chip        | Not referenced by the host                                                                                                                                                             |
| 0xF0F0F0F6 | VERIFY_WAITING    | Chip        | Bind-verify challenge in sync+0x40                                                                                                                                                     |
| 0xF0F0F0F7 | VERIFY_WRITE_DONE | Host        | Response written                                                                                                                                                                       |
| 0xF0F0F0F8 | VERIFY_FINISHED   | Chip        | Not referenced by the host                                                                                                                                                             |
| 0xF0F0F0FF | ALL_FINISHED      | Chip        | Ready                                                                                                                                                                                  |

The intermediate states 0xF3, 0xF4, 0xF5 and 0xF8 are inferred from names only; the host just keeps polling through them.

### 3.6 RF clock mode check (informational, optional)

Right after releasing the CPU, Linux writes 0xD0300000 to chip address 0x408A0000 (bit 31 = read request, bits 30:16 = RF register 0x5030), waits 4 - 6 ms, reads 0x408A0000 and keeps bits 15:0. Bit 15 of that value: 1 = crystal/TSX clock, 0 = external TCXO. The result is only logged. A bare-metal host can skip this.

### 3.7 Between "all finished" and "ready for packets"

1. **Interrupt enable.** In in-band mode Linux now claims the SDIO function 1 interrupt, which sets CCCR 0x04 bits 0 and 1. Nothing is written to vendor space. In dedicated-GPIO mode (not this board) it would instead OR 0x03 into F0 0x1CA. A polling host may leave CCCR 0x04 alone, but see section 4.3.
1. **CP2 version query.** Send `at+spatgetcp2info` (section 6) and wait up to 3 s for any reply on RX channel 13. A timeout is only logged.
1. **Firmware log off.** Send `at+armlog=0` and wait up to 3 s for a reply. Without this the firmware may stream log text on RX channel 15 (**unverified**: inferred from the channel's purpose).
1. No credit, "CP ready" or flow-control register is written. There is no CP2 version register: the version arrives as the AT reply.

The loop check (sending `at+loopcheck=<host ms>,<boot ms>\r` every 5 s and expecting a reply on RX channel 12 within 3 s) is a host-side watchdog. Nothing in the source says the chip needs it (**unverified**).

## 4. Packet transport on F1 address 0x20

### 4.1 Packet header (4 bytes, both directions)

One 32-bit little-endian word in front of every packet:

| Bits  | Field     | Meaning                                                                                                     |
| ----- | --------- | ----------------------------------------------------------------------------------------------------------- |
| 31:28 | type      | TX: always 0. RX: the host ignores it, except that 0xF marks a slot to skip                                 |
| 27:24 | subtype   | Channel within the direction (section 5)                                                                    |
| 23    | eof       | 1 = end-of-frame marker: no more packets in this transfer                                                   |
| 22:7  | len       | Payload length in bytes, **not** including the 4-byte header                                                |
| 6     | check_sum | RX only: if 1, 2 checksum bytes follow the payload (the stored length then counts as len + 2). Host sends 0 |
| 5:0   | pad       | Host sends 0                                                                                                |

The Bluetooth driver extracts the length from the raw bytes the same way (byte 0 bit 7, byte 1, and byte 2 bits 6:0), which confirms bits 22:7.

Examples: TX on channel 0 with a 20-byte payload is 0x00000A00 (bytes 00 0A 00 00). The end-of-frame marker is 0x00800000 (bytes 00 00 80 00). TX on Bluetooth channel 3 with an n-byte payload is 0x03000000 + n x 128.

### 4.2 TX frame

One FIFO write carries one or more packets:

1. For each packet: the 4-byte header, then the payload, then zero to three pad bytes so that the next header starts on a 4-byte boundary. A packet occupies 4 + ALIGN4(len) bytes.
1. After the last packet: one end-of-frame header (0x00800000).
1. Then padding up to a multiple of 840. Linux pads with zeros (ADMA mode) or leaves stale buffer bytes (SDMA mode), so the content is irrelevant.
1. Write the whole thing with fixed-address, block-mode CMD53 to F1 address 0x20, block count = total / 840 (at most 511 per CMD53).

Limits: at most 100 packets per transfer; each packet's 4 + ALIGN4(len) must not exceed 1680 (so len at most 1676 with 840-byte blocks). The source comment calls 1680 the "cp align size", the chip's per-packet buffer. The SDMA path requires the total to be a multiple of 4. There is no acknowledgement or credit exchange after a TX; on a CMD53 error Linux reads the STBBA count (F0 0x1BC - 0x1BF) to learn how many packets got through, then (except on Allwinner builds) aborts via CCCR 0x06.

A minimal AT command is therefore one 840-byte block: header, payload, end-of-frame, zeros.

### 4.3 How the host learns there is RX data

The chip offers no length register. Three ways appear in the source:

1. **In-band (DAT1) interrupt**, used by this board's Linux build. When function 1 interrupts, the handler reads CCCR 0x05 (Int Pending) by CMD52, which the source says clears the chip's interrupt, then starts the RX read loop (section 4.4).
1. **Polling** (`rx-polling` option). The RX loop sleeps 300 ms, then does a blind FIFO read of the current read size and parses whatever comes back. Before an ADMA-mode read in polling mode the driver zeroes the trailer buffer, and it tolerates a failed read in polling mode. This implies an empty read either returns nothing useful or a zero trailer, both meaning "nothing pending" (**unverified**: the chip's behaviour when the FIFO is empty is not shown).
1. **Dedicated GPIO** interrupt line (not this board).

A bare-metal polling host can follow option 2. A cheaper variant is to poll CCCR 0x05 bit 1 with CMD52 and read the FIFO only when it is set; whether that bit is set when CCCR 0x04 is not enabled, and whether reading it clears it, is **unverified** (try it with CCCR 0x04 = 0x03 and the host controller's SDIO interrupt masked).

### 4.4 RX read and trailer

Each RX read is a fixed-address, block-mode CMD53 read from F1 address 0x20, length a multiple of 840. The **last 8 bytes of each read** form a trailer written by the chip:

| Offset from end of read | Field            | Meaning                                                                                                                                                                                                                                                 |
| ----------------------- | ---------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| -8                      | valid_len (LE32) | Amount of valid data, compared with the running sum of payload lengths (headers not counted). SDMA: the parser stops when that sum reaches valid_len (or at the eof header). ADMA: only printed for debugging. Exact unit beyond that is **unverified** |
| -4                      | next (LE32)      | What is still pending in the chip, used to size the next read. SDMA: a byte count. ADMA: a packet count. 0 = nothing pending                                                                                                                            |

After each read the host dispatches the packets, sizes the next read from `next`, and if `next` is non-zero reads again at once. When `next` is 0 it resets to the initial read size and waits for the next interrupt (or poll tick). No register is written to acknowledge RX.

#### 4.4.1 SDMA RX (config bit 4 = 1)

1. Initial read size, and the size after any read with next = 0: 1680 bytes (2 blocks).
1. After a read with next = H bytes (H > 0): let k = floor(H / 1024) + 1; next read size = ALIGNBLK(H + 8k + 64), capped at the host buffer (204800 bytes on 64-bit Linux, 16384 on 32-bit). The 8k + 64 is host-side headroom; the formula is the driver's, not a chip requirement.
1. Layout: packets back to back from offset 0, each a 4-byte header plus ALIGN4 of its stored length (len, or len + 2 if check_sum is set), until a header with eof = 1. The host stops at the eof header or when the parsed payload total reaches valid_len.
1. A header with type 0xF is skipped (step over it by its length). A header with len 0 or len greater than 1676 is treated as corrupt.

#### 4.4.2 ADMA RX (config bit 4 = 0; what Linux uses on this board)

1. The host reads N slots of 1680 bytes each, followed by one 840-byte trailer block: N x 1680 + 840 bytes. Initially N = 1 (2520 bytes, 3 blocks).
1. Each 1680-byte slot starts with a packet header; the payload follows it inside the same slot. One packet per slot.
1. A slot whose header has eof = 1 or type 0xF carries no packet. Slots with len 0 or len greater than 1676 are dropped.
1. The trailer is the last 8 bytes of the final 840-byte block (offsets 832 and 836 of that block).
1. Next N = the trailer's `next` packet count, capped at 100; if `next` is 0, N goes back to 1.

### 4.5 Sizes summary

| Item                               | 840-byte blocks |
| ---------------------------------- | --------------- |
| Block                              | 840             |
| Max packet slot (header + payload) | 1680            |
| Max payload per packet             | 1676            |
| Max packets per transfer           | 100             |
| Max blocks per CMD53               | 511             |
| Initial RX read, SDMA              | 1680            |
| Initial RX read, ADMA              | 2520            |

## 5. Channel map

The bus has 12 TX channels (0 - 11) and 14 RX channels (12 - 25). On the wire, TX channel c is header type 0, subtype c. RX channel c arrives with subtype c - 12; the host ignores the RX type field.

| Dir | Channel | Wire subtype | User                                                                                |
| --- | ------- | ------------ | ----------------------------------------------------------------------------------- |
| TX  | 0       | 0            | AT commands and debug ("mdbg"). Confirmed                                           |
| TX  | 3       | 3            | Bluetooth HCI to chip                                                               |
| TX  | 4       | 4            | Second Bluetooth TX channel, commented out in the source                            |
| TX  | 8       | 8            | Wi-Fi commands                                                                      |
| TX  | 10      | 10           | Wi-Fi data (comment: "fifo_len = 8")                                                |
| RX  | 12      | 0            | Loop check reply ("loopcheck_ack...")                                               |
| RX  | 13      | 1            | AT command replies                                                                  |
| RX  | 14      | 2            | Firmware assert (crash) text                                                        |
| RX  | 15      | 3            | Firmware log ring (ARM log)                                                         |
| RX  | 17      | 5            | Bluetooth HCI from chip                                                             |
| RX  | 19      | 7            | "ADSP ring", marked temporary in the source; not used by this chip (**unverified**) |
| RX  | 22      | 10           | Wi-Fi command replies and events                                                    |
| RX  | 23      | 11           | Wi-Fi packet log                                                                    |
| RX  | 24      | 12           | Wi-Fi data (comment: "fifo_len = 8")                                                |

Other channel numbers are unused in this tree. A comment in `wl_intf.c` describes an older scheme (type 3 for Wi-Fi, different port numbers); it does not match what the SDIO layer actually sends and should be ignored.

Bluetooth framing: H4 packets (packet-type byte first), with command and ACL packets zero-padded on TX. Details in section 8.

Wi-Fi command framing (out of scope here, from a comment in `sdiohal_main.c`): after the 4-byte bus header, a command starts with 1 byte "common", 1 byte command ID, 16-bit LE payload length, 32-bit LE millisecond time, 1 signed byte status, 1 byte response count, 2 reserved bytes, then the payload.

## 6. AT commands

AT commands are ASCII text sent as one packet on TX channel 0; replies arrive as one packet on RX channel 13 with the text right after the 4-byte header (length from the header).

| Command                | Payload bytes (len)                                                           | Notes                                                                                                            |
| ---------------------- | ----------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------- |
| at+spatgetcp2info      | "at+spatgetcp2info" CR LF NUL (20)                                            | The length includes the terminating NUL                                                                          |
| at+armlog=0            | "at+armlog=0" CR LF NUL, then 18 more bytes (32)                              | Linux sends a fixed 32-byte payload: the string, its NUL, and 18 bytes of whatever was in its buffer. Send zeros |
| at+armlog=1            | Same with "1"                                                                 | Turns the firmware log back on                                                                                   |
| at+loopcheck=a,b       | "at+loopcheck=" + decimal host ms + "," + decimal ms since boot + CR (no NUL) | Reply on channel 12                                                                                              |
| at+aptime=M,D,h,m,s,ms | text + CR (no NUL)                                                            | Sets the firmware clock. The host converts to China time (UTC+8) first                                           |
| at+getantnum           | "at+getantnum" CR LF NUL (15)                                                 | Reply text starts with '2' or '3'. Linux skips it for UWE5622 (always one antenna)                               |

So the chip accepts CR LF NUL, CR LF, or CR alone as the terminator.

Exact bytes for the first one, as a full 840-byte FIFO write:

| Offset   | Bytes                                                       |
| -------- | ----------------------------------------------------------- |
| 0        | 00 0A 00 00 (header: type 0, subtype 0, len 20)             |
| 4        | 61 74 2B 73 70 61 74 67 65 74 63 70 32 69 6E 66 6F 0D 0A 00 |
| 24       | 00 00 80 00 (end-of-frame)                                  |
| 28 - 839 | 00                                                          |

For `at+armlog=0`: header 00 10 00 00 (len 32), payload 61 74 2B 61 72 6D 6C 6F 67 3D 30 0D 0A 00 followed by 18 zero bytes, end-of-frame at offset 36, zeros to 840.

Reply contents are not defined by the driver: it only prints them as a string and wakes the waiting caller. The `at+spatgetcp2info` reply is presumably a firmware version string, and the `at+armlog` reply presumably "OK" or similar (**unverified**).

## 7. Sleep and wakeup

### 7.1 Registers (M3L values)

| F0 address            | Content                                                                                                                                                                                                                                                                            |
| --------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 0x1A2 CP_SLP_CTL      | Bit 0: write 1 = allow chip sleep, write 0 = wake request                                                                                                                                                                                                                          |
| 0x1B0 AP_INT_CP0      | Host-to-chip event bits: 0 allow sleep, 1 Wi-Fi binary download, 2 BT binary download, 3 save CP memory, 4 "test delete thread" (also used to tell the chip Wi-Fi is closing), 5 host suspend, 6 host resume                                                                       |
| 0x148 BTWF_SLP_STS    | Bits 7:4 = sleep state. 0x00 = deep sleep. 0x30 = deep sleep with crystal on. In the UWE5622-specific header also 0x10 = crystal wait, 0x20 = crystal buffer wait, 0x40 = PLL power wait. Anything else = awake                                                                    |
| 0x1C0 / 0x1D0 / 0x1F0 | Public interrupt enable / clear / status, bits: 0 memory save bin, 1 wakeup ack, 2 sleep request, 3 Wi-Fi open, 4 BT open, 5 Wi-Fi close, 6 BT close, 7 GNSS calibration done. Only used when a public interrupt GPIO is wired; Linux reads status, writes the same value to clear |

### 7.2 Procedures

- **Allow sleep**: write 0x01 to 0x1A2, then write 0x01 (bit 0) to 0x1B0, then wait at least 65 us (two cycles of the 32 kHz clock).
- **Wake up**: write 0x00 to 0x1A2, then poll 0x148 by CMD52 until (value AND 0xF0) is neither 0x00 nor 0x30 (and, per the UWE5622 header, not 0x10, 0x20 or 0x40). Give up after 30 ms.

### 7.3 When Linux uses them

The chip is treated as awake from CPU release onwards. Linux wraps every direct-window access and every FIFO transfer with a wake request (which does nothing unless the host previously allowed sleep). On this board's build, because the wake-host pins are enabled, Linux **allows sleep every time the bus goes idle**, even during firmware download, and then has to wake the chip before the next access.

For a simple polling host: if it never writes "allow sleep", the chip should never be put to sleep by the host, and no wakeup poke is needed before transfers. Our board already downloads and boots firmware without touching 0x1A2, which agrees. Whether the firmware sleeps on its own after boot without the host's permission is **unverified**; if transfers start failing after a period of idle, add the wake procedure before each transfer.

## 8. Bluetooth

The Bluetooth controller runs inside the same `wcnmodem.bin` that section 3 boots; there is no separate Bluetooth firmware. The host talks standard HCI to it over two packet channels. Linux exposes those channels as the tty `/dev/ttyBT0` (driver `sprdbt_tty`) and runs the ordinary H4 line discipline on it, so everything the Bluetooth stack writes or reads is an H4 byte stream.

### 8.1 Bring-up sequence

1. Boot the firmware and do the post-boot setup (sections 3 and 3.7). Nothing Bluetooth-specific happens during boot.
1. No power-on step on the bus (section 8.4).
1. Vendor init: three vendor HCI commands, each answered by a Command Complete event before the next is sent (sections 8.5 - 8.10).
1. Standard HCI from here on, starting with HCI_Reset (section 8.12).

### 8.2 TX on channel 3

One HCI packet per bus packet. The bus packet (section 4.1, type 0, subtype 3) carries:

1. The H4 packet-type byte: 0x01 command, 0x02 ACL data, 0x03 SCO data. It **is** part of the payload.
1. The HCI packet itself, unchanged: for a command, the 16-bit LE opcode, the 8-bit parameter length and the parameters; for ACL, the 16-bit LE handle-and-flags, the 16-bit LE data length and the data; for SCO, the 16-bit LE handle, the 8-bit length and the data.
1. For **command and ACL packets only**: zero padding of 4 - (n mod 4) bytes, where n is the H4 length (type byte plus HCI packet). This is always 1 to 4 bytes: a packet whose length is already a multiple of 4 gets **4** zero bytes, not 0. SCO packets are not padded.

The bus header's len field is the padded length (type byte + HCI packet + padding), so it is always a multiple of 4 for commands and ACL. There are no other per-packet bytes: no checksum, no sequence number, no extra header. The SDIO layer then adds nothing more, because the payload is already 4-aligned (section 4.2).

Both Linux paths produce exactly this: the tty write path (`sitm_write` in `alignment/sitm.c`, which reassembles H4 packets from the byte stream before sending each one) and the in-kernel command path (`hci_cmd_send_sync` in `woble.c`). The padding rule is the same in both, including the 4-byte case. Whether the chip would also accept an unpadded or 0-padded packet is **unverified**; copy Linux.

Sizes: a command of p parameter bytes occupies 4 + p + pad bytes, at most 4 + 255 + 1 = 260. The tty path buffers at most 1026 bytes of one H4 packet (type, header and data) plus padding, which bounds ACL packets sent through it; the controller's own ACL limit comes from HCI Read Buffer Size as usual. Both are below the bus's 1676-byte packet limit.

Examples of the bus packet (header bytes, then payload):

| Packet                                                          | Header                | Payload                                   |
| --------------------------------------------------------------- | --------------------- | ----------------------------------------- |
| HCI_Reset (opcode 0x0C03, no parameters): n = 4, so 4 pad bytes | 00 04 00 03 (len 8)   | 01 03 0C 00 00 00 00 00                   |
| Core enable, section 8.5: n = 7, 1 pad byte                     | 00 04 00 03 (len 8)   | 01 A1 FC 03 00 00 01 00                   |
| PSKEY, section 8.5: n = 180, 4 pad bytes                        | 00 5C 00 03 (len 184) | 01 A0 FC B0, 176 PSKEY bytes, 00 00 00 00 |
| RF parameters, section 8.5: n = 256, 4 pad bytes                | 00 82 00 03 (len 260) | 01 A2 FC FC, 252 RF bytes, 00 00 00 00    |

Each goes in a FIFO write exactly as in section 4.2: header, payload, end-of-frame header, zeros to 840. All four fit in one 840-byte block (the largest, RF, needs 4 + 260 + 4 = 268 bytes).

### 8.3 RX on channel 17

The bus packet's payload (len bytes after the 4-byte header, as in section 4.1) is H4 bytes from the controller, **with** the packet-type byte: 0x04 for events, 0x02 for ACL data, 0x03 for SCO data. Linux hands those len bytes, untouched, to the H4 line discipline; it strips nothing and adds nothing.

1. **Several HCI packets per bus packet: possible.** The in-kernel event matcher (`woble_data_recv`) walks a payload as back-to-back events, each 3 + parameter-length bytes (type, event code, length, parameters) with nothing between them, until it reaches a byte that is not 0x04. So the source expects concatenated events with no padding between them.
1. **Padding:** nothing in the source strips RX padding, and the H4 line discipline would reject a 0x00 where a type byte is expected, so the controller presumably sends no padding on RX (**unverified**). Use the HCI length fields, not the bus len, to delimit packets.
1. **An HCI packet split across two bus packets:** not ruled out by the source, because the tty is a byte stream and the H4 line discipline reassembles across reads (**unverified** either way).

A robust host parser therefore treats channel 17 as a byte stream: append each payload to a buffer, cut complete H4 packets from it using the HCI lengths (event: 3 + byte 2; ACL: 5 + LE16 at bytes 3 - 4; SCO: 4 + byte 3), keep any partial tail for the next payload, and log and drop any byte that is not 0x02, 0x03 or 0x04 where a type byte is expected.

### 8.4 Powering Bluetooth on: nothing on the bus

On Linux, Bluetooth is switched on through rfkill, whose handler calls `start_marlin` for the Bluetooth subsystem. When the firmware is already running (the Wi-Fi service brings it up first, and Armbian orders the Bluetooth service after the Wi-Fi one), that call only updates the driver's own record of which subsystems are on and tells the host-side loop check about it. It sends no AT command, writes no chip register, sends nothing on channel 0 and does not touch the host-to-chip interrupt bits of section 7.1. The "BT binary download" bit (AP_INT_CP0 bit 2) is not used on this path. Opening `/dev/ttyBT0` sends nothing either: it only resets the host's packet reassembly state.

There is no wait between power-on and the first vendor command; Armbian sends PSKEY immediately.

So after section 3.7 the host can go straight to the vendor init. Whether the controller answers anything (for example HCI_Reset) before PSKEY, RF and enable is **unverified**; the Armbian driver's comment says the core "comes up with no PSKEY/RF configuration and disabled", so send the vendor init first.

### 8.5 Vendor init commands

Three vendor-specific HCI commands (OGF 0x3F), sent in this order, each one only after the previous one's Command Complete:

| #   | Opcode | OGF / OCF    | Name in source | Parameter length | Parameters                                                                                      |
| --- | ------ | ------------ | -------------- | ---------------- | ----------------------------------------------------------------------------------------------- |
| 1   | 0xFCA0 | 0x3F / 0x0A0 | PSKEY          | 176 (0xB0)       | Section 8.8, built from `bt_configure_pskey.ini` and the BD address                             |
| 2   | 0xFCA2 | 0x3F / 0x0A2 | RF parameters  | 252 (0xFC)       | Section 8.9, built from `bt_configure_rf.ini`                                                   |
| 3   | 0xFCA1 | 0x3F / 0x0A1 | Core enable    | 3                | 00 00 01: a 16-bit LE mode (0 = dual mode, BR/EDR plus LE) then a byte 1 = enable (0 = disable) |

Both Linux implementations send exactly these three, in this order, with these lengths: the vendor `hciattach_opi` ("sprd" type, `hciattach_sprd.c`) and Armbian's in-kernel replacement (`bt_init.c`). Neither sends HCI_Reset or anything else before PSKEY. The disable form of the core enable command (00 00 00) is defined but never sent by either; powering Bluetooth off on Linux sends nothing to the chip.

### 8.6 Events and timeouts

Each vendor command is answered by an HCI Command Complete event. As received on channel 17 (H4 bytes):

| Offset    | Content                               |
| --------- | ------------------------------------- |
| 0         | 0x04 (event)                          |
| 1         | 0x0E (Command Complete)               |
| 2         | Parameter length                      |
| 3         | Number of HCI command packets allowed |
| 4 - 5     | Opcode, LE (A0 FC, A2 FC or A1 FC)    |
| 6 onwards | Return parameters, see below          |

What the two implementations make of the return parameters:

1. **Armbian (`woble_data_recv`, `hci_cmd_send_sync`):** matches the event to the pending command by the opcode at offsets 4 - 5 and treats offset 6 as the status; non-zero is a failure. A Command Status event (0x0F) is also accepted, with the status at offset 3 and the opcode at offsets 5 - 6. The timeout is 5000 ms per command; on timeout or failure the init stops, Bluetooth is powered off again and the rfkill switch stays blocked so userspace can retry. Any other event code is parsed as if it were Command Complete.
1. **`hciattach_opi`:** reads exactly one event after each command (skipping bytes until it sees 0x04) and checks nothing. Its debug output interprets the return parameters as follows (**unverified**, the vendor's interpretation only): PSKEY: a 16-bit "node" at offsets 7 - 8, then day at 9, month at 10 and a 16-bit year at 11 - 12 (a firmware build date); RF: if the parameter length is 6, a 16-bit "mode" at offsets 6 - 7 and the status at 8, else the status at 6; core enable: a 16-bit "mode" at offsets 6 - 7 and the status at 8. There is no per-command timeout; the whole init falls under hciattach's overall 10-second default timeout.

These two readings disagree for the core enable reply: Armbian takes offset 6 as status, the vendor tool takes it as the low byte of a mode word. Armbian's check passing on working boards means that byte is 0 in practice (**unverified** on ours). A bare-metal host should wait up to 5 s for an event with the matching opcode, log the whole event, and treat offset 6 = 0 as success.

The Orange Pi kernel's older copy of `woble.c` (at the commit in Provenance) has the same matching but ignores the status and, on a timeout, triggers a firmware debug dump instead of failing.

### 8.7 The .ini file format

Both files are plain ASCII text. The rules below are those of the two parsers; where they differ, a value set that both accept is described, and the shipped files keep to it.

1. Lines end in LF (the shipped files have no CR; both parsers also tolerate CR LF).
1. A line whose first character is `#` is a comment (Armbian also allows leading whitespace before it). Blank lines are skipped. There are no `[section]` headers; the bracketed text in the shipped files is inside comments.
1. Every other line is `key = value[, value ...]`. Spaces and tabs around `=` and around each `,` are optional (the shipped files have both `key = v` and `key= v`, and both `a, b` and `a,b`).
1. A value is a non-negative integer, either decimal or hexadecimal with a `0x` prefix (the vendor tool also accepts `0X`). Hex values may have more digits than the field needs (one shipped line has a 9-digit value with leading zeros). Avoid decimal numbers with leading zeros: Armbian's parser would read them as octal, the vendor tool as decimal. The shipped files contain none.
1. Keys are case-sensitive and matched exactly (for example `device_class`, `g_GainValue_A`). Unknown keys are ignored. File order does not matter; payload order comes from the tables in sections 8.8 and 8.9.
1. Each value is stored as a little-endian integer of the field's width (8, 16 or 32 bits). A value too large for its width is an error for Armbian; the vendor tool silently keeps only the low bits.
1. Each key must have exactly the number of values its table row says. Armbian rejects a missing key or a wrong count, with one exception: `other_rfu_w` may have 2 to 6 values and the rest are zero. The vendor tool fills missing keys and missing trailing values with zeros, and ignores extra values. The shipped files have exactly the counts in the tables, except `other_rfu_w`, which has 2.
1. The vendor tool reads lines of at most 255 characters and drops a trailing `#` comment on a value line; Armbian has neither limit nor inline comments. The longest shipped line is 145 characters and none has an inline comment.

The header comment of the shipped PSKEY file gives its own total as 160 bytes: that is the 176-byte layout below with only 2 of the 6 `other_rfu_w` words.

### 8.8 PSKEY parameters (opcode 0xFCA0, 176 bytes)

Fields in payload order, all little-endian, no gaps. "Count" is the number of values on the key's line; "width" is per value. Field names are those of the vendor tool's structure and of the .ini keys.

| Offset | Key                                   | Count x width                           | Bytes |
| ------ | ------------------------------------- | --------------------------------------- | ----- |
| 0      | `device_class`                        | 1 x 32                                  | 4     |
| 4      | `feature_set`                         | 16 x 8                                  | 16    |
| 20     | BD address (section 8.10)             | 6 x 8                                   | 6     |
| 26     | `comp_id`                             | 1 x 16                                  | 2     |
| 28     | `g_sys_uart0_communication_supported` | 1 x 8                                   | 1     |
| 29     | `cp2_log_mode`                        | 1 x 8                                   | 1     |
| 30     | `LogLevel`                            | 1 x 8                                   | 1     |
| 31     | `g_central_or_perpheral`              | 1 x 8                                   | 1     |
| 32     | `Log_BitMask`                         | 1 x 16                                  | 2     |
| 34     | `super_ssp_enable`                    | 1 x 8                                   | 1     |
| 35     | `common_rfu_b3`                       | 1 x 8                                   | 1     |
| 36     | `common_rfu_w`                        | 2 x 32                                  | 8     |
| 44     | `le_rfu_w`                            | 2 x 32                                  | 8     |
| 52     | `lmp_rfu_w`                           | 2 x 32                                  | 8     |
| 60     | `lc_rfu_w`                            | 2 x 32                                  | 8     |
| 68     | `g_wbs_nv_117`                        | 1 x 16                                  | 2     |
| 70     | `g_wbs_nv_118`                        | 1 x 16                                  | 2     |
| 72     | `g_nbv_nv_117`                        | 1 x 16                                  | 2     |
| 74     | `g_nbv_nv_118`                        | 1 x 16                                  | 2     |
| 76     | `g_sys_sco_transmit_mode`             | 1 x 8                                   | 1     |
| 77     | `audio_rfu_b1`                        | 1 x 8                                   | 1     |
| 78     | `audio_rfu_b2`                        | 1 x 8                                   | 1     |
| 79     | `audio_rfu_b3`                        | 1 x 8                                   | 1     |
| 80     | `audio_rfu_w`                         | 2 x 32                                  | 8     |
| 88     | `g_sys_sleep_in_standby_supported`    | 1 x 8                                   | 1     |
| 89     | `g_sys_sleep_master_supported`        | 1 x 8                                   | 1     |
| 90     | `g_sys_sleep_slave_supported`         | 1 x 8                                   | 1     |
| 91     | `power_rfu_b1`                        | 1 x 8                                   | 1     |
| 92     | `power_rfu_w`                         | 2 x 32                                  | 8     |
| 100    | `win_ext`                             | 1 x 32                                  | 4     |
| 104    | `edr_tx_edr_delay`                    | 1 x 8                                   | 1     |
| 105    | `edr_rx_edr_delay`                    | 1 x 8                                   | 1     |
| 106    | `tx_delay`                            | 1 x 8                                   | 1     |
| 107    | `rx_delay`                            | 1 x 8                                   | 1     |
| 108    | `bb_rfu_w`                            | 2 x 32                                  | 8     |
| 116    | `agc_mode`                            | 1 x 8                                   | 1     |
| 117    | `diff_or_eq`                          | 1 x 8                                   | 1     |
| 118    | `ramp_mode`                           | 1 x 8                                   | 1     |
| 119    | `modem_rfu_b1`                        | 1 x 8                                   | 1     |
| 120    | `modem_rfu_w`                         | 2 x 32                                  | 8     |
| 128    | `BQB_BitMask_1`                       | 1 x 32                                  | 4     |
| 132    | `BQB_BitMask_2`                       | 1 x 32                                  | 4     |
| 136    | `bt_coex_threshold`                   | 8 x 16                                  | 16    |
| 152    | `other_rfu_w`                         | 6 x 32 (file has 2; zero-fill the rest) | 24    |

Total 176 bytes. The meanings of the fields are not stated anywhere in the source beyond their names; the host only has to copy them.

### 8.9 RF parameters (opcode 0xFCA2, 252 bytes)

Same conventions. The A and B blocks have identical shapes.

| Offset | Key                      | Count x width | Bytes |
| ------ | ------------------------ | ------------- | ----- |
| 0      | `g_GainValue_A`          | 6 x 16        | 12    |
| 12     | `g_ClassicPowerValue_A`  | 10 x 16       | 20    |
| 32     | `g_LEPowerValue_A`       | 16 x 16       | 32    |
| 64     | `g_BRChannelpwrvalue_A`  | 8 x 16        | 16    |
| 80     | `g_EDRChannelpwrvalue_A` | 8 x 16        | 16    |
| 96     | `g_LEChannelpwrvalue_A`  | 8 x 16        | 16    |
| 112    | `g_GainValue_B`          | 6 x 16        | 12    |
| 124    | `g_ClassicPowerValue_B`  | 10 x 16       | 20    |
| 144    | `g_LEPowerValue_B`       | 16 x 16       | 32    |
| 176    | `g_BRChannelpwrvalue_B`  | 8 x 16        | 16    |
| 192    | `g_EDRChannelpwrvalue_B` | 8 x 16        | 16    |
| 208    | `g_LEChannelpwrvalue_B`  | 8 x 16        | 16    |
| 224    | `LE_fix_powerword`       | 1 x 16        | 2     |
| 226    | `Classic_pc_by_channel`  | 1 x 8         | 1     |
| 227    | `LE_pc_by_channel`       | 1 x 8         | 1     |
| 228    | `RF_switch_mode`         | 1 x 8         | 1     |
| 229    | `Data_Capture_Mode`      | 1 x 8         | 1     |
| 230    | `Analog_IQ_Debug_Mode`   | 1 x 8         | 1     |
| 231    | `RF_common_rfu_b3`       | 1 x 8         | 1     |
| 232    | `RF_common_rfu_w`        | 5 x 32        | 20    |

Total 252 bytes.

### 8.10 BD address

The 6 bytes at PSKEY offset 20 are the controller's public BD address, **least significant byte first** (HCI order), that is, the reverse of the printed `XX:XX:XX:XX:XX:XX` form. HCI Read BD_ADDR afterwards returns it in the same order.

Where Linux gets it:

1. **`hciattach_opi`** always uses the address printed in `/sys/class/addr_mgt/addr_bt`, reversed into HCI order. The `device_addr` line of the .ini is parsed but then overwritten.
1. **Armbian's `bt_init.c`** uses, in order: the `bdaddr=` module parameter; else the same `addr_mgt` "bt" address; else the 6 values of the `device_addr` line of the PSKEY .ini, read as the printed form (first value = most significant byte) and reversed. The shipped .ini value is the same on every image, so it is only a last resort.
1. **The `addr_mgt` "bt" address** (Armbian's `sunxi_addr` driver; the Bluetooth service loads it first) comes, unless the device tree sets one, from the SoC: take the 16-byte chip ID (the first four 32-bit words of the H618 SID eFuse, in memory byte order), compute its SHA-256, and use digest bytes 6 to 11 as the printed address, digest byte 6 first. Unlike the Wi-Fi address (digest bytes 0 to 5, with the two low bits of the first byte cleared), nothing is masked. If the chip ID cannot be read, the driver falls back to a time-based random address.

So on Armbian the BD address is a stable per-board value derived from the SoC chip ID. A bare-metal host may use any address; to keep the same identity (and existing pairings) as Linux on the same board, derive it as in item 3. The exact chip ID bytes on the H618 (SID base and offset, and whether the H618 needs a special read sequence) are not covered by these sources: **unverified**. The simplest check is to compare with `/sys/class/addr_mgt/addr_bt` under Armbian.

### 8.11 Which .ini files this board's Linux loads

Both Linux paths load `bt_configure_pskey.ini` and `bt_configure_rf.ini` from the top level of `/lib/firmware`:

1. `hciattach_opi` opens `/lib/firmware/bt_configure_pskey.ini` and `/lib/firmware/bt_configure_rf.ini` by fixed path.
1. Armbian's `bt_init.c` asks the kernel firmware loader for `bt_configure_pskey.ini` and `bt_configure_rf.ini` (so `/lib/firmware/updates/` would win if a copy were there), and only if that fails for `uwe5622/bt_configure_pskey.ini` and `uwe5622/bt_configure_rf.ini`. Armbian's firmware repository has no `uwe5622/` copies, so the top-level files are the ones used.

These are the files at the root of github.com/armbian/firmware (`bt_configure_pskey.ini`, 5284 bytes, and `bt_configure_rf.ini`, 3050 bytes), not anything under `uwe5621ds/`. Neither loader ever looks in `uwe5621ds/` (whose RF files also have different names, such as `bt_configure_rf_marlin3_2.ini`). The root files have exactly the keys and value counts of sections 8.8 and 8.9 (with 2 `other_rfu_w` values) and parse under both sets of rules. That our board's `/lib/firmware` holds these exact files is **unverified**: check the sizes on the board.

### 8.12 After vendor init

Linux then attaches the stock H4 line discipline (`btattach -P h4`; with `hciattach_opi` the same H4 discipline after its init). Nothing Unisoc-specific follows: the Linux Bluetooth core initialises the controller like any other, starting with HCI_Reset (0x0C03) and then the usual reads (Read Local Version Information 0x1001, Read Local Supported Features 0x1003, Read Buffer Size 0x1005, Read BD_ADDR 0x1009, and so on). That sequence is the generic Linux HCI core's, not something these sources define.

HCI_Reset after the vendor init therefore does not undo PSKEY, RF or enable: Armbian's working setup sends it right after them (inferred, **unverified** on our board). Nothing else is needed before inquiry, page scan, LE scanning or ACL: no channel 0 AT command, no extra vendor command, no register write.

### 8.13 Sleep, wakeup and recovery

1. **No Bluetooth-specific sleep handshake.** The Bluetooth "wake chip" and "allow sleep" hooks (`/proc/bluetooth/sleep/btwrite`, which call `marlin_set_wakeup` and `marlin_set_sleep`) return at once without touching the chip in this tree. Chip sleep is only the bus-level mechanism of section 7, so a host that never allows sleep needs nothing here.
1. **BT_WAKEUP_HOST pin.** Only relevant if config word bit 8 is set (section 3.3.1). With the bare-metal config word (bit 8 = 0) the chip does not drive it, and RX is found by polling as for any channel.
1. **PSKEY sleep keys.** The `g_sys_sleep_*` PSKEY keys enable the controller's own low-power modes. Whether they make the controller slower to answer over SDIO is **unverified**; if early tests are flaky, try them at 0.
1. **Suspend-only vendor commands.** On host suspend or shutdown, the Linux driver sends vendor commands so the controller can wake the host on a BLE event ("WoBLE"): 0xFD09 set sleep mode (6 parameter bytes), 0xFD0A add a device to the wake list (10 bytes), 0xFD0D start sleep (no parameters); 0xFD08 is defined but unused. A host that does not suspend never needs them.
1. **Firmware reset.** If the firmware asserts and is booted again, the controller loses PSKEY, RF and enable. Armbian then re-runs the whole vendor init and injects an HCI Hardware Error event (04 10 01 00) into the host stack so that the stack resets and re-reads the controller. A bare-metal host that reboots the firmware must send the vendor init again.

## 9. Verified on the board

Tested on an Orange Pi Zero 2W with Armbian's `wcnmodem.bin` (947,120 bytes) and config word 0x00080811 (packed receive), by `firmware/src/bin/uwe-boot.rs` and, for Bluetooth, `firmware/src/bin/bt-probe.rs`:

1. **Firmware file format.** Armbian's `wcnmodem.bin` is a plain image (it starts `50 0F 1A 00`, not "WCNM" or "WCNE") and is written as it is.
1. **Timing.** 0xF0F0F0F1 appears 61 ms after the CPU is released; 0xF0F0F0FF follows about 120 ms after the config word is written.
1. **Bind verify.** This firmware does not ask for it: the state goes from 0xF0F0F0F2 straight to 0xF0F0F0FF.
1. **CCCR 0x05 polling.** With CCCR 0x04 = 0x03 and the host controller's SDIO interrupt masked, Int Pending reads 0x02 by CMD52 whenever packets wait, and a FIFO read then returns them.
1. **Reply texts.** `at+spatgetcp2info` answers on channel 13 with 128 bytes, the text NUL-padded: `WCN_VER:Platform Version:MARLIN3_19B_W21.05.3~Project Version:sc2355_marlin3_lite_ott~12-15-2021 11:26:33~`. `at+armlog=0` answers `OK`.
1. **Firmware log.** Until `at+armlog=0`, the firmware sends a 1424-byte binary log packet on channel 15 about every 17 ms (each starts `7E 7E 7E 7E` and carries a sequence number). After it, the FIFO stays quiet.

1. **Bluetooth vendor init.** PSKEY (176 bytes), RF (252 bytes) and core enable, built from the root `.ini` files of armbian/firmware and padded as section 8.2 says, each get a Command Complete with status 0; the three take 204 ms together. Nothing was sent before PSKEY.
1. **Bluetooth after init.** HCI_Reset completes with status 0 and does not undo the init. Read Local Version reports HCI and LMP version 9 (Bluetooth 5.0), revision and subversion 0x0400, manufacturer 0x01EC. Read BD_ADDR returns the address put at PSKEY offset 20. A 5 s inquiry with extended results finds a nearby phone, name and RSSI included.
1. **Bluetooth receive framing.** Every reply so far arrived as whole events on channel 17, H4 type byte first, with no padding bytes the stream parser had to drop.

1. **BD address and chip ID.** The 16-byte chip ID Linux hashes is the first 16 bytes of the SID block at 0x03006200 (Linux's `sunxi-sid0` nvmem). On this board Armbian's `/sys/class/addr_mgt/addr_bt` is `BC:75:18:50:4F:DC`, the address the rule in section 8.10 gives from those bytes.
1. **The board's .ini files.** Armbian (community build 26.11.0-trunk.120, kernel 6.18.60) has `/lib/firmware/bt_configure_pskey.ini` (5284 bytes) and `bt_configure_rf.ini` (3050 bytes), byte-identical to the root files of armbian/firmware.
1. **Polling rate.** Polling CCCR 0x05 back to back, with no pause between empty polls, lost a Command Complete in about three of four bring-ups under bt-classic (`firmware/src/bin/bt-host.rs`): the command went out and no event came back. With 1 ms between empty polls, 5 of 5 bring-ups completed. Why it is lost is not known; the 5 ms pause in `bt-probe` never showed it.
1. **Secure Connections Host Support.** Write Secure Connections Host Support (0x0C7A) takes about 1.75 s to complete; every other bring-up command completes within 60 ms.

## 10. Open questions

1. **Empty FIFO reads.** What a FIFO read returns when nothing is pending. The tests so far read only when CCCR 0x05 showed packets waiting, or on a 300 ms tick with no error; the empty case was not inspected.
1. **CCCR 0x05 clearing.** Whether reading it, or draining the FIFO, clears the chip's request.
1. **Chip defaults when config bit 0 = 0** are not documented; always send bit 0 = 1.
1. **State 0xF0F0F0F4 ("SDIO reinit done").** Whether the chip's SDIO slave glitches between 0xF0F0F0F2 and 0xF0F0F0FF; keep to direct-window reads of the sync block during that time, as Linux does. (The poll in `uwe-boot` did so and saw no error.)
1. **Sync block fields at 0x20 - 0x30** are named but never used by the host.
1. **Bluetooth before vendor init.** Whether the controller answers any HCI command before PSKEY, RF and core enable (section 8.4).
1. **Bluetooth RX framing.** Whether the controller ever pads RX payloads or splits one HCI packet across two bus packets (section 8.3). Log raw channel 17 payloads during the first tests.
1. **Core enable reply layout.** Whether offset 6 of its Command Complete is a status or the low byte of a "mode" word (section 8.6).
1. **TX padding tolerance.** Whether the chip accepts command and ACL packets without Linux's 1 - 4 zero pad bytes (section 8.2). Not worth testing unless the padding gets in the way.
