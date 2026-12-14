# sunxi-hal

Bare-metal Rust drivers for the Allwinner H618 (4 x Cortex-A53) on the Orange Pi Zero 2W, no Linux. It is the Allwinner counterpart to [rpi-hal](https://github.com/zompinc/rpi-hal): the goal is a board that boots in well under a second and runs the Wi-Fi, Bluetooth Classic and USB device sides of a wireless Android Auto dongle.

## Status

| Piece                                 | State                                                                          |
| ------------------------------------- | ------------------------------------------------------------------------------ |
| Boot (`_start`, linker script)        | Runs                                                                           |
| Pin mux, UART0 console, generic timer | Runs                                                                           |
| Watchdog reset                        | Runs                                                                           |
| FEL loader (`sunxi-run`)              | Runs                                                                           |
| DRAM (set up by U-Boot's SPL)         | Runs                                                                           |
| MMU, interrupts (GIC), embassy        | MMU and caches, GIC interrupts at EL3, embassy executor and time driver run    |
| SD/MMC host (SD card and SDIO)        | SDIO with CMD52 and CMD53 runs; no SD card yet                                 |
| Wi-Fi (UWE5622)                       | WPA2-PSK access point on 2.4 or 5 GHz as an embassy-net device (`net` feature) |
| Bluetooth Classic (UWE5622)           | Runs with bt-classic, alone or on the Wi-Fi runner (`new_with_bluetooth`)      |
| USB device (MUSB)                     | Device mode on USB0 for `embassy-usb` (`usb` feature), high or full speed      |
| Random numbers (Crypto Engine TRNG)   | `rng::Trng` fills buffers from the true random number generator                |
| SPI NOR flash                         | `spi_nor::SpiNor` (`NorFlash` traits); boot from A/B slots (`flash_boot`)      |

"Runs" means on the Orange Pi Zero 2W. What the test programs in `firmware/src/bin` measured there:

- embassy-check: timers wake within 8 us, and the core sleeps 99% of the time.
- bt-host: a phone pairs and Android Auto opens its RFCOMM channel.
- wifi-net: a phone joins with the passphrase, gets an address by DHCP and pings the board. On 5 GHz channel 36 stations join at 802.11ac rates, and TCP moves 39 Mbit/s to the board and 75 Mbit/s from it.
- wifi-bt: wifi-net with Bluetooth on the same runner; the bt-classic host comes up 1.1 s after start.
- usb-loopback: 1-4096-byte transfers echo at 40 Mbit/s each way at high speed, with `tools/usb-loopback` on the PC. Clean-room spec in [docs/musb.md](docs/musb.md).
- rng-check: a 32-byte seed in 0.93 ms; the output passes bit-balance, byte-coverage and repeat checks with the data cache on and off.
- spi-flash: reads all 16 MiB in 11.2 s at 12 MHz, 2.2 s at 60 MHz and 1.8 s at 100 MHz, every read matching, and checks erase and program on one blank sector.
- boot-select: loads and checks wifi-net's 1.1 MiB slot in 171 ms (60 MHz, data cache on); slot-write writes it in 15-17 s, mostly erasing.

Programs start at EL3 in AArch64 on core 0 with the MMU and caches off, in SRAM A1 (up to about 160 KiB) or in DRAM. For a DRAM program, `sunxi-run` first runs mainline U-Boot's SPL over FEL to set DRAM up, then returns to FEL to load the program. Build the SPL once with `pwsh -File scripts/build-spl.ps1` (needs Podman or Docker); list DRAM programs in `firmware/build.rs`. A program turns the MMU and data cache on with `mmu::enable()`; cache-check shows DRAM reads about 20 times faster. With the `embassy` feature, `embassy::run` starts the executor (MMU, GIC and timer included), with time in microseconds as in rpi-hal.

[docs/boot.md](docs/boot.md) explains the boot from power-on to a program, where U-Boot fits, and how the sibling boards differ, with a glossary. [docs/updating.md](docs/updating.md) lists the ways to load new firmware, from FEL today to over-the-air updates. [docs/uwe5622-protocol.md](docs/uwe5622-protocol.md) describes how the host talks to the Wi-Fi and Bluetooth chip, written from Unisoc's GPL driver without its code.

## Hardware notes

- The H618 is an H616 with more L2 cache. Allwinner's manual, U-Boot and Linux all treat it as an H616, and its boot ROM reports SoC id `0x1823`.
- Console: UART0 on PH0 (TX) and PH1 (RX), pins 8 and 10 of the 40-pin header; GND on pin 6.
- The boot ROM tries the SD card, then the SPI NOR flash, then FEL (USB boot on the USB-C port).
- Wi-Fi and Bluetooth: a Unisoc UWE5622 (sold as AW859A) on SDIO (mmc1, 1.8 V I/O, reset on PG18).

## Setup

Needs Rust with the bare-metal target and `cargo-binutils`, plus the `sunxi-run` host tool:

```sh
rustup target add aarch64-unknown-none-softfloat
rustup component add llvm-tools
cargo install cargo-binutils
(cd tools/sunxi-run && cargo install --path .)
pnpm install   # pre-commit hook
```

Wire a 3.3 V USB-UART adapter to the header: its RX to pin 8, TX to pin 10, GND to pin 6. Connect the PC to the USB-C port at the board's edge for FEL: it is both the power input and the OTG port, while the other USB-C port is host-only.

### A card that boots into FEL

`scripts/write-fel-sdboot.ps1` writes sunxi-tools' 8 KiB `fel-sdboot.sunxi` to a card in a USB SD reader. On boot it jumps straight into FEL, ahead of the factory U-Boot in the SPI flash. The script refuses any disk that is not a USB SD/MMC reader, and GPT cards. It leaves partitions alone, so the rest of the card stays usable. Raw writes need an elevated shell:

```powershell
Get-Disk   # find the card's number
sudo pwsh -File scripts/write-fel-sdboot.ps1 -DiskNumber <n>
```

To back up the SPI flash (it holds the factory U-Boot), run spi-flash on core 1 and have `sunxi-run` save the copy it leaves in DRAM:

```sh
cd firmware
cargo run --release --bin spi-flash -- --until "SPI DUMP OK" --fail FAILED --timeout 120 --read 0x42000000+0x1000000=flash.bin
```

The program prints the copy's SHA-256 to compare with the file's. Saving 16 MiB over FEL takes about 80 s.

### Booting from the SPI flash

With no bootable SD card, the boot ROM boots the SPI flash: U-Boot's SPL (built by `scripts/build-spl.ps1`) sets up DRAM and starts boot-select from 1 MiB. boot-select picks one of two program slots from the boot log, copies its program and files to DRAM where `--data` would have put them, checks their SHA-256 and starts it. The layout is in `crates/sunxi-flash`, which `sunxi-run` shares; the slot format and the boot log come from [fw-slots](https://github.com/zompinc/fw-slots), shared with other boards.

`sunxi-run --image` builds the flash image from boot-select, a program and the same `--data` files it would load, in slot A. The spi-write program writes it, rewriting only sectors that changed, and clears the boot log:

```sh
cd firmware
cargo build --release --bins
A=../artifacts
T=../target/aarch64-unknown-none-softfloat/release
sunxi-run $T/wifi-net --image flash.img --selector $T/boot-select \
  --data 0x41000000=$A/uwe5622/wcnmodem.bin --data 0x41200000=$A/uwe5622/wifi_2355b001_1ant.ini
cargo run --release --bin spi-write -- --data 0x44000000=flash.img --until "SPI WRITE OK" --fail FAILED --timeout 300
```

Remove the SD card to boot the flash; with the card in, the board goes to FEL as before. Over FEL, `cargo run --release --bin boot-select` does the same as a flash boot from the point the SPL hands over. Back the flash up first (above): this replaces the factory U-Boot.

An update writes the slot not running (`flash_boot::SlotWriter`) and asks for it to be tried 3 times (`BootLog::try_slot`). The new program calls `flash_boot::confirm()` once it knows it works, as wifi-net does when its access point is up. If it never does, boot-select goes back to the old slot after the third try. A program in flash must feed the watchdog, which boot-select leaves running, so a hang counts as a try. `sunxi-run --slot` builds a slot image, and the slot-write program tests an update without the network:

```sh
sunxi-run $T/wifi-net --slot wifi-net.slot --data 0x41000000=... --data 0x41200000=...
cargo run --release --bin slot-write -- --data 0x44000000=wifi-net.slot --until "SLOT WRITE OK" --fail FAILED --timeout 90
```

### WinUSB for FEL (Windows, once)

With the board in FEL, the PC sees a USB device `1f3a:efe8` with no driver. Bind WinUSB to it once with [Zadig](https://zadig.akeo.ie/) (Options, List All Devices). `sunxi-run` talks to it through `nusb`, with no libusb or sunxi-tools needed.

## Run programs over FEL

`cargo run` builds a program in `firmware/`, loads it into SRAM over FEL and shows the console:

```sh
cargo run --release --bin hello
cargo run --release --bin hello -- --until "tick 3"
```

`sunxi-run` (cargo's runner for the board's target) needs the board in FEL. If it is not, the runner sends a reset request over the console, which programs that call `Uart0::poll_reset_request()` answer with a watchdog reset, and the card brings the board back into FEL. Failing that, it runs the command in `SUNXI_POWER_CYCLE`, for example a smart plug's command line. The console port comes from `--port`, `SUNXI_PORT`, or the only USB serial port present. With `--until`, it exits 0 on the first line containing one of the `|`-separated texts and 1 after `--timeout` seconds (default 30).

## Linux over FEL, as a reference

`scripts/fel-linux.ps1` boots Armbian's Linux on the board entirely over FEL, with nothing written to the SD card: a reference to compare the board's behavior against, for example with the UWE5622's Linux drivers. Download an Armbian image for the Zero 2W into `artifacts/`, then:

```sh
pwsh -File scripts/fel-linux.ps1 -Port COM10
```

The first run builds TF-A's BL31 and a U-Boot whose boot command starts a kernel from memory, in the same container image as the SPL. [ramroot](https://github.com/zompinc/ramroot) (`cargo install --git https://github.com/zompinc/ramroot`) then reads the image's root filesystem in place and writes the kernel, the device tree and an initramfs with a shell, the usual tools, Wi-Fi and Bluetooth tools and the UWE5622's modules and firmware. `sunxi-run` loads all of it (about 100 s, as FEL writes about 320 KB/s) and Linux prints `RAMROOT ready`, with the Wi-Fi driver loaded and a root shell on the serial console. `echo b > /proc/sysrq-trigger` resets the board back into FEL. Everything built stays in the gitignored `artifacts/fel-linux`.

The library is the crate at the root; the programs are the `sunxi-hal-firmware` package in `firmware/`, which stamps their version from git (`version.json`) and prints it at boot.
