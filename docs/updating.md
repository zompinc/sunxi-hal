# Updating the firmware

The aim is to load a new program without touching the board: no replugging, no pressing on the header, and in the end no serial cable at all. This page lists every way to get new code onto the board, what each needs, and how far along it is. [boot.md](boot.md) explains the boot steps the methods rely on.

| Method                                    | Cables                     | Reset needed | State                               |
| ----------------------------------------- | -------------------------- | ------------ | ----------------------------------- |
| FEL load, reset request over the console  | USB-C and the serial cable | Yes          | Works                               |
| FEL on core 0, program on core 1          | USB-C only                 | No           | Idea, not tried                     |
| USB device console, reset and chainloader | USB-C only                 | Optional     | Planned, with the MUSB driver       |
| Over the air, two slots on the SD card    | None                       | Yes          | Planned, needs SD and Wi-Fi drivers |

## FEL load with a reset request (works today)

`cargo run --release --bin <program>` loads a program over USB and shows its console:

1. `sunxi-run` checks whether the boot ROM is waiting in FEL.
1. If a program is running instead, `sunxi-run` sends it a reset request over the console (three `0x04` bytes on header pin 10). A program whose main loop calls `Uart0::poll_reset_request` resets the board with the watchdog.
1. The board restarts, and `fel-sdboot.sunxi` on the SD card sends the boot ROM straight to FEL.
1. `sunxi-run` writes the program to SRAM or DRAM (running U-Boot's SPL first for DRAM), starts it, and prints the console.

A load takes well under a second, plus about half a second for the SPL.

Safety nets:

- **Watchdog.** A program arms the watchdog at start and feeds it from its main loop; one that hangs stops feeding it, and the board resets into FEL within a few seconds (`watchdog-check` tests this).
- **Power cycle.** If the board can't be reached at all, `sunxi-run` runs the command in `SUNXI_POWER_CYCLE`, for example a smart plug's command line with the plug powering the board through a USB-C power and data splitter. A USB hub with per-port power switching, driven by [uhubctl](https://github.com/mvp/uhubctl), would do the same without a plug.

The weak point is the serial cable. Pin 10 carries the reset request, so with poor contact the request is lost and the board has to be replugged. Unsoldered header pins make poor contact; soldering them fixes it, and so does a weight on the board that presses the pins against the side of their holes.

## FEL on core 0, program on core 1 (idea)

FEL only ever uses core 0. From FEL, `sunxi-run` could start the program on core 1 and leave the boot ROM's FEL code running on core 0:

- **Console:** the program writes its log to a ring buffer in memory, and `sunxi-run` reads it over FEL several times a second.
- **Reload:** `sunxi-run` holds core 1 in reset, writes the new program, and releases it. No board reset, so it takes a fraction of a second.
- **A hung program** doesn't stop FEL on core 0.

It needs no new driver and removes the serial cable. The program has to keep off the USB controller and the SRAM that FEL uses, and starting core 1 needs the CPU power and reset registers and the reset address at `0x08100040` on this die. Untested: it may hit a wall.

## USB device: console, reset and chainloader (planned)

The dongle needs the USB device controller (MUSB) anyway, to act as a phone towards the car. Once a program drives it, it can also appear to the PC as a serial port (CDC-ACM) over the same USB-C cable:

- **Console** over USB instead of the serial cable.
- **Reset** on a USB request, replacing the request on pin 10.
- **Chainloader:** the program receives a new image over USB and jumps to it, without a reset. rpi-hal does the same over its serial port.

This replaces the core 1 approach once it exists, and the work counts towards the product.

## Over the air (planned, for the product)

A shipped dongle has no PC attached, so it boots from its SD card and updates itself:

1. **Layout.** The card holds the DRAM setup stage, two slots (A and B) each with a full program image, and a record of which slot is active.
1. **Download.** A new image arrives over Wi-Fi, most likely through the phone app, goes to the inactive slot, and is checked (checksum and signature) before anything else changes.
1. **Try once.** The dongle marks the new slot for a single try and reboots. The new image confirms itself once it is running properly, and becomes the active slot.
1. **Fall back.** If it hangs, the watchdog resets the board, the boot stage sees an unconfirmed try, and boots the old slot. A bad update can't leave the dongle unable to boot.

rpi-hal already has power-safe storage, in-place slots and a one-time try boot on the Pi. Here it needs, in order: the SD card driver, booting a program from the card in a checked image format, and Wi-Fi.
