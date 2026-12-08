# UWE5622 host protocol over SDIO

Written from Unisoc's GPL-2.0 Linux driver as a description of the hardware protocol; contains no driver code. It states facts (addresses, values, bit meanings, byte layouts, sequences and timings) so that a host driver can be written from this page alone. Where a fact is inferred rather than stated by the source, or where the source is ambiguous, it is marked **unverified** with the reason.

## Provenance

Unless the second table says otherwise, files are from the Orange Pi kernel tree, branch `orange-pi-6.1-sun50iw9`, commit `71144529b0334d1488624c41d0d3ba0cb03dd4c1`. Paths are below `drivers/net/wireless/uwe5622/`. Function names are given only to say where a fact came from.

| File                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                 | What it contributed                                                                                                                                                             |
| ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| [unisocwcn/platform/wcn_boot.c](https://github.com/orangepi-xunlong/linux-orangepi/blob/71144529b0334d1488624c41d0d3ba0cb03dd4c1/drivers/net/wireless/uwe5622/unisocwcn/platform/wcn_boot.c)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                         | Sync block layout, config word, boot handshake, bind verify, firmware image format, chip ID read                                                                                |
| [unisocwcn/include/uwe562x_glb.h](https://github.com/orangepi-xunlong/linux-orangepi/blob/71144529b0334d1488624c41d0d3ba0cb03dd4c1/drivers/net/wireless/uwe5622/unisocwcn/include/uwe562x_glb.h)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     | Chip addresses, sync states, sleep registers (the header used by the Allwinner build)                                                                                           |
| [unisocwcn/include/uwe5622_glb.h](https://github.com/orangepi-xunlong/linux-orangepi/blob/71144529b0334d1488624c41d0d3ba0cb03dd4c1/drivers/net/wireless/uwe5622/unisocwcn/include/uwe5622_glb.h)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     | UWE5622-specific overrides (sleep status values, sizes)                                                                                                                         |
| [unisocwcn/include/wcn_bus.h](https://github.com/orangepi-xunlong/linux-orangepi/blob/71144529b0334d1488624c41d0d3ba0cb03dd4c1/drivers/net/wireless/uwe5622/unisocwcn/include/wcn_bus.h)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             | Packet header bit layout, vendor IDs                                                                                                                                            |
| [unisocwcn/sdio/sdiohal.h](https://github.com/orangepi-xunlong/linux-orangepi/blob/71144529b0334d1488624c41d0d3ba0cb03dd4c1/drivers/net/wireless/uwe5622/unisocwcn/sdio/sdiohal.h)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                   | SDIO addresses, function 0 vendor registers, block and packet sizes                                                                                                             |
| [unisocwcn/sdio/sdiohal_main.c](https://github.com/orangepi-xunlong/linux-orangepi/blob/71144529b0334d1488624c41d0d3ba0cb03dd4c1/drivers/net/wireless/uwe5622/unisocwcn/sdio/sdiohal_main.c)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                         | Direct window access, FIFO transfers, CMD53 argument, interrupts, abort                                                                                                         |
| [unisocwcn/sdio/sdiohal_common.c](https://github.com/orangepi-xunlong/linux-orangepi/blob/71144529b0334d1488624c41d0d3ba0cb03dd4c1/drivers/net/wireless/uwe5622/unisocwcn/sdio/sdiohal_common.c)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     | Channel to header mapping, end-of-frame marker, TX packing                                                                                                                      |
| [unisocwcn/sdio/sdiohal_tx.c](https://github.com/orangepi-xunlong/linux-orangepi/blob/71144529b0334d1488624c41d0d3ba0cb03dd4c1/drivers/net/wireless/uwe5622/unisocwcn/sdio/sdiohal_tx.c)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             | TX aggregation and padding                                                                                                                                                      |
| [unisocwcn/sdio/sdiohal_rx.c](https://github.com/orangepi-xunlong/linux-orangepi/blob/71144529b0334d1488624c41d0d3ba0cb03dd4c1/drivers/net/wireless/uwe5622/unisocwcn/sdio/sdiohal_rx.c)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             | RX read sizing, RX trailer, RX parsing, polling                                                                                                                                 |
| [unisocwcn/sdio/sdio_v3.c](https://github.com/orangepi-xunlong/linux-orangepi/blob/71144529b0334d1488624c41d0d3ba0cb03dd4c1/drivers/net/wireless/uwe5622/unisocwcn/sdio/sdio_v3.c)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                   | Which operations map to which register accessors                                                                                                                                |
| [unisocwcn/sleep/slp_mgr.c](https://github.com/orangepi-xunlong/linux-orangepi/blob/71144529b0334d1488624c41d0d3ba0cb03dd4c1/drivers/net/wireless/uwe5622/unisocwcn/sleep/slp_mgr.c), [slp_sdio.c](https://github.com/orangepi-xunlong/linux-orangepi/blob/71144529b0334d1488624c41d0d3ba0cb03dd4c1/drivers/net/wireless/uwe5622/unisocwcn/sleep/slp_sdio.c), [slp_sdio.h](https://github.com/orangepi-xunlong/linux-orangepi/blob/71144529b0334d1488624c41d0d3ba0cb03dd4c1/drivers/net/wireless/uwe5622/unisocwcn/sleep/slp_sdio.h), [sdio_int.c](https://github.com/orangepi-xunlong/linux-orangepi/blob/71144529b0334d1488624c41d0d3ba0cb03dd4c1/drivers/net/wireless/uwe5622/unisocwcn/sleep/sdio_int.c), [sdio_int.h](https://github.com/orangepi-xunlong/linux-orangepi/blob/71144529b0334d1488624c41d0d3ba0cb03dd4c1/drivers/net/wireless/uwe5622/unisocwcn/sleep/sdio_int.h) | Sleep and wakeup, host-to-chip and chip-to-host interrupt registers                                                                                                             |
| [unisocwcn/platform/loopcheck.c](https://github.com/orangepi-xunlong/linux-orangepi/blob/71144529b0334d1488624c41d0d3ba0cb03dd4c1/drivers/net/wireless/uwe5622/unisocwcn/platform/loopcheck.c), [wcn_procfs.c](https://github.com/orangepi-xunlong/linux-orangepi/blob/71144529b0334d1488624c41d0d3ba0cb03dd4c1/drivers/net/wireless/uwe5622/unisocwcn/platform/wcn_procfs.c), [wcn_txrx.h](https://github.com/orangepi-xunlong/linux-orangepi/blob/71144529b0334d1488624c41d0d3ba0cb03dd4c1/drivers/net/wireless/uwe5622/unisocwcn/platform/wcn_txrx.h), [wcn_misc.c](https://github.com/orangepi-xunlong/linux-orangepi/blob/71144529b0334d1488624c41d0d3ba0cb03dd4c1/drivers/net/wireless/uwe5622/unisocwcn/platform/wcn_misc.c)                                                                                                                                                  | AT command bytes, debug channel numbers                                                                                                                                         |
| [unisocwcn/Makefile](https://github.com/orangepi-xunlong/linux-orangepi/blob/71144529b0334d1488624c41d0d3ba0cb03dd4c1/drivers/net/wireless/uwe5622/unisocwcn/Makefile), [unisocwcn/Kconfig](https://github.com/orangepi-xunlong/linux-orangepi/blob/71144529b0334d1488624c41d0d3ba0cb03dd4c1/drivers/net/wireless/uwe5622/unisocwcn/Kconfig), [Kconfig](https://github.com/orangepi-xunlong/linux-orangepi/blob/71144529b0334d1488624c41d0d3ba0cb03dd4c1/drivers/net/wireless/uwe5622/Kconfig)                                                                                                                                                                                                                                                                                                                                                                                       | Which build options the Allwinner (Orange Pi) build turns on                                                                                                                    |
| [tty-sdio/tty.h](https://github.com/orangepi-xunlong/linux-orangepi/blob/71144529b0334d1488624c41d0d3ba0cb03dd4c1/drivers/net/wireless/uwe5622/tty-sdio/tty.h), [tty-sdio/tty.c](https://github.com/orangepi-xunlong/linux-orangepi/blob/71144529b0334d1488624c41d0d3ba0cb03dd4c1/drivers/net/wireless/uwe5622/tty-sdio/tty.c)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                       | Bluetooth channels and framing                                                                                                                                                  |
| [unisocwifi/wl_intf.h](https://github.com/orangepi-xunlong/linux-orangepi/blob/71144529b0334d1488624c41d0d3ba0cb03dd4c1/drivers/net/wireless/uwe5622/unisocwifi/wl_intf.h), [unisocwifi/wl_intf.c](https://github.com/orangepi-xunlong/linux-orangepi/blob/71144529b0334d1488624c41d0d3ba0cb03dd4c1/drivers/net/wireless/uwe5622/unisocwifi/wl_intf.c)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                               | Wi-Fi channels, the "fifo_len" comments, TX descriptor fill, LUT index lookup and its reserved range, how data frames are grouped into bus transfers, where RX credits are read |

Wi-Fi (section 11) draws on these files. The Orange Pi ones are at the commit above, below `drivers/net/wireless/uwe5622/unisocwifi/` unless a path says otherwise; the others are pinned to the commit in their URL.

| File                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                            | What it contributed                                                                                                                                                                                    |
| --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| [msg.h](https://github.com/orangepi-xunlong/linux-orangepi/blob/71144529b0334d1488624c41d0d3ba0cb03dd4c1/drivers/net/wireless/uwe5622/unisocwifi/msg.h), [cmdevt.h](https://github.com/orangepi-xunlong/linux-orangepi/blob/71144529b0334d1488624c41d0d3ba0cb03dd4c1/drivers/net/wireless/uwe5622/unisocwifi/cmdevt.h), [cmdevt.c](https://github.com/orangepi-xunlong/linux-orangepi/blob/71144529b0334d1488624c41d0d3ba0cb03dd4c1/drivers/net/wireless/uwe5622/unisocwifi/cmdevt.c)                                                                                                                                                                                                                                                                                                                           | Common byte, command header, command and event IDs, payload layouts, reply matching, status codes, timeouts, event handling                                                                            |
| [api_version.c](https://github.com/orangepi-xunlong/linux-orangepi/blob/71144529b0334d1488624c41d0d3ba0cb03dd4c1/drivers/net/wireless/uwe5622/unisocwifi/api_version.c), [version.h](https://github.com/orangepi-xunlong/linux-orangepi/blob/71144529b0334d1488624c41d0d3ba0cb03dd4c1/drivers/net/wireless/uwe5622/unisocwifi/version.h)                                                                                                                                                                                                                                                                                                                                                                                                                                                                        | SYNC_VERSION payload and the host's API version table                                                                                                                                                  |
| [rf_marlin3.c](https://github.com/orangepi-xunlong/linux-orangepi/blob/71144529b0334d1488624c41d0d3ba0cb03dd4c1/drivers/net/wireless/uwe5622/unisocwifi/rf_marlin3.c), [rf_marlin3.h](https://github.com/orangepi-xunlong/linux-orangepi/blob/71144529b0334d1488624c41d0d3ba0cb03dd4c1/drivers/net/wireless/uwe5622/unisocwifi/rf_marlin3.h)                                                                                                                                                                                                                                                                                                                                                                                                                                                                    | Wi-Fi .ini parsing, DOWNLOAD_INI section layouts and CRC                                                                                                                                               |
| [main.c](https://github.com/orangepi-xunlong/linux-orangepi/blob/71144529b0334d1488624c41d0d3ba0cb03dd4c1/drivers/net/wireless/uwe5622/unisocwifi/main.c), [wl_core.c](https://github.com/orangepi-xunlong/linux-orangepi/blob/71144529b0334d1488624c41d0d3ba0cb03dd4c1/drivers/net/wireless/uwe5622/unisocwifi/wl_core.c), [wl_core.h](https://github.com/orangepi-xunlong/linux-orangepi/blob/71144529b0334d1488624c41d0d3ba0cb03dd4c1/drivers/net/wireless/uwe5622/unisocwifi/wl_core.h), [sprdwl.h](https://github.com/orangepi-xunlong/linux-orangepi/blob/71144529b0334d1488624c41d0d3ba0cb03dd4c1/drivers/net/wireless/uwe5622/unisocwifi/sprdwl.h)                                                                                                                                                      | Bring-up order, MAC address choice, size limits, interface open and close, the TX entry point and checksum offload features                                                                            |
| [cfg80211.c](https://github.com/orangepi-xunlong/linux-orangepi/blob/71144529b0334d1488624c41d0d3ba0cb03dd4c1/drivers/net/wireless/uwe5622/unisocwifi/cfg80211.c), [cfg80211.h](https://github.com/orangepi-xunlong/linux-orangepi/blob/71144529b0334d1488624c41d0d3ba0cb03dd4c1/drivers/net/wireless/uwe5622/unisocwifi/cfg80211.h), [reg_domain.c](https://github.com/orangepi-xunlong/linux-orangepi/blob/71144529b0334d1488624c41d0d3ba0cb03dd4c1/drivers/net/wireless/uwe5622/unisocwifi/reg_domain.c), [dbg_ini_util.c](https://github.com/orangepi-xunlong/linux-orangepi/blob/71144529b0334d1488624c41d0d3ba0cb03dd4c1/drivers/net/wireless/uwe5622/unisocwifi/dbg_ini_util.c)                                                                                                                          | AP start, beacon template, keys, cipher mapping, regulatory rules, capabilities the host advertises                                                                                                    |
| [txrx.c](https://github.com/orangepi-xunlong/linux-orangepi/blob/71144529b0334d1488624c41d0d3ba0cb03dd4c1/drivers/net/wireless/uwe5622/unisocwifi/txrx.c), [tx_msg.c](https://github.com/orangepi-xunlong/linux-orangepi/blob/71144529b0334d1488624c41d0d3ba0cb03dd4c1/drivers/net/wireless/uwe5622/unisocwifi/tx_msg.c), [tx_msg.h](https://github.com/orangepi-xunlong/linux-orangepi/blob/71144529b0334d1488624c41d0d3ba0cb03dd4c1/drivers/net/wireless/uwe5622/unisocwifi/tx_msg.h), [qos.c](https://github.com/orangepi-xunlong/linux-orangepi/blob/71144529b0334d1488624c41d0d3ba0cb03dd4c1/drivers/net/wireless/uwe5622/unisocwifi/qos.c)                                                                                                                                                                | TX descriptor, alignment pad, special frames sent as commands, credits and colors, TX timeouts, which frames use channel 10, TID mapping, batching, when data is held back, transmit Block Ack trigger |
| [rx_msg.c](https://github.com/orangepi-xunlong/linux-orangepi/blob/71144529b0334d1488624c41d0d3ba0cb03dd4c1/drivers/net/wireless/uwe5622/unisocwifi/rx_msg.c), [rx_msg.h](https://github.com/orangepi-xunlong/linux-orangepi/blob/71144529b0334d1488624c41d0d3ba0cb03dd4c1/drivers/net/wireless/uwe5622/unisocwifi/rx_msg.h), [mm.c](https://github.com/orangepi-xunlong/linux-orangepi/blob/71144529b0334d1488624c41d0d3ba0cb03dd4c1/drivers/net/wireless/uwe5622/unisocwifi/mm.c), [reorder.c](https://github.com/orangepi-xunlong/linux-orangepi/blob/71144529b0334d1488624c41d0d3ba0cb03dd4c1/drivers/net/wireless/uwe5622/unisocwifi/reorder.c), [work.c](https://github.com/orangepi-xunlong/linux-orangepi/blob/71144529b0334d1488624c41d0d3ba0cb03dd4c1/drivers/net/wireless/uwe5622/unisocwifi/work.c) | RX dispatch, RX descriptor, packed RX, Block Ack handling, deferred commands                                                                                                                           |
| [unisocwifi/Makefile](https://github.com/orangepi-xunlong/linux-orangepi/blob/71144529b0334d1488624c41d0d3ba0cb03dd4c1/drivers/net/wireless/uwe5622/unisocwifi/Makefile), [unisocwifi/Kconfig](https://github.com/orangepi-xunlong/linux-orangepi/blob/71144529b0334d1488624c41d0d3ba0cb03dd4c1/drivers/net/wireless/uwe5622/unisocwifi/Kconfig), [uwe5622/Makefile](https://github.com/orangepi-xunlong/linux-orangepi/blob/71144529b0334d1488624c41d0d3ba0cb03dd4c1/drivers/net/wireless/uwe5622/Makefile)                                                                                                                                                                                                                                                                                                    | Wi-Fi build options, firmware path                                                                                                                                                                     |
| [unisocwcn/platform/wcn_boot.c](https://github.com/orangepi-xunlong/linux-orangepi/blob/71144529b0334d1488624c41d0d3ba0cb03dd4c1/drivers/net/wireless/uwe5622/unisocwcn/platform/wcn_boot.c), [loopcheck.c](https://github.com/orangepi-xunlong/linux-orangepi/blob/71144529b0334d1488624c41d0d3ba0cb03dd4c1/drivers/net/wireless/uwe5622/unisocwcn/platform/loopcheck.c), [wcn_procfs.c](https://github.com/orangepi-xunlong/linux-orangepi/blob/71144529b0334d1488624c41d0d3ba0cb03dd4c1/drivers/net/wireless/uwe5622/unisocwcn/platform/wcn_procfs.c)                                                                                                                                                                                                                                                        | Powering Wi-Fi on, when the .ini is downloaded, antenna count, how the host asserts the firmware                                                                                                       |
| [orangepi-build linux-6.1-sun50iw9-next.config](https://github.com/orangepi-xunlong/orangepi-build/blob/7f24222b928eab94780f2af03289ce527e07241e/external/config/kernel/linux-6.1-sun50iw9-next.config)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                         | Kernel options for this tree (`UNISOC_WIFI_PS=y`, `AW_WIFI_DEVICE_UWE5622=y`)                                                                                                                          |
| [armbian/uwe5622 Makefile](https://github.com/armbian/uwe5622/blob/5c07ece40fdb6868fc6e013afb24c9fd02a3fb46/Makefile), [unisocwifi/Makefile](https://github.com/armbian/uwe5622/blob/5c07ece40fdb6868fc6e013afb24c9fd02a3fb46/unisocwifi/Makefile)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                              | How Armbian's copy of the driver differs in build options and firmware path                                                                                                                            |
| [armbian/firmware uwe5622/wifi_2355b001_1ant.ini](https://github.com/armbian/firmware/blob/85521a44f05d300b70f1e48e3dbda3c03f0a4231/uwe5622/wifi_2355b001_1ant.ini), [wifi_2355b001_1ant.ini](https://github.com/armbian/firmware/blob/85521a44f05d300b70f1e48e3dbda3c03f0a4231/wifi_2355b001_1ant.ini)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                         | Text format and value counts only; no values are reproduced here                                                                                                                                       |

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

The "fifo_len = 8" notes are comments on the Wi-Fi port choice in `wl_intf.h` ("use port 10 because fifo_len = 8", and the same for 24); they imply that the chip's per-channel FIFOs differ in length and that 10 and 24 have 8 entries, but not what an entry is (a packet, a transfer or a buffer). Whether a host can overrun channel 10 by sending more than 8 transfers before the firmware drains them is **unverified**; Linux normally puts all queued data frames in one transfer (11.8.6).

Other channel numbers are unused in this tree. A comment in `wl_intf.c` describes an older scheme (type 3 for Wi-Fi, different port numbers); it does not match what the SDIO layer actually sends and should be ignored.

Bluetooth framing: H4 packets (packet-type byte first), with command and ACL packets zero-padded on TX. Details in section 8.

Wi-Fi framing: after the 4-byte bus header, a command, reply or event starts with a 12-byte header (1 byte "common", 1 byte ID, 16-bit LE length that includes the header, 32-bit LE millisecond time, 1 signed byte status, 1 byte response count, 2 reserved bytes); data uses an 11-byte descriptor instead. Details in section 11.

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
1. **SDIO clock.** At 25 MHz (default speed, the module clock from PLL_PERI0) the chip boots and moves data as at 12 MHz, faster: wifi-net's TCP rates go from 23 and 33 Mbit/s to 36 and 39. High speed (CCCR 0x13 EHS set, 50 MHz) also boots, but was no faster and stalled up to 0.4 s once.
1. **AP channel and band.** A beacon template without HT, VHT or WMM elements is enough: on 2.4 GHz a Windows station joins as 802.11n at 72.2 Mbit/s, and on 5 GHz channel 36 (template with OFDM rates only and no ERP element, SET_REGDOM with a 5150 - 5250 MHz rule and country `CA`) as 802.11ac at 433.3 Mbit/s, so the firmware adds those abilities itself. On 5 GHz TCP runs at 42 Mbit/s to the board and 68 from it (SDIO at 25 MHz).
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
1. **Wi-Fi AP SME.** Whether our firmware sets GET_INFO fw_capa bit 3 (section 11.4.3). The AP design of section 11 assumes it does; without it the host would have to handle Authentication and Association frames itself.
1. **Wi-Fi probe responses.** Whether the firmware answers probe requests from the beacon template on its own (section 11.5.2).
1. **SET_REGDOM.** Whether the firmware needs it before START_AP, and whether it reads exactly N x 28 bytes of rules (section 11.4.4).
1. **Wi-Fi .ini on the board.** Whether the board's Linux has `/lib/firmware/wifi_2355b001_1ant.ini` (or the `uwe5622/` one) byte-identical to armbian/firmware, and what DOWNLOAD_INI replies with if section 3 is left out (section 11.4.2).
1. **Wi-Fi credits.** The credit_capa our firmware reports, and whether credits arrive before the first data frame (section 11.8.4).
1. **Channel 10 limits.** What the "fifo_len = 8" of channel 10 counts, whether a host may have more than 8 single-packet data transfers outstanding, whether a bus len rounded up to 4 is accepted, and whether the firmware relies on the transmit Block Ack session Linux requests after 10 frames (sections 5, 11.8.1, 11.8.6, 11.8.8).
1. **Special frames on the data channel.** Whether EAPOL, ARP and DHCP work on channel 10, or must go through TX_DATA (section 11.7.2).
1. **Station event order.** Which of NEW_STATION and STA_LUT_INDEX comes first (section 11.6.2).
1. **Block Ack reject.** What the firmware does when the host rejects or ignores an ADDBA request (section 11.10).
1. **Packed RX stride.** The 28 added in the packed-frame step of section 11.9; check against a real packed message.
1. **FW_PWR_DOWN with no answer.** Whether the firmware stays awake if the host never answers, or answers 0 (section 11.11.1).

## 11. Wi-Fi

This section covers what a host needs to run the chip as an access point (AP). The Linux driver (`sprdwl_ng`) also does station, P2P, scanning, scheduled scan, NAN, TDLS, roaming offload, RTT, IBSS and RF test ("NPI") work through the same command set; those IDs are listed in 11.3 but their payloads are not described. Sources are in the Wi-Fi table of the Provenance section.

### 11.1 Layers and channels

1. Every Wi-Fi message is one bus packet (section 4): the 4-byte bus header, then the Wi-Fi message. The bus header's len is the Wi-Fi message length.
1. Host to chip: commands on TX channel 8, data on TX channel 10.
1. Chip to host: command replies and events on RX channel 22, data on RX channel 24, a firmware packet log on RX channel 23 (debug only; a host can drop it).
1. The host classifies each received message by the type bits of its first byte (11.2.1), not by the channel it arrived on. Linux runs all three RX channels through the same dispatcher.
1. Powering Wi-Fi on once the firmware runs puts nothing on the bus (`start_marlin` for the Wi-Fi subsystem only does bookkeeping, as for Bluetooth in section 8.4). The first Wi-Fi bytes the chip sees are the SYNC_VERSION command (11.4.1).
1. Commands get replies (11.2.3); data is paced by credits (11.8.4). There is no other acknowledgement.

### 11.2 Message header

#### 11.2.1 The common byte

Byte 0 of every command, reply and event:

| Bits | Field  | Meaning                                                                                                                                                               |
| ---- | ------ | --------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 2:0  | type   | 0 command (host to chip) or command reply (chip to host); 1 event; 2 data (TX); 3 received data with an RX descriptor (11.9); 4 PCIe address (not SDIO); 5 packet log |
| 3    | resume | Called the "resume bit". The host sends 0. On RX Linux reads it only for wakeup statistics                                                                            |
| 4    | rsp    | In a command: 1 = the host wants a reply. Linux sets 1 on every command                                                                                               |
| 7:5  | ctx_id | Interface context the message belongs to (0 - 2). Assigned by the firmware at OPEN (11.4.5)                                                                           |

The TX data descriptor (11.8.2) and the RX descriptor (11.9) use byte 0 differently, but the type is always in bits 2:0.

#### 11.2.2 Command, reply and event header (12 bytes)

| Offset | Size | Field   | Meaning                                                                                                                               |
| ------ | ---- | ------- | ------------------------------------------------------------------------------------------------------------------------------------- |
| 0      | 1    | common  | Type 0 for commands and replies, 1 for events                                                                                         |
| 1      | 1    | id      | Command ID (0 - 127) or event ID (0x80 - 0xFF), 11.3                                                                                  |
| 2      | 2    | len     | LE16 length of the whole message **including** these 12 bytes                                                                         |
| 4      | 4    | mstime  | LE32 host time in milliseconds when the command was built. The firmware copies it into the reply; the host uses it to match the reply |
| 8      | 1    | status  | Signed. 0 in commands; the firmware's result in replies (11.2.3)                                                                      |
| 9      | 1    | rsp_cnt | Set by the firmware: a running count of replies and events; 0 means old firmware. The check Linux had for it is compiled out          |
| 10     | 2    | -       | Reserved, 0                                                                                                                           |
| 12     | n    | payload | Command-specific. "Payload" below always means the bytes after this header                                                            |

Size limits Linux uses: a command message up to 1596 bytes; a reply or event up to 1092 bytes (a received message claiming more than 2048 is treated as corrupt); a data TX message up to 1672 bytes; data RX up to 1676 (the bus maximum).

#### 11.2.3 Replies, matching and timeouts

1. One command is outstanding at a time. The host sends it, then waits for a type 0 message on RX channel 22.
1. A reply is accepted only if the host has no reply yet for the current command, its mstime equals the mstime sent and its ID equals the command's. Anything else is discarded.
1. Received replies and events are dropped if ctx_id is above 2, and replies if the ID is above 85 or the length above 2048.
1. Timeouts: 3000 ms for most commands, 5500 ms for DISCONNECT, 9000 ms for SCAN. When a reply does not come, Linux asserts the firmware (11.11.4), except for CLOSE.
1. Linux treats any matched reply as success and largely ignores the status byte; it hands the payload to the caller. The one exception: a DOWNLOAD_INI reply with status -9, -10 or -11 makes Linux assert the firmware.
1. Linux holds commands in its send queue for at most 3000 ms and data for at most 4000 ms; anything older is dropped unsent.

| Status | Meaning                          |
| ------ | -------------------------------- |
| 0      | OK                               |
| -1     | Argument error                   |
| -2     | Get result error                 |
| -3     | Execution error                  |
| -4     | Allocation failure               |
| -5     | Wrong Wi-Fi mode                 |
| -6     | Generic error                    |
| -7     | Cannot execute now               |
| -8     | Not supported                    |
| -9     | CRC error (DOWNLOAD_INI)         |
| -10    | Bad section index (DOWNLOAD_INI) |
| -11    | Length error (DOWNLOAD_INI)      |
| -127   | Other                            |

#### 11.2.4 Events

Events are type 1 messages with the same 12-byte header and an ID of 0x80 or above. They are not replies: the host does not match them to a command and never acknowledges them at this level. A few need a command in answer; that is noted where each is described.

### 11.3 Command and event IDs

Commands (host to chip). The "Where" column points to the subsection for those an AP host uses.

| ID  | Name               | Where   | ID  | Name                    | Where      |
| --- | ------------------ | ------- | --- | ----------------------- | ---------- |
| 0   | ERR                | -       | 33  | NPI_MSG                 | RF test    |
| 1   | GET_INFO           | 11.4.3  | 34  | NPI_GET                 | RF test    |
| 2   | SET_REGDOM         | 11.4.4  | 35  | ASSERT                  | 11.11.4    |
| 3   | OPEN               | 11.4.5  | 36  | FLUSH_SDIO              | -          |
| 4   | CLOSE              | 11.4.5  | 37  | ADD_TX_TS               | WMM-AC     |
| 5   | POWER_SAVE         | 11.11.2 | 38  | DEL_TX_TS               | WMM-AC     |
| 6   | SET_PARAM          | 11.5.4  | 39  | MULTICAST_FILTER        | -          |
| 7   | SET_CHANNEL        | 11.5.2  | 40  | ADDBA_REQ               | 11.10      |
| 8   | REQ_LTE_CONCUR     | -       | 41  | DELBA_REQ               | 11.10      |
| 9   | SYNC_VERSION       | 11.4.1  | 56  | LLSTAT                  | statistics |
| 10  | CONNECT            | station | 57  | CHANGE_BSS_IBSS_MODE    | IBSS       |
| 11  | SCAN               | station | 58  | IBSS_JOIN               | IBSS       |
| 12  | SCHED_SCAN         | station | 59  | SET_IBSS_ATTR           | IBSS       |
| 13  | DISCONNECT         | station | 60  | IBSS_LEAVE              | IBSS       |
| 14  | KEY                | 11.7.1  | 61  | IBSS_VSIE_SET           | IBSS       |
| 15  | SET_PMKSA          | station | 62  | IBSS_VSIE_DELETE        | IBSS       |
| 16  | GET_STATION        | 11.5.4  | 63  | IBSS_SET_PS             | IBSS       |
| 17  | START_AP           | 11.5.2  | 64  | RND_MAC                 | station    |
| 18  | DEL_STATION        | 11.6.3  | 65  | GSCAN                   | station    |
| 19  | SET_BLACKLIST      | 11.5.4  | 66  | RTT                     | RTT        |
| 20  | SET_WHITELIST      | 11.5.4  | 67  | NAN                     | NAN        |
| 21  | TX_MGMT            | P2P     | 68  | BA                      | 11.10      |
| 22  | REGISTER_FRAME     | 11.6.4  | 69  | SET_PROTECT_MODE        | -          |
| 23  | REMAIN_CHAN        | P2P     | 70  | GET_PROTECT_MODE        | -          |
| 24  | CANCEL_REMAIN_CHAN | P2P     | 71  | SET_MAX_CLIENTS_ALLOWED | 11.5.4     |
| 25  | SET_IE             | 11.5.1  | 72  | TX_DATA                 | 11.8.3     |
| 26  | NOTIFY_IP_ACQUIRED | 11.11.5 | 73  | NAN_DATA_PATH           | NAN        |
| 27  | SET_CQM            | station | 74  | SET_TLV                 | -          |
| 28  | SET_ROAM_OFFLOAD   | station | 75  | RSSI_MONITOR            | station    |
| 29  | SET_MEASUREMENT    | station | 76  | DOWNLOAD_INI            | 11.4.2     |
| 30  | SET_QOS_MAP        | station | 77  | RADAR_DETECT            | DFS        |
| 31  | TDLS               | TDLS    | 78  | HANG_RECEIVED           | 11.11.3    |
| 32  | 11V                | station | 79  | RESET_BEACON            | 11.5.3     |
|     |                    |         | 80  | VOWIFI_DATA_PROTECT     | -          |
|     |                    |         | 83  | SET_WOWLAN              | suspend    |
|     |                    |         | 84  | PACKET_OFFLOAD          | -          |

IDs 42 - 55, 81, 82 and 85 are not defined.

Events (chip to host):

| ID   | Name                | Where or payload                                                   |
| ---- | ------------------- | ------------------------------------------------------------------ |
| 0x80 | CONNECT             | station                                                            |
| 0x81 | DISCONNECT          | station; LE16 reason                                               |
| 0x82 | SCAN_DONE           | station                                                            |
| 0x83 | MGMT_FRAME          | 11.6.4                                                             |
| 0x84 | MGMT_TX_STATUS      | P2P, result of TX_MGMT                                             |
| 0x85 | REMAIN_CHAN_EXPIRED | P2P                                                                |
| 0x86 | MIC_FAIL            | TKIP MIC failure: key ID u8, multicast flag u8                     |
| 0x88 | GSCAN_FRAME         | station                                                            |
| 0x89 | RSSI_MONITOR        | station                                                            |
| 0x90 | COEX_BT_ON_OFF      | 11.11.5                                                            |
| 0xA0 | NEW_STATION         | 11.6.1                                                             |
| 0xA1 | RADAR_DETECTED      | DFS                                                                |
| 0xB0 | CQM                 | station                                                            |
| 0xB1 | MEASUREMENT         | station                                                            |
| 0xB2 | TDLS                | TDLS                                                               |
| 0xB3 | SDIO_FLOWCON        | 11.8.4                                                             |
| 0xE0 | SDIO_SEQ_NUM        | Linux ignores it                                                   |
| 0xF2 | RTT                 | RTT                                                                |
| 0xF3 | BA                  | 11.10                                                              |
| 0xF4 | NAN                 | NAN                                                                |
| 0xF5 | STA_LUT_INDEX       | 11.6.2                                                             |
| 0xF6 | HANG_RECOVERY       | 11.11.3                                                            |
| 0xF7 | THERMAL_WARN        | 11.11.3                                                            |
| 0xF8 | SUSPEND_RESUME      | 11.11.2                                                            |
| 0xF9 | WFD_MIB_CNT         | Wi-Fi Display statistics                                           |
| 0xFA | FW_PWR_DOWN         | 11.11.1                                                            |
| 0xFB | CHAN_CHANGED        | The firmware moved the AP: initiator u8 (1 = firmware), channel u8 |

### 11.4 Bring-up

After the firmware has booted (section 3), Linux brings Wi-Fi up in this order:

1. SYNC_VERSION (11.4.1).
1. DOWNLOAD_INI, sections 1, 2 and, if present, 3 (11.4.2). On Allwinner boards the "is the INI needed" check always says yes, so this runs at every start.
1. GET_INFO (11.4.3).
1. Linux registers the wireless device. If the firmware reports 802.11d support (GET_INFO fw_std bit 0), the kernel's regulatory code then triggers SET_REGDOM (11.4.4).
1. OPEN (11.4.5) when a network interface is brought up. Linux creates a station interface at boot; hostapd turns it into an AP by changing its type, which Linux carries out as CLOSE (old mode) then OPEN (mode 2).
1. AP start: SET_IE and START_AP (11.5).

Everything here is a command with a reply, one at a time on channel 8.

#### 11.4.1 SYNC_VERSION (9)

Exchanges API version tables so both sides know which messages the other understands. Payload, 260 bytes:

| Offset | Size | Meaning                                                                                                  |
| ------ | ---- | -------------------------------------------------------------------------------------------------------- |
| 0      | 4    | LE32 main version. The host sends 1                                                                      |
| 4      | 256  | One byte per message ID 0 - 255 (commands and events): the host's version of that message, 0 = not known |

The host's table has 1 at IDs 0 - 41, 56 - 80, 84, 0x80 - 0x86, 0x88, 0x89, 0xA0, 0xA1, 0xB0 - 0xB3, 0xE0 and 0xF2 - 0xF8, and 0 everywhere else (including 0x90 and 0xF9 - 0xFB, which the host nevertheless handles).

The reply payload has the same layout with the firmware's versions. Before sending any later command, Linux checks that both sides' versions for that ID are non-zero and either equal or a pair it knows to be compatible; otherwise it refuses to send. Every message in this tree is at version 1, so in practice the check is "the firmware knows this ID". A bare-metal host can send the table above and log any ID where the firmware's byte differs.

#### 11.4.2 DOWNLOAD_INI (76)

Sends the board's RF calibration and configuration, read from a text .ini file, in up to three sections: one command per section, each waiting for its reply. Payload:

| Offset | Size | Meaning                                     |
| ------ | ---- | ------------------------------------------- |
| 0      | 1    | Section number: 1, 2 or 3                   |
| 1      | 3    | 0                                           |
| 4      | n    | Section data (layouts below)                |
| 4 + n  | 2    | LE16 CRC over the n section data bytes only |

CRC: CRC-16/MODBUS, that is the reflected polynomial 0xA001 (0x8005 bit-reversed), initial value 0xFFFF, no final XOR. Check value for the ASCII string `123456789`: 0x4B37. (Linux computes it with a 16-entry nibble table; any correct implementation gives the same result.)

A reply status of -9 (CRC), -10 (section index) or -11 (length) means the firmware rejected the section; Linux then asserts the firmware. Section 3 is sent only if the file has an `rf_config` line with at least one value.

##### File name and location

The file is `wifi_<chip id>_<antennas>ant.ini`: the chip ID as 8 lowercase hex digits, then the antenna count, which is 1 for M3L in the chip-ID build. For this chip (ID 0x2355B001) that is `wifi_2355b001_1ant.ini`. The Orange Pi build reads it from `/lib/firmware/`, Armbian's copy of the driver from `/lib/firmware/uwe5622/`. In armbian/firmware the real file is `uwe5622/wifi_2355b001_1ant.ini` (6703 bytes); the root `wifi_2355b001_1ant.ini` is a symbolic link to it.

##### File format

The parser is line based and ignores what it does not recognise:

1. Lines end at CR, LF or NUL. Lines shorter than 5 characters are skipped.
1. The key starts with a letter or underscore (or a digit, for keys like `2G_Channel_Chain0`) and runs over letters, digits, `_` and `-` (so `ex-Fem_and_ex-LNA_param_setup` is one key). Unknown keys, and bracketed headers like `[Section 3: Board Config TPC]`, are ignored.
1. Values follow `=`, separated by commas or spaces. Each is parsed like C `strtol` with base 0: decimal, `0x` hex, or a leading `0` for octal. `#` ends the line.
1. Values fill the key's field in order, at the field's element width (1, 2 or 4 bytes, little-endian). Each key has a fixed number of elements (the layouts below); Armbian's file supplies exactly that many for every key it has. Keys missing from the file leave zeros.

The file's own headers (`[Section 1: Version]` to `[Section 14: rf_tlv_config]`) do not correspond to the three download sections; the key alone decides where a value goes.

##### Download section 1 (328 bytes)

| Offset    | Size | Key                                                                                                                                                     | Element                                                               |
| --------- | ---- | ------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------- |
| 0         | 2    | `Major`                                                                                                                                                 | u16                                                                   |
| 2         | 2    | `Minor`                                                                                                                                                 | u16                                                                   |
| 4         | 2    | `Calib_Bypass`                                                                                                                                          | u16                                                                   |
| 6         | 1    | `TxChain_Mask`                                                                                                                                          | u8                                                                    |
| 7         | 1    | `RxChain_Mask`                                                                                                                                          | u8                                                                    |
| 8         | 8    | `DPD_LUT_idx`                                                                                                                                           | 8 x u8                                                                |
| 16        | 16   | `TPC_Goal_Chain0`                                                                                                                                       | 8 x u16                                                               |
| 32        | 16   | `TPC_Goal_Chain1`                                                                                                                                       | 8 x u16                                                               |
| 48        | 32   | `Chain0_LUT_0` - `Chain0_LUT_7`, 4 bytes each in key order                                                                                              | RF gain index u8, PA bias index u8, DVGA offset s8, residual error s8 |
| 80        | 32   | `Chain1_LUT_0` - `Chain1_LUT_7`                                                                                                                         | Same                                                                  |
| 112       | 14   | `2G_Channel_Chain0`                                                                                                                                     | 14 x s8                                                               |
| 126       | 14   | `2G_Channel_Chain1`                                                                                                                                     | 14 x s8                                                               |
| 140       | 25   | `5G_Channel_Chain0`                                                                                                                                     | 25 x s8                                                               |
| 165       | 25   | `5G_Channel_Chain1`                                                                                                                                     | 25 x s8                                                               |
| 190       | 2    | -                                                                                                                                                       | 0                                                                     |
| 192       | 4    | `11b_Power`                                                                                                                                             | 4 x u8                                                                |
| 196       | 8    | `11ag_Power`                                                                                                                                            | 8 x u8                                                                |
| 204       | 17   | `11n_Power`                                                                                                                                             | 17 x u8                                                               |
| 221       | 20   | `11ac_Power`                                                                                                                                            | 20 x u8                                                               |
| 241       | 3    | -                                                                                                                                                       | 0                                                                     |
| 244 - 251 | 8    | `Green_WIFI_offset`, `HT40_Power_offset`, `VHT40_Power_offset`, `VHT80_Power_offset`, `SAR_Power_offset`, `Mean_Power_offset`, `TPC_mode`, `MAGIC_word` | One s8 each, in that order                                            |
| 252       | 4    | `reg_domain1`                                                                                                                                           | u32                                                                   |
| 256       | 4    | `reg_domain2`                                                                                                                                           | u32                                                                   |
| 260       | 39   | `BW20M`                                                                                                                                                 | 39 x u8                                                               |
| 299       | 21   | `BW40M`                                                                                                                                                 | 21 x u8                                                               |
| 320       | 6    | `BW80M`                                                                                                                                                 | 6 x u8                                                                |
| 326       | 2    | -                                                                                                                                                       | 0                                                                     |

Armbian's file has no `TPC_mode` or `MAGIC_word` line, so those stay 0.

##### Download section 2 (1464 bytes)

| Offset | Size | Key                                                                                                                                                                                                                                                                                                                   | Element                    |
| ------ | ---- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------- |
| 0      | 624  | `Chain0_<ch>`, 39 rows                                                                                                                                                                                                                                                                                                | Each row 16 x s8           |
| 624    | 624  | `Chain1_<ch>`, 39 rows                                                                                                                                                                                                                                                                                                | Each row 16 x s8           |
| 1248   | 1    | `DFS_switch`                                                                                                                                                                                                                                                                                                          | u8                         |
| 1249   | 1    | `power_save_switch`                                                                                                                                                                                                                                                                                                   | u8                         |
| 1250   | 1    | `ex-Fem_and_ex-LNA_param_setup`                                                                                                                                                                                                                                                                                       | u8                         |
| 1251   | 1    | `rssi_report_diff`                                                                                                                                                                                                                                                                                                    | s8                         |
| 1252   | 64   | `address`                                                                                                                                                                                                                                                                                                             | 16 x u32 (debug registers) |
| 1316   | 64   | `value`                                                                                                                                                                                                                                                                                                               | 16 x u32                   |
| 1380   | 84   | Coexistence, one u32 each in this order: `bt_performance_cfg0`, `bt_performance_cfg1`, `wifi_performance_cfg0`, `wifi_performance_cfg2`, `strategy_cfg0` - `strategy_cfg2`, `compatibility_cfg0`, `compatibility_cfg1`, `ant_cfg0`, `ant_cfg1`, `isolation_cfg0`, `isolation_cfg1`, `reserved_cfg0` - `reserved_cfg7` | 21 x u32                   |

TX scale rows: `<ch>` is a channel number, and row r sits at offset 16r of its chain's block, with r from this order: channels 1 - 14 are rows 0 - 13, then 36, 40, 44, 48, 52, 56, 60, 64, 100, 104, 108, 112, 116, 120, 124, 128, 132, 136, 140, 144, 149, 153, 157, 161, 165 are rows 14 - 38. There is no `wifi_performance_cfg1`; the fourth coexistence word is keyed `wifi_performance_cfg2`.

The section 2 command is 12 + 4 + 1464 + 2 = 1482 bytes, inside the 1596-byte command limit.

##### Download section 3 (up to 1500 bytes)

The values of the `rf_config` key, one byte each, as many as the line has (Armbian's file has 14).

#### 11.4.3 GET_INFO (1)

Request payload: TLVs, each LE16 type, LE16 length, value. Linux sends these two, in this order (10 bytes):

| Type | Length | Value  | Meaning                                                                                                                                                                                                                                                                                                                           |
| ---- | ------ | ------ | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 2    | 1      | 0 or 1 | "AP version": 1 tells the firmware the host is a debug build. Linux sends 1 unless built as a "user" variant. The source's comment on this TLV says it tells the firmware to "use more CP2 buffer"; what changes in the firmware is not stated (**unverified**). Armbian's build on this board does not send it (observed, below) |
| 1    | 1      | 1      | "4-byte alignment": tells the firmware the host puts a 3-byte pad before each TX data descriptor (11.8.1)                                                                                                                                                                                                                         |

(Type 5, "credits via RX data", is sent only over USB.)

Observed on the board (Armbian, kernel 6.18, traced at the SDIO layer): Linux sends a 6-byte payload, `01 00 01 00 01 00`: TLV type 1 with value 1, then one zero byte, and no type 2. A bare-metal host that sends exactly these bytes brings the AP up and passes data normally.

Reply payload. Each part after offset 24 is read only if the reply is long enough:

| Offset | Size | Field             | Meaning                                                                                                                                                                                                                                                                                                                                                                                                                                                                                         |
| ------ | ---- | ----------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 0      | 4    | chip_model        | LE32                                                                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| 4      | 4    | chip_version      | LE32                                                                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| 8      | 4    | fw_version        | LE32                                                                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| 12     | 4    | fw_std            | Standards: bit 0 802.11d, 1 802.11e, 2 802.11k, 3 802.11r, 4 802.11u, 5 802.11v, 6 802.11w                                                                                                                                                                                                                                                                                                                                                                                                      |
| 16     | 4    | fw_capa           | Capabilities: bit 0 5 GHz, 1 multi-channel, 2 ACL, 3 **AP SME**, 4 PMK OKC offload, 5 802.11r roam offload, 6 scheduled scan, 7 TDLS, 8 multicast filter, 9 NS offload, 10 RA offload, 11 link-layer statistics, 12 NAN, 13 NDO config, 14 D2D RTT, 15 D2AP RTT, 16 TDLS off-channel, 17 GSCAN, 18 batch scan, 19 PNO, 20 ePNO, 21 RSSI monitor, 22 scan randomisation, 23 additional station, 24 EPR, 25 AP plus station, 26 Wi-Fi logger, 27 keep-alive offload, 28 TX power, 29 IE whitelist |
| 20     | 1    | max_ap_assoc_sta  | Maximum stations in AP mode                                                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| 21     | 1    | max_acl_mac_addrs | Maximum ACL (black or white list) entries                                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| 22     | 1    | max_mc_mac_addrs  | Maximum multicast filter entries                                                                                                                                                                                                                                                                                                                                                                                                                                                                |
| 23     | 1    | wnm_ft_support    |                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                 |
| 24     | 2    | ht_cap_info       | 802.11n HT Capabilities Info, as in the HT Capabilities element                                                                                                                                                                                                                                                                                                                                                                                                                                 |
| 26     | 2    | ampdu_para        | A-MPDU parameters                                                                                                                                                                                                                                                                                                                                                                                                                                                                               |
| 28     | 16   | ht_mcs_set        | Supported MCS set                                                                                                                                                                                                                                                                                                                                                                                                                                                                               |
| 44     | 4    | vht_cap_info      | 802.11ac VHT Capabilities Info                                                                                                                                                                                                                                                                                                                                                                                                                                                                  |
| 48     | 8    | vht_mcs_set       | VHT supported MCS and NSS set                                                                                                                                                                                                                                                                                                                                                                                                                                                                   |
| 56     | 4    | antenna_tx        | LE32                                                                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| 60     | 4    | antenna_rx        | LE32                                                                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| 64     | 1    | retry_short       |                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                 |
| 65     | 1    | retry_long        |                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                 |
| 66     | 2    | -                 | Reserved                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        |
| 68     | 4    | frag_threshold    | LE32                                                                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| 72     | 4    | rts_threshold     | LE32                                                                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| 76     | 6    | mac_addr          | The chip's own MAC address                                                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| 82     | 1    | credit_capa       | 0 = TX data needs credits (11.8.4); 1 = no credits                                                                                                                                                                                                                                                                                                                                                                                                                                              |
| 83     | ...  | TLVs              | Same TLV format as the request. Type 1, length 1: the firmware supports the 4-byte alignment pad                                                                                                                                                                                                                                                                                                                                                                                                |

On Linux the HT and VHT fields become the wireless device's advertised capabilities, which hostapd then puts in the beacon (11.5.2). A bare-metal host should build its HT and VHT elements from them.

#### 11.4.4 SET_REGDOM (2)

Tells the firmware which channels and powers are allowed. Payload:

| Offset | Size   | Meaning                                      |
| ------ | ------ | -------------------------------------------- |
| 0      | 4      | LE32 number of rules, N                      |
| 4      | 2      | Country code, 2 ASCII letters (`00` = world) |
| 6      | 2      | 0                                            |
| 8      | 28 x N | Rules                                        |

Each rule is seven LE32 words: start frequency in kHz, end frequency in kHz, maximum bandwidth in kHz, maximum antenna gain in mBi, maximum EIRP in mBm, flags, DFS CAC time in ms. The flags are Linux's regulatory rule flags: bit 0 no OFDM, bit 4 DFS, bit 7 no initiating radiation (passive only), bit 11 automatic bandwidth. Linux sends only rules that cover at least one enabled channel.

Linux's built-in world domain, for reference: 2402 - 2482 MHz at 40 MHz, 6 dBi, 20 dBm; 2457 - 2482 MHz at 40 MHz with automatic bandwidth; 2474 - 2494 MHz at 20 MHz, no OFDM; 5170 - 5250 MHz at 160 MHz, automatic bandwidth; 5250 - 5330 MHz at 160 MHz, DFS and automatic bandwidth; 5490 - 5730 MHz at 160 MHz, DFS; 5735 - 5835 MHz at 80 MHz.

On kernel 6.1, Linux sizes the buffer with the kernel's own (larger) rule structure but steps the rules at 28 bytes, so its message carries extra bytes after the last rule. The firmware evidently ignores them (**unverified** that it reads exactly N x 28).

Linux sends SET_REGDOM only if fw_std bit 0 is set. Whether the firmware starts an AP without ever receiving it is **unverified**.

#### 11.4.5 OPEN (3) and CLOSE (4)

OPEN creates an interface in the firmware. Payload, 8 bytes:

| Offset | Size | Meaning                                                                      |
| ------ | ---- | ---------------------------------------------------------------------------- |
| 0      | 1    | Mode: 1 station, 2 AP, 4 P2P device, 5 P2P client, 6 P2P GO, 7 IBSS (0 none) |
| 1      | 1    | 0 (a WFA certification flag)                                                 |
| 2      | 6    | The interface's MAC address                                                  |

The host sends it with ctx_id 0 in the common byte. The firmware assigns the interface's context ID and returns it in the ctx_id bits of the reply's common byte; the reply payload is 1 byte. Every later command and data packet for that interface carries this ctx_id.

At most one station-or-AP interface, one P2P client-or-GO interface and one P2P device exist at once.

CLOSE removes the interface: payload 1 byte, the mode. Linux ignores the reply.

Observed on the board (Armbian, traced at the SDIO layer), the interface commands of an AP bring-up: OPEN mode 1 with the board's MAC (ctx 0), later OPEN mode 4, CLOSE with payload `01`, then OPEN mode 2 (ctx 1), all before SET_IE and START_AP. The station interface Linux creates at boot is therefore opened and closed before the AP interface exists.

**A bare-metal host must do the same.** Observed with a bare-metal host: when it opens the AP directly (OPEN mode 2 as the first OPEN), commands and TX_DATA work indefinitely, but after some 10 - 35 data frames on channel 10 the firmware stops with "WCN Assert in nvic_fault.c line 238, exp=0 info=[Mpufault!]" on RX channel 14. With OPEN mode 1, CLOSE (payload `01`), then OPEN mode 2, and nothing else changed, 400 pings at 5 per second passed with no assert. Which firmware state the station interface sets up is not known. The mode 4 OPEN Linux also sends was not needed.

MAC address Linux uses: the board's `addr_mgt` Wi-Fi address if one is set (on Armbian derived from the SoC chip ID in the same way as the Bluetooth address in section 8.10, but as a separate address), else the address from GET_INFO, else a built-in default. For an AP on the built-in default, Linux toggles bit 4 of byte 0 and sets bit 1 (locally administered).

### 11.5 Starting the AP

hostapd drives this on Linux. There is no "start AP with these parameters" command: the host hands the firmware a complete beacon frame as a template, and the firmware takes SSID, channel, rates, security and capabilities from it.

#### 11.5.1 SET_IE (25)

Extra information elements the firmware adds to specific frames. Payload:

| Offset | Size | Meaning                                                                                                                              |
| ------ | ---- | ------------------------------------------------------------------------------------------------------------------------------------ |
| 0      | 1    | Frame type: 0 beacon, 1 probe request, 2 probe response, 3 association request, 4 association response, 5 beacon head, 6 beacon tail |
| 1      | 2    | LE16 length of the IEs                                                                                                               |
| 3      | n    | The IEs                                                                                                                              |

Before START_AP, Linux sends SET_IE for types 0, 2 and 4 with hostapd's extra IEs for those frames, each only if non-empty (typically WPS or vendor elements; a plain open or WPA2-PSK setup may have none). hostapd's later beacon updates are also SET_IE only.

#### 11.5.2 START_AP (17)

Payload: LE16 template length, then the template.

The template is a beacon frame built from hostapd's beacon head and tail, with one change: an extra byte at the end of the SSID element.

| Part            | Content                                                                                                                                                                           |
| --------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Bytes 0 - 23    | 802.11 management header: frame control 0x0080 (beacon), duration 0, DA ff:ff:ff:ff:ff:ff, SA = BSSID = the AP's MAC, sequence control 0                                          |
| Bytes 24 - 31   | Timestamp (zero; the firmware fills it in)                                                                                                                                        |
| Bytes 32 - 33   | Beacon interval in TU, LE16                                                                                                                                                       |
| Bytes 34 - 35   | Capability Information, LE16 (ESS, Privacy for WPA2, Short Slot Time, and so on)                                                                                                  |
| Byte 36         | Element ID 0 (SSID)                                                                                                                                                               |
| Byte 37         | SSID length L, plus 1                                                                                                                                                             |
| Bytes 38 - 37+L | The SSID                                                                                                                                                                          |
| Byte 38+L       | Hidden-SSID mode, counted inside the SSID element's length: 0 visible, 1 hidden by a zero-length SSID, 2 hidden by a zeroed SSID                                                  |
| Rest of head    | The remaining head elements in order (Supported Rates, DS Parameter Set with the channel, TIM)                                                                                    |
| Tail            | hostapd's tail elements in order (Country, ERP, RSN, Extended Supported Rates, HT Capabilities, HT Operation, Extended Capabilities, VHT elements, WMM vendor element, and so on) |

For a hidden SSID, hostapd's head carries an empty SSID element; Linux still inserts the real SSID into the template. The template length is head length + 1 + (hidden ? L : 0) + tail length.

1. **Channel.** There is no separate channel command for an AP: the firmware takes the channel from the DS Parameter Set element (and the secondary channel from HT Operation). SET_CHANNEL (7, payload 1 byte) exists but Linux does not use it for an AP. A debug option in `dbg_ini_util.c` that forces the AP channel does it by rewriting exactly those elements (and the rates) in the template, which confirms where the firmware looks.
1. **Security** is described by the template too: the Privacy bit and the RSN element. There is no separate "security mode" command.
1. **Beacons** are transmitted by the firmware from the template. Whether it also answers probe requests itself is not stated in the source; since Linux never registers for probe requests on this kernel (11.6.4), it must (inferred, **unverified**).

#### 11.5.3 Stopping

Linux's "stop AP" only marks the interface down on the host and sends nothing. The AP ends with CLOSE, mode 2. RESET_BEACON (79) is used only by the DFS master feature, which this build does not enable.

#### 11.5.4 Other AP commands

None of these is needed to start a basic AP.

| Command                                | Payload                                                                                                                                |
| -------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------- |
| SET_PARAM (6)                          | LE32 RTS threshold, LE32 fragmentation threshold                                                                                       |
| SET_MAX_CLIENTS_ALLOWED (71)           | LE32 maximum number of stations                                                                                                        |
| SET_BLACKLIST (19), SET_WHITELIST (20) | Sub-command u8 (add or delete), count u8, then count 6-byte MAC addresses; only with fw_capa bit 2 (ACL)                               |
| GET_STATION (16)                       | No payload. Reply 12 bytes: flags u8, MCS u8, legacy rate LE16, spatial streams u8, signal s8, noise u8, reserved u8, LE32 TX failures |

### 11.6 Station management

With fw_capa bit 3 (AP SME) set, the firmware handles Authentication and (Re)Association itself and tells the host the result; the host never sees those frames.

#### 11.6.1 NEW_STATION event (0xA0)

| Offset | Size | Meaning                                                                                                                                      |
| ------ | ---- | -------------------------------------------------------------------------------------------------------------------------------------------- |
| 0      | 1    | 1 = a station associated, 0 = a station left                                                                                                 |
| 1      | 6    | Station MAC                                                                                                                                  |
| 7      | 2    | LE16 length of the IEs that follow                                                                                                           |
| 9      | n    | The IEs of the station's (Re)Association Request. For WPA2 these include the station's RSN element, which the 4-way handshake checks against |

Linux passes this to hostapd as "new station" or "station deleted". hostapd then runs the 4-way handshake (11.7).

#### 11.6.2 STA_LUT_INDEX event (0xF5)

The firmware's station table index ("LUT index") for a peer. Payload, 12 bytes:

| Offset | Size | Meaning                           |
| ------ | ---- | --------------------------------- |
| 0      | 1    | ctx_id of the interface           |
| 1      | 1    | Action: 0 delete, 1 add, 2 update |
| 2      | 1    | LUT index                         |
| 3      | 6    | Peer MAC                          |
| 9      | 1    | 1 = the peer supports HT          |
| 10     | 1    | 1 = the peer supports VHT         |
| 11     | 1    | Padding                           |

1. The host keeps a MAC to LUT index map (up to 32 entries) and puts the destination's index in every TX descriptor (11.8.2).
1. Group (broadcast and multicast) frames from an AP use LUT index 4; from a P2P GO, 5. Linux treats indexes below 6 as the firmware's fixed entries. A comment in `wl_intf.c` says the firmware's table has indexes 0 - 31, that 0 - 3 are used only by the firmware itself for frames to stations that are not associated, and so the host-facing range is 4 - 31.
1. Linux drops unicast TX to a destination it has no index for, or whose index is below 6, so the "add" must have arrived before the host sends EAPOL message 1. The order in which the firmware sends NEW_STATION and STA_LUT_INDEX is not stated (**unverified**); a host should wait for both.

#### 11.6.3 DEL_STATION (18)

Removes a station. Payload: 6-byte MAC, then LE16 reason code (802.11 reason, for example 3 "leaving"). The firmware sends the Deauthentication frame.

#### 11.6.4 Management frames to the host

The firmware forwards the management frame subtypes the host registered for with REGISTER_FRAME (22), in event MGMT_FRAME (0x83): type u8 (1 normal frame, 2 deauthentication, 3 disassociation, 4 scan result, 5 roaming), channel u8, signal s8, reserved u8, BSSID 6 bytes, LE16 frame length, then the frame.

On kernel 5.8 and later, Linux's registration hook in this tree never sends REGISTER_FRAME (its "register" flag stays false), and Armbian's copy has the same code. So on the Orange Pi 6.1 kernel hostapd receives no management frames from the firmware at all, and AP operation relies entirely on the firmware's AP SME and on NEW_STATION. A bare-metal AP host can skip REGISTER_FRAME and MGMT_FRAME.

### 11.7 Security (WPA2-PSK)

In AP mode the firmware does not run the 4-way handshake; there is no PSK or passphrase command for an AP. The host runs the handshake in software (hostapd on Linux), sending and receiving EAPOL frames, then installs the derived keys with KEY commands. The firmware then encrypts and decrypts with those keys.

#### 11.7.1 KEY (14)

Payload byte 0 is a sub-command: 1 get, 2 set default, 3 add, 4 delete, 5 flush, 6 update, 7 enable, 8 disable, 9 rekey data.

Add (sub-command 3), 27 + key length bytes:

| Offset | Size | Meaning                                                                                                      |
| ------ | ---- | ------------------------------------------------------------------------------------------------------------ |
| 0      | 1    | 3                                                                                                            |
| 1      | 1    | Key index (pairwise keys use 0; hostapd puts the group key at 1 by default)                                  |
| 2      | 1    | 1 = pairwise, 0 = group                                                                                      |
| 3      | 6    | The station's MAC for a pairwise key. For a group key, whatever the stack passed (usually nothing, so zeros) |
| 9      | 16   | Receive sequence counter (packet number). For non-WAPI ciphers only the first 8 bytes are used, the rest 0   |
| 25     | 1    | Cipher (below)                                                                                               |
| 26     | 1    | Key length                                                                                                   |
| 27     | n    | Key bytes (16 for CCMP: the temporal key)                                                                    |

Delete (sub-command 4): key index, pairwise flag, MAC; 9 bytes in all. Set default (sub-command 2): key index; 2 bytes in all. Rekey data (sub-command 9): KEK 16 bytes, KCK 16 bytes, replay counter 8 bytes (station GTK offload; not used by an AP).

Cipher values: 0 none, 1 WEP-40, 2 WEP-104, 3 TKIP, 4 CCMP, 5 "AP TKIP", 6 "AP CCMP", 7 WAPI, 8 AES-CMAC (BIP). Linux sends 4 for CCMP in AP mode as well; 5 and 6 are never sent.

For WPA2-PSK, hostapd's calls turn into these commands:

1. Once the AP is up: KEY add (group, index 1, cipher 4, the GTK), then KEY set default (index 1).
1. Per station, after message 4 of the handshake: KEY add (pairwise, index 0, the station's MAC, cipher 4, the TK).
1. When a station leaves: KEY delete for its pairwise key.

Whether the firmware cares if the group key arrives before or after START_AP is **unverified**; hostapd installs it after.

Observed on the board: the order above works. A bare-metal host that installs the group key right after START_AP, runs the handshake itself and installs the pairwise key after message 4 serves a Galaxy Tab over WPA2-PSK with CCMP (DHCP, then 400 pings at 5 per second, none lost). The tablet's association request IEs in NEW_STATION carry its RSN element, and message 2 repeats it byte for byte. With a wrong passphrase the MIC of message 2 does not check; after message 1 went out four times, DEL_STATION removed the station.

#### 11.7.2 EAPOL and other special frames

Linux sends EAPOL frames (EtherType 0x888E) not on the data channel but as a **command**, TX_DATA (72) on channel 8 (11.8.3), and waits for its reply. The same path carries WAPI (0x88B4), ARP, DHCP (IPv4 UDP source port 67 or 68; IPv6 546 or 547, with the UDP checksum computed by the host) and, in AP mode, IPv6 multicast. Whether the firmware also accepts these on the data channel is **unverified**.

Received EAPOL frames come on the ordinary data path (11.9) as Ethernet frames, with the RX descriptor's eapol bit set.

Observed on the board: EAPOL messages 1 and 3 sent through TX_DATA reach the station unencrypted before its pairwise key is installed, and messages 2 and 4 arrive on channel 24 as plain Ethernet frames with EtherType 0x888E.

### 11.8 Transmitting data

#### 11.8.1 Message layout on channel 10

| Offset | Size | Content                                                                      |
| ------ | ---- | ---------------------------------------------------------------------------- |
| 0      | 3    | Alignment pad (content not significant; announced by GET_INFO TLV type 1)    |
| 3      | 11   | TX descriptor (11.8.2)                                                       |
| 14     | n    | The frame as 802.3 Ethernet: destination MAC, source MAC, EtherType, payload |

The pad puts the IP header at offset 28, a multiple of 4. The bus header's len covers all three parts. Linux sometimes leaves up to 3 bytes of slack after the frame; the descriptor's pkt_len tells the firmware the real frame length.

Details of the pad and the length, as Linux builds the message (`txrx.c`, `wl_intf.c`):

1. The pad is 3 bytes because the host sent GET_INFO TLV type 1 with value 1 (11.4.3). Linux sends that TLV and the pad unconditionally (build option `OTT_UWE`); it records the firmware's TLV type 1 in the reply only for a log line and never checks it.
1. Linux does not write the pad: it holds whatever was in the buffer before. The firmware therefore cannot depend on its value; zeros are as good as anything.
1. Linux keeps the start of the message (the first pad byte) at a 4-byte aligned host address. If it is not, Linux moves the message up by 1 - 3 bytes and lengthens it by the same amount, which is where the slack comes from. On SDIO the alignment is a host DMA matter: the 4-byte bus header in front means the pad always starts on a 4-byte boundary within the transfer.
1. The bus header's len is the message length: 14 + frame length, plus slack when there is any. The 0 - 3 bytes the bus layer adds to reach the next 4-byte boundary (section 4.2) are not counted in len. Whether the firmware accepts a len rounded up to a multiple of 4 is **unverified**; Linux never sends one except through slack. Observed on the board: Linux's bus header for a ping reply (112-byte message) is `00 38 00 0a`, LE 0x0A003800, the exact length; each such message went in its own 840-byte CMD53 (argument 0x98004001: write, function 1, block mode, fixed address 0x20, 1 block).
1. pkt_len never includes slack or bus padding.

Several data messages can share one bus transfer (section 4.2), at most 100. Each must fit in 1672 bytes, which a 1514-byte Ethernet frame does. How Linux groups them is in 11.8.6.

#### 11.8.2 TX descriptor (11 bytes)

| Offset | Size | Bits | Field                 | Meaning                                                                                                                                                                                                                                                                                |
| ------ | ---- | ---- | --------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 0      | 1    | 2:0  | type                  | 2 data (0 when the descriptor is inside TX_DATA, 11.8.3)                                                                                                                                                                                                                               |
|        |      | 3    | direction             | 0 = TX                                                                                                                                                                                                                                                                                 |
|        |      | 4    | need_rsp              | 0                                                                                                                                                                                                                                                                                      |
|        |      | 7:5  | interface             | ctx_id from OPEN                                                                                                                                                                                                                                                                       |
| 1      | 1    |      | offset                | 11: distance from the start of the descriptor to the frame                                                                                                                                                                                                                             |
| 2      | 1    | 0    | checksum_offload      | 1 = the firmware computes the TCP or UDP checksum                                                                                                                                                                                                                                      |
|        |      | 1    | checksum_type         | 1 TCP, 0 UDP                                                                                                                                                                                                                                                                           |
|        |      | 2    | sw_rate               | 1 = send at a basic rate, without aggregation. Linux sets it for ARP, TDLS, pre-authentication and VoWiFi frames. ARP and VoWiFi go as TX_DATA (11.8.5), so on channel 10 only TDLS (0x890D) and pre-authentication (0x88C7) frames carry it; an IPv4 frame on channel 10 always has 0 |
|        |      | 3    | wds                   | 0                                                                                                                                                                                                                                                                                      |
|        |      | 4    | swq_flag              | 0                                                                                                                                                                                                                                                                                      |
|        |      | 5    | -                     | 0                                                                                                                                                                                                                                                                                      |
|        |      | 6    | next_buffer_type      | 0                                                                                                                                                                                                                                                                                      |
|        |      | 7    | pcie_mh_readcomp      | 0 (PCIe only)                                                                                                                                                                                                                                                                          |
| 3      | 2    |      | pkt_len               | LE16 length of the Ethernet frame                                                                                                                                                                                                                                                      |
| 5      | 1    | 3:0  | msdu_tid              | 802.11 TID 0 - 7                                                                                                                                                                                                                                                                       |
|        |      | 7:4  | mac_data_offset       | 0                                                                                                                                                                                                                                                                                      |
| 6      | 1    |      | sta_lut_index         | The destination's LUT index (11.6.2); 4 for group frames from an AP                                                                                                                                                                                                                    |
| 7      | 2    | 1:0  | color                 | Credit color the frame is charged to (11.8.4)                                                                                                                                                                                                                                          |
|        |      | 15:2 | -                     | 0                                                                                                                                                                                                                                                                                      |
| 9      | 2    |      | tcp_udp_header_offset | LE16 offset of the TCP or UDP header from the start of the Ethernet header; only with checksum offload                                                                                                                                                                                 |

Checksum offload is optional: a host that fills in checksums itself leaves bits 0 - 1 of offset 2 and the field at offset 9 at zero. Linux advertises checksum offload to its network stack, so its TCP and UDP frames on channel 10 normally carry checksum_offload = 1 with the offset filled in; ICMP and other frames carry 0.

TID: Linux derives it from the IP DSCP (or VLAN priority) and uses four queues, TID 0 best effort, 1 background, 4 video, 6 voice. In AP or GO mode it forces group frames to TID 1 (background), with the comment that this avoids a firmware hang. The exact mapping (`qos.c`), from the top 3 bits of the IPv4 TOS byte or IPv6 traffic class: 0x00 and 0x60 give TID 0, 0x20 and 0x40 TID 1, 0x80 and 0xA0 TID 4, 0xC0 and 0xE0 TID 6. With an 802.1Q tag the VLAN priority is used as the TID; a frame that is neither IPv4 nor IPv6 gets TID 0. ICMP errors generated by the Linux stack carry TOS 0xC0, so Linux sends them as TID 6.

Fields Linux always fills the same way on channel 10: direction 0, need_rsp 0, offset 11, wds, swq_flag, bit 5, next_buffer_type and pcie_mh_readcomp 0, mac_data_offset 0, bits 15:2 at offset 7 zero. It writes msdu_tid and color last: msdu_tid when the frame is queued, color only when the frame is handed to the bus (11.8.6).

#### 11.8.3 TX_DATA command (72)

Carries EAPOL and the other special frames of 11.7.2. Command payload:

| Offset | Size | Content                                                                                                                      |
| ------ | ---- | ---------------------------------------------------------------------------------------------------------------------------- |
| 0      | 5    | The ASCII bytes `01234`. The source says the firmware needs 16 bytes in front of the frame (this marker plus the descriptor) |
| 5      | 11   | TX descriptor as in 11.8.2, with type 0                                                                                      |
| 16     | n    | Ethernet frame                                                                                                               |

No 3-byte pad is used here, and no credit is spent. The command is answered like any other. Linux means to force group frames sent this way to TID 1 too, but writes the TID into the marker bytes instead of the descriptor, so they actually go with TID 0.

#### 11.8.4 Credits

If GET_INFO's credit_capa is 0, the firmware grants TX buffers as credits and the host must not send data frames beyond them. Commands, TX_DATA included, need no credit.

1. There are 4 credit pools, called colors 0 - 3. Linux gives each interface mode the first free color the first time it sends; colors not owned by an open mode are shared and any mode may spend them.
1. Credits arrive two ways, and both add to the per-color counts:
   1. Event SDIO_FLOWCON (0xB3): 4 bytes, the credits added to colors 0, 1, 2 and 3. All four 0 means "reset": the host sets every count to 0.
   1. Every received data message carries 4 bytes at RX descriptor offset 24 (11.9): the credits added to colors 0 - 3.
1. Each data frame sent costs 1 credit of the color written in its descriptor. A host with one interface can spend its own color and any shared color with credit left.
1. There is no TX completion event on SDIO.
1. On HANG_RECOVERY (11.11.3) the firmware resets its credits.

Whether the firmware grants credits before the first data frame, and how many, is not stated (**unverified**); a host should wait for SDIO_FLOWCON before sending data.

**Observed on the board** (AP on 5 GHz channel 36, one station, sunxi-hal 2026-12): the first SDIO_FLOWCON grants 16 per color, 64 in all. While the AP sends in bulk (about 60 000 frames in 20 s of TCP to the station), the firmware returns fewer credits than were spent: the total falls in steps of several at a time, across all four colors, and stays down once the traffic stops. In about 1 run in 5 it reaches 0 and the host can send nothing more on channel 10. Receiving at the same rates loses none. It happens with one frame per transfer and with batches as in 11.8.6, with and without a transmit Block Ack session, and with reads never cut short. No event comes with it; HANG_RECEIVED (78) does not bring the credits back. Marking TCP frames for checksum offload as Linux does (the field holding the pseudo-header sum) changes nothing either. TX_DATA commands still go through, so sunxi-hal sends data frames that way when no credit is left. Linux on the same board, AP and station (Armbian's driver, AP from wpa_supplicant), sends 1.7 GB to the station at 137 - 143 Mbit/s with no stall, so the loss comes from something sunxi-hal sends differently, not from the firmware alone. What that is remains **unverified**.

Exact rules Linux follows (`tx_msg.c`, `wl_intf.c`):

1. **Both sources are increments.** Linux adds each of the 4 bytes to its count for that color; nothing in either source is an absolute level. Only the all-zero SDIO_FLOWCON is special (reset to 0). An RX data message whose 4 credit bytes are all 0 just adds nothing.
1. **Where RX credits are read.** Linux reads them from every received bus packet whose first byte has type 3, on whichever Wi-Fi RX channel (22, 23 or 24) it arrives, as soon as the packet is read and before anything else is done with it. It reads them once per bus packet, from the first descriptor only: in a packed message (short_pkt_num above 1, 11.9) the later descriptors' offset 24 is not read as credit. Reading credits from each packed descriptor, or from an RX message of another type, would over-count. SDIO_FLOWCON is likewise consumed where it is read; the ordinary event handler ignores it.
1. **Spending.** Linux debits credits when it hands a batch of frames to the bus, one per frame. Its own color is used first; if that is not enough it takes the rest from shared colors (owned by no open mode), in color order 0 - 3. It then writes the colors into the batch in color index order, not in the order it chose them: the first frames get the lowest-numbered color it is spending, and so on. Each frame's color is a color with a credit set aside for it, which is what matters. A color owned by another open mode is never spent.
1. **No reserve and no other window.** Linux keeps no credit back and has no in-flight limit beyond the credit count and the 100-packet transfer limit (11.8.6). It also has no per-frame completion to wait for: a frame stops being "in flight" for the host the moment the bus write is done.
1. **Out of credit.** Frames stay queued on the host. Linux's TX thread polls again after about 5 - 10 us (about 600 us when frames it had already picked for a batch could not go) and is also woken by every credit increment. Queued data older than 4000 ms is dropped unsent.
1. **Failed bus write.** If the CMD53 fails, Linux does not debit the credits and puts the frames back at the head of their queue.
1. Credits are spent only by channel 10. TX_DATA commands (11.8.3) neither need nor return them, so a host that sends everything as TX_DATA never exercises this mechanism.
1. When the last interface closes, Linux sets all counts to 0 and frees every color.

#### 11.8.5 Which frames Linux sends on channel 10

Linux sorts each outgoing frame (`main.c`, `tx_msg.c`):

1. **As a TX_DATA command (11.8.3):** EAPOL (0x888E), WAPI (0x88B4), ARP (0x0806), IPv4 UDP with source port 67 or 68 (DHCP), IPv6 UDP with source port 546 or 547, any frame with a multicast destination MAC and EtherType IPv6 in AP mode, and VoWiFi signalling (IPv4 UDP with DSCP 0x30 to port 500 or 4500, or DSCP 0x1A to port 4500).
1. **Dropped:** in AP mode, IPv6 to a station for which Linux has not yet sent a DHCP REQUEST or ACK; unicast to a destination with no LUT index, or one below 6 (11.6.2).
1. **On channel 10:** everything else. For an AP that is all IPv4 that is not DHCP (ICMP, TCP, other UDP), unicast or group, IPv6 unicast once the station has an address, and other EtherTypes.

#### 11.8.6 How Linux puts data on the bus

1. Linux's TX thread takes every data frame waiting for one interface, across stations and TIDs, up to the smaller of the credits it can spend (11.8.4) and 100. If credits are short it divides them between access categories (voice, video and best effort each get up to 87, 90 and 81 percent of what is available when others are waiting).
1. It sends the whole batch as **one** CMD53: each message as one bus packet (header, message, 0 - 3 pad bytes), then the end-of-frame header and block padding, as in section 4.2. A batch of one is just a transfer with one packet, which is what Linux sends whenever only one frame is waiting (for example a single ping reply). So single-packet transfers and multi-packet transfers are both normal.
1. A data transfer carries only channel 10 packets; commands go in their own transfers.
1. Linux wakes the chip before the transfer as for any transfer (section 7.3).
1. While Bluetooth is on (COEX_BT_ON_OFF, 11.11.5) Linux hands data to its bus TX thread instead of writing it directly; the bytes on the bus are the same.

The host behaviour that differs most from this is sending many back-to-back single-packet transfers while several frames are waiting. The bus rules (section 4.2) allow it, and Linux does it under light load, but Linux under load sends fewer, larger transfers. Whether the chip's channel 10 FIFO (section 5) limits how many transfers may be outstanding is **unverified**.

#### 11.8.7 When Linux holds data back

Linux sends nothing on channel 10, while still sending commands, in these states:

1. The interface is not open (before OPEN, after CLOSE). Frames queued for a closed interface are dropped.
1. Between HANG_RECOVERY begin and end (11.11.3).
1. After THERMAL_WARN 1 or 2, until THERMAL_WARN 0 (11.11.3).
1. **Firmware power down** (11.11.1). When FW_PWR_DOWN arrives and Linux has no data waiting or in its send path, it answers POWER_SAVE sub-type 6 value 1 and from then on treats the firmware as asleep: before the next data frame it wakes the bus (section 7), sends POWER_SAVE sub-type 7, and sends data only once that command's reply has first payload byte 1. If data is waiting when FW_PWR_DOWN arrives, it answers value 0 and carries on, except that if it already considers the firmware asleep it sends no answer at all. Commands, TX_DATA included, are not held back by any of this, so a host that sends everything as TX_DATA is not exposed to it.
1. The host is suspended (POWER_SAVE sub-type 5 value 0) until it resumes.
1. No credit (11.8.4).

Nothing else gates data: Linux does not wait for a connect event, a Block Ack session, a key or an IP address before using channel 10 for a station. It needs only the station's LUT index (11.6.2) and credit.

#### 11.8.8 After sending

1. Nothing comes back for a data frame on SDIO: no TX status, no "TX done" or buffer-free message, and the host sends no acknowledgement or buffer return. Linux frees its copy as soon as the CMD53 completes. (The address-buffer messages of type 4 exist only on PCIe.)
1. The only feedback is credit, which the firmware returns later on SDIO_FLOWCON or in RX data descriptors (11.8.4).
1. Linux counts unicast frames it sends on channel 10 per LUT index (group frames and TX_DATA are not counted). When the count passes 9 for a station whose STA_LUT_INDEX said HT, it asks for a transmit Block Ack session with ADDBA_REQ for that TID (11.10), once per TID, and after a failed attempt not again for 3 s. The count restarts when STA_LUT_INDEX adds or updates the station. Whether the firmware needs this session, or behaves differently once more than about 10 frames to an HT station have gone without one, is **unverified**.

### 11.9 Receiving data

A data message on RX channel 24 has type 3 in bits 2:0 of byte 0. After the bus header it starts with a 28-byte RX descriptor; the frame follows as 802.3 Ethernet (the firmware has already converted it from 802.11 and decrypted it).

Bit positions are within the little-endian word at the given offset: 32-bit at offsets 0, 12, 16 and 20, 16-bit at offset 10.

| Offset | Bits  | Field              | Meaning                                                                                                      |
| ------ | ----- | ------------------ | ------------------------------------------------------------------------------------------------------------ |
| 0      | 3:0   | host_type          | Bits 2:0 are the type, 3                                                                                     |
| 0      | 7:4   | ctx_id             | Interface                                                                                                    |
| 0      | 15:8  | msdu_offset        | Offset of the Ethernet header from the start of the descriptor                                               |
| 0      | 31:16 | msdu_len           | Length of the Ethernet frame                                                                                 |
| 4      | 31:0  | -                  | Buffer address (PCIe only)                                                                                   |
| 8      | 7:0   | short_pkt_num      | Byte. Number of frames packed in this message; 0 or 1 = one frame                                            |
| 9      | 7:0   | msdu_index_of_mpdu | Byte. Index within an A-MSDU                                                                                 |
| 10     | 0     | first_msdu_of_buff |                                                                                                              |
| 10     | 1     | last_msdu_of_buff  |                                                                                                              |
| 10     | 4     | first_msdu_of_mpdu |                                                                                                              |
| 10     | 5     | last_msdu_of_mpdu  |                                                                                                              |
| 10     | 6     | null_frame         |                                                                                                              |
| 10     | 7     | qos_null_frame     |                                                                                                              |
| 10     | 8     | first_buff_of_mpdu |                                                                                                              |
| 10     | 9     | last_buff_of_mpdu  |                                                                                                              |
| 10     | 10    | sta_lut_valid      |                                                                                                              |
| 10     | 15:11 | sta_lut_index      | The sender's LUT index                                                                                       |
| 12     | 0     | more_data          |                                                                                                              |
| 12     | 1     | eosp               |                                                                                                              |
| 12     | 2     | pm                 | The sender's power management bit                                                                            |
| 12     | 3     | bc_mc_w2w          | Broadcast or multicast from a station of this AP, to be relayed                                              |
| 12     | 4     | bc_mc              | Broadcast or multicast                                                                                       |
| 12     | 5     | uc_w2w             | Unicast from one station of this AP to another, to be relayed                                                |
| 12     | 6     | eapol              | The frame is EAPOL                                                                                           |
| 12     | 7     | vlan               |                                                                                                              |
| 12     | 8     | snap_present       |                                                                                                              |
| 12     | 9     | snap_type          |                                                                                                              |
| 12     | 10    | ba_session         | A Block Ack session exists for this sender and TID; reorder (11.10)                                          |
| 12     | 11    | ampdu              |                                                                                                              |
| 12     | 12    | amsdu              |                                                                                                              |
| 12     | 13    | qos                |                                                                                                              |
| 12     | 19:16 | tid                |                                                                                                              |
| 12     | 31:20 | seq_num            | 802.11 sequence number                                                                                       |
| 16     | 31:0  | pn_low             | Low 32 bits of the packet number                                                                             |
| 20     | 15:0  | pn_high            | High 16 bits of the packet number                                                                            |
| 20     | 19:16 | frag_num           |                                                                                                              |
| 20     | 20    | more_frag          |                                                                                                              |
| 20     | 21    | retry              |                                                                                                              |
| 20     | 27:24 | cipher             | 0 WEP-40, 1 TKIP, 2 CCMP, 3 none, 4 WEP-104, 5 GCMP-128, 6 GCMP-256, 7 WAPI, 8 CCMP-256, 9 - 12 BIP variants |
| 20     | 31    | data_write_done    |                                                                                                              |
| 24     | bytes | credits            | 4 bytes: credits for colors 0 - 3 (11.8.4)                                                                   |

1. **Packed frames.** If short_pkt_num is above 1, the message holds that many frames, each with its own descriptor. The next descriptor starts ALIGN8(msdu_offset + msdu_len + 28) bytes after the current one. Why 28 is added when msdu_offset already counts the descriptor is **unverified**; log a packed message before relying on it.
1. **Checksum.** If the bus header's check_sum bit (section 4.1) is set, 2 bytes of hardware checksum follow the frame, at msdu_offset + msdu_len.
1. **Relaying between stations is the host's job.** Linux sends frames flagged uc_w2w straight back out as TX data to their destination; frames flagged bc_mc_w2w are delivered locally and, if not IP, also sent back out. A bare-metal AP that wants stations to reach each other must do the same.
1. **Fragments** (frag_num, more_frag) are reassembled by the host.
1. **Replay check.** Linux checks that the packet number increases per sender and TID and drops replays; nothing in the source suggests the firmware does.

### 11.10 Block Ack

The host takes part in Block Ack in both directions.

Receive side (a station sends A-MPDUs to the AP):

1. The firmware sends event BA (0xF3). Payload: type u8 (0 ADDBA request, 1 ADDBA response, 2 DELBA, 3 BAR, 4 filter, 5 DELBA all, 6 delete TX BA), TID u8, LUT index u8, reserved u8, then for an ADDBA request two LE16 (window start sequence number, window size), and for BAR or filter one LE16 sequence number.
1. The host answers an ADDBA request with command BA (68), payload 9 bytes: type 1 (ADDBA response), TID, the peer's MAC (6 bytes), result (1 accept, 0 reject).
1. While a session exists the host reorders received frames by sequence number per sender and TID, with a timeout, and moves its window on BAR events. DELBA ends the session.
1. What the firmware does after a reject, or with no answer at all, is **unverified**. Rejecting avoids writing a reorder buffer.

Transmit side (optional): after more than 9 channel 10 frames to an HT peer (11.8.8), Linux requests a session with ADDBA_REQ (40), payload 12 bytes: LUT index, peer MAC (6), dialog token (1), LE16 parameters (bit 0 A-MSDU 0, bit 1 policy 1 = immediate, bits 5:2 TID, bits 15:6 buffer size 64), LE16 timeout 0. The reply payload is result u8 (0 success, 1 failure, 2 timeout, 3 declined), then the parameters echoed. DELBA_REQ (41): LUT index, peer MAC, LE16 parameters (bit 11 initiator, bits 15:12 TID), LE16 reason. A host that never sends ADDBA_REQ just transmits without TX aggregation.

### 11.11 Power save, recovery and faults

#### 11.11.1 Firmware power down

This board's Linux (`CONFIG_UNISOC_WIFI_PS=y`) lets the Wi-Fi core sleep when idle:

1. The firmware sends FW_PWR_DOWN (0xFA) when it wants to sleep.
1. The host answers with POWER_SAVE (5), sub-type 6, value 1 if it has no TX pending (then it allows bus sleep, section 7), or 0 to refuse.
1. Before sending data again the host wakes the bus (section 7) and sends POWER_SAVE sub-type 7 ("host wakes firmware"); the first reply payload byte is 1 when the firmware is awake.

A host that always answers 0 should keep the firmware awake; what the firmware does if the event is never answered is **unverified**. Separately, the INI key `power_save_switch` (section 2, offset 1249) configures the firmware's own power save; Armbian's file sets it to 2.

#### 11.11.2 POWER_SAVE (5)

Payload: sub-type u8, value u8. Sub-types: 1 screen on or off, 2 FCC channel, 3 TX power, 4 802.11 power save on or off (from the stack's power management setting), 5 host suspend (value 0) or resume (1), 6 power-down acknowledgement (11.11.1), 7 host wakes firmware. The reply may carry an LE32 result. Event SUSPEND_RESUME (0xF8), LE32, reports 1 once the firmware has resumed. An always-on host needs none of this.

#### 11.11.3 Hang recovery and thermal events

1. HANG_RECOVERY (0xF6), LE32 action: 0 recovery begins, 1 ends. On begin, the host stops sending data and sends HANG_RECEIVED (78, no payload) so the firmware can reset its credits. Linux sends no other command until the end event.
1. THERMAL_WARN (0xF7), LE32: 0 resume TX, 1 stop data TX (commands still go), 2 shut Wi-Fi down; on 2 the host sends CLOSE for each open interface.

#### 11.11.4 Asserting the firmware

When a command times out (except CLOSE), Linux forces a firmware crash dump. In this build (`ATCMD_ASSERT`) it does so through the WCN platform driver's assert path, not with the Wi-Fi ASSERT command (35). The assert text names the command and a reason: 0 scan error, 1 response count error, 2 handle flag error, 3 command reply timeout, 4 INI load failed, 5 INI download failed. Recovery means booting the chip again (section 3). A bare-metal host does not need to assert: log the timeout and reboot the chip.

#### 11.11.5 Other

1. COEX_BT_ON_OFF (0x90), u8: 1 = Bluetooth on. Linux only changes how it schedules its own TX; nothing to send.
1. No keep-alive: Linux sends no Wi-Fi command on a timer.
1. NOTIFY_IP_ACQUIRED (26): IP type u8 (1 IPv4, 2 IPv6), then the address. Station mode only.

### 11.12 Build options

The Orange Pi Wi-Fi driver (module `sprdwl_ng`; `CONFIG_WLAN_UWE5622=m`, `CONFIG_SPRDWL_NG=m`) is built with these switches, which decide the behaviour described above:

| On                                                                                                                                                                                                                                  | Effect here                                                 |
| ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------- |
| `UWE5621_FTR`                                                                                                                                                                                                                       | The 11-byte TX descriptor (instead of an older data header) |
| `OTT_UWE`                                                                                                                                                                                                                           | The 3-byte TX pad and GET_INFO TLV type 1                   |
| `ATCMD_ASSERT`                                                                                                                                                                                                                      | Assert through the platform driver (11.11.4)                |
| `RX_HW_CSUM`                                                                                                                                                                                                                        | Honour the bus check_sum bit on RX data (11.9)              |
| `WL_CONFIG_DEBUG` (unless a "user" build)                                                                                                                                                                                           | GET_INFO TLV type 2, value 1                                |
| `UNISOC_WIFI_PS` (from `CONFIG_UNISOC_WIFI_PS=y`)                                                                                                                                                                                   | Firmware power down handling (11.11.1)                      |
| `IBSS_SUPPORT`, `IBSS_RSN_SUPPORT`, `NAN_SUPPORT`, `RTT_SUPPORT`, `ACS_SUPPORT`, `WMMAC_WFA_CERTIFICATION`, `COMPAT_SAMPILE_CODE`, `RND_MAC_SUPPORT`, `TCPACK_DELAY_SUPPORT`, `SPLIT_STACK`, `PPPOE_LLC_SUPPORT`, `SYNC_DISCONNECT` | Features an AP does not need                                |

Off: `DFS_MASTER`, `SOFTAP_HOOK`, `RX_NAPI`, `CP2_RESET_SUPPORT`, `SPRDWL_TX_SELF`, `TCP_ACK_DROP_SUPPORT`, `WOW_SUPPORT`, `STA_SOFTAP_SCC_MODE`.

Armbian's copy of the driver uses the same 11-byte descriptor and 3-byte pad unconditionally (the `UWE5621_FTR` switch is gone), turns `CP2_RESET_SUPPORT` on, sets `WL_CONFIG_DEBUG` only with a debug flag, and reads firmware and INI files from `/lib/firmware/uwe5622/`.

### 11.13 Minimal sequences

Open AP. Every command waits for its reply; "ctx" is the ID OPEN returned.

1. Boot the firmware (section 3).
1. SYNC_VERSION with the host's table.
1. DOWNLOAD_INI section 1, section 2, section 3.
1. GET_INFO with payload `01 00 01 00 01 00` (TLV type 1, as observed from Linux on this board, 11.4.3). Keep the MAC, fw_capa (check bit 3, AP SME), credit_capa and the HT and VHT fields.
1. SET_REGDOM with the rules for the country.
1. OPEN, mode 1, the AP's MAC, then CLOSE that interface (payload `01`). Without this the firmware faults once data flows on channel 10 (11.4.5).
1. OPEN, mode 2, the AP's MAC. Keep the returned ctx_id.
1. START_AP with the beacon template: Privacy bit 0, no RSN element, DS Parameter Set with the channel.
1. Wait for SDIO_FLOWCON credits. On NEW_STATION (connect) and STA_LUT_INDEX (add), record the station. Answer a BA event of type ADDBA request with command BA (rejecting is simplest).
1. Exchange data on channels 10 and 24. Send ARP and DHCP through TX_DATA as Linux does (**unverified** whether the data channel would do). Spend credits and group frames into transfers as in 11.8.4 and 11.8.6, and hold data back in the states of 11.8.7.

WPA2-PSK AP, the differences:

1. In START_AP's template set the Privacy bit and put an RSN element (CCMP pairwise and group, PSK AKM) in the tail.
1. KEY add (group, index 1, cipher 4, the GTK), then KEY set default (index 1).
1. On NEW_STATION and STA_LUT_INDEX for a station, run the 4-way handshake in the host: send EAPOL messages 1 and 3 through TX_DATA, read messages 2 and 4 from the data path (eapol bit set), and check message 2's RSN element against the one in NEW_STATION's IEs.
1. After message 4: KEY add (pairwise, index 0, the station's MAC, cipher 4, the TK). From then on the firmware encrypts and decrypts that station's data.
1. On NEW_STATION (disconnect) or STA_LUT_INDEX (delete): KEY delete for that station, and forget its LUT index.
