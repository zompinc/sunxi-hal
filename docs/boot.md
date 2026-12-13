# How the board boots, and where U-Boot fits

The H618 wakes up knowing almost nothing. Before a program can use the board's 1 GiB of RAM, that RAM has to be switched on and tuned to the board, which is hard. This page explains each step from power-on to our program, and why we borrow one piece of U-Boot to do the hard part.

## The short version

- **Boot ROM**: a small program built into the chip at the factory, which nobody can change. It looks for something to run on the SD card, then in the SPI flash, then waits on USB. Waiting on USB is **FEL** mode.
- **SRAM**: memory inside the chip, about 200 KiB, which works the moment power is on. The boot ROM and small programs run here.
- **DRAM**: the 1 GiB RAM chip next to the H618. It is useless until code sets up its controller and trains its timing for this board's chip and wiring, which takes thousands of lines of board-specific code.
- **U-Boot**: the open-source bootloader most Arm boards use to start Linux. It comes in two parts:
  - **SPL** (Secondary Program Loader): small enough to run from SRAM. Its main job is setting up DRAM.
  - **U-Boot proper**: the large part, with menus, file systems and networking, which loads Linux. We don't use it.

We borrow only the SPL. `sunxi-run` sends it over USB, the SPL sets up DRAM in about half a second and returns to FEL, and then `sunxi-run` puts our program in DRAM and starts it.

## Step by step

```mermaid
flowchart TD
    power[Power on] --> rom[Boot ROM in the chip]
    rom -->|bootable SD card| sd[Code from the SD card]
    rom -->|no card, SPI flash| flash[U-Boot's SPL from the flash sets up DRAM]
    flash --> select[boot-select picks slot A or B, checks it and starts it]
    rom -->|nothing to boot, or fel-sdboot.sunxi on the card| fel[FEL: waits for commands over USB]
    fel -->|program linked for SRAM| sram[sunxi-run writes it to SRAM A1 and starts it]
    fel -->|program linked for DRAM| spl[sunxi-run runs U-Boot's SPL]
    spl -->|DRAM set up, back to FEL| load[sunxi-run writes the program to DRAM and starts it]
```

1. **Power on.** Core 0 starts running the boot ROM in 32-bit mode (AArch32).
1. **The boot ROM looks for code.** Our SD card holds `fel-sdboot.sunxi`, a tiny program that sends the boot ROM straight to FEL, so the board always ends up waiting on USB. FEL works only on the USB-C port at the board's edge.
1. **`sunxi-run` talks FEL.** Over USB it can read and write memory and call code. It checks that the SoC is an H616/H618 before doing anything else.
1. **For a DRAM program, it runs the SPL first:**
   1. It changes the SPL header's signature from `eGON.BT0` to `eGON.FEL`. That is how the SPL knows FEL started it. With `eGON.BT0` left in place, the SPL takes its boot source from the header, loads U-Boot and TF-A from the SD card, and never comes back.
   1. It writes the SPL to `0x20000`. FEL is itself using 4 KiB of that space, so that part waits in a spare buffer, and a small 32-bit routine (the thunk) swaps it in just before calling the SPL and back afterwards.
   1. The SPL switches to 64-bit mode, sets up the clocks and DRAM, prints `U-Boot SPL ...` and `DRAM: 1024 MiB` on the console, and returns to FEL.
1. **`sunxi-run` loads the program** to SRAM A1 (`0x28000`) or DRAM (`0x40000000`), reads it back to check it, and switches the core to 64-bit mode with a warm reset (RMR) at the program's entry point. The program runs at EL3 with the MMU and caches off.
1. **Without an SD card, the board boots its SPI flash.** The boot ROM runs the SPL from flash offset 0, which sets up DRAM and loads boot-select from 1 MiB to `0x7f000000`. boot-select reads the boot log, copies the chosen slot's program and files to DRAM, checks their SHA-256 and starts the program at EL3 with the slot in `x0` (`sunxi_hal::flash_boot`).
1. **To load the next program,** `sunxi-run` asks the running program over the console to reset the board (if its main loop calls `Uart0::poll_reset_request`). The watchdog resets the board if the program hangs. Either way the boot ROM comes back up in FEL.

## Licensing

U-Boot is GPL-2.0. Over FEL we run its SPL as a tool, the way a flashing utility is run. `scripts/build-spl.ps1` builds it in a container into the gitignored `artifacts` folder, so none of it is in this repo. A flash image does contain the SPL, though, so a dongle shipped with one distributes U-Boot's binary under its license (with its source on offer). A DRAM setup of our own would remove that dependency, but that is a large project, not needed yet.

## The sibling boards

Each chip family sets up its DRAM its own way. The steps in between differ, but each board starts with a boot ROM and ends with our program.

| Repo         | Board and chip                    | Who sets up DRAM                                                                         | Our code starts at                 |
| ------------ | --------------------------------- | ---------------------------------------------------------------------------------------- | ---------------------------------- |
| sunxi-hal    | Orange Pi Zero 2W, Allwinner H618 | U-Boot's SPL, run over FEL by `sunxi-run`                                                | EL3, MMU off                       |
| rpi-hal      | Raspberry Pi Zero 2 W, BCM2710    | The Pi's own GPU firmware, before any Arm code runs                                      | EL2, as the firmware hands it over |
| rockchip-hal | Radxa ZERO 3W, Rockchip RK3566    | Rockchip's DDR init blob, loaded by the boot ROM in MaskROM mode (planned)               | AArch64, MMU off                   |
| aa-dongle    | Raspberry Pi, under Linux         | Not our concern: it is a Linux daemon, and the Pi's firmware and Linux set everything up | Linux user space                   |

## Glossary

- **AArch32, AArch64**: the 32-bit and 64-bit modes of an Arm core. The boot ROM and FEL run in AArch32; our programs run in AArch64.
- **Boot ROM, BROM**: the code built into the chip that runs first. Rockchip calls its USB mode MaskROM; Allwinner calls it FEL.
- **DRAM training**: measuring and setting the timing between the SoC and the RAM chip, which depends on the board's wiring.
- **eGON**: Allwinner's boot image header: a signature (`eGON.BT0`), a checksum and a length, which the boot ROM checks before running an SPL from the SD card.
- **EL3, EL2**: exception levels, the Arm privilege levels. EL3 is the highest (secure firmware), EL2 the hypervisor level.
- **FEL**: the boot ROM's USB mode (VID:PID `1f3a:efe8`), which lets a host read and write memory and call code.
- **MMU**: the memory management unit. With it off, all memory is uncached device memory, which is why the DRAM test takes about 3 s for 16 MiB. `mmu::enable()` turns it on with the data cache; cache-check then reads 16 MiB in 21 ms instead of 452 ms.
- **RMR**: the Reset Management Register; writing it warm-resets the core into AArch64 at the address in RVBAR.
- **SPL**: U-Boot's Secondary Program Loader, the small first stage that sets up DRAM.
- **SRAM A1**: the H618's internal memory at `0x20000`, part of which FEL uses for itself.
- **TF-A**: Trusted Firmware-A, the secure monitor that Linux boards run at EL3 alongside Linux. We don't use it.
- **Watchdog**: a timer that resets the board unless the program keeps resetting the timer ("feeds" it), so a hung program falls back into FEL.
