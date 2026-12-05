# Updating the firmware

The aim is to load a new program without touching the board: no replugging, no pressing on the header, and in the end no serial cable at all. This page lists every way to get new code onto the board, what each needs, and how far along it is. [boot.md](boot.md) explains the boot steps the methods rely on.

| Method                                    | Cables                     | Reset needed  | State                               |
| ----------------------------------------- | -------------------------- | ------------- | ----------------------------------- |
| FEL load, reset request over the console  | USB-C and the serial cable | Yes           | Works                               |
| FEL on core 0, program on core 1          | USB-C only                 | Yes, over FEL | Works                               |
| USB device console, reset and chainloader | USB-C only                 | Optional      | Planned, with the MUSB driver       |
| Over the air, two slots on the SD card    | None                       | Yes           | Planned, needs SD and Wi-Fi drivers |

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

## FEL on core 0, program on core 1, memory console (works)

FEL only ever uses core 0. A program that writes its output with `sunxi_hal::memlog` instead of the UART runs on core 1, and the boot ROM's FEL code goes on running on core 0:

```sh
cargo run --release --bin hello-fel
```

- **Console:** the program writes to a ring buffer at the symbol `SUNXI_LOG`. `sunxi-run` finds the symbol in the ELF and reads the buffer over FEL every 50 ms, so the output looks as the serial console's does, with no serial cable.
- **Starting the program:** `sunxi-run` powers core 1 up at the program's entry point with the sequence from TF-A's `sunxi_cpu_on`, and checks that FEL still answers.
- **Reload:** FEL is always there, so `sunxi-run` doesn't need the program's help. It holds core 1 in reset and resets the board with the watchdog, both register writes over FEL; the board is back in FEL and the new program running about 1.4 s later.
- **A hung program** doesn't stop FEL on core 0, and the watchdog resets the board as before.

Releasing core 1 from reset a second time hangs FEL on core 0, even when core 1 was only running `b .`, and whether it was held in reset or powered off in between (die variant 2; TF-A marks these bits as not understood). That is why a reload resets the whole board rather than only core 1. Reloading without any reset would need that understood.

`--core 1` (to 3) also runs a serial-console program on another core. A memory-console program needs no serial cable, but if one is connected, `sunxi-run` still uses it to ask a program running on core 0 to reset.

## USB device: console, reset and chainloader (planned)

The dongle needs the USB device controller (MUSB) anyway, to act as a phone towards the car. Once a program drives it, it can also appear to the PC as a serial port (CDC-ACM) over the same USB-C cable:

- **Console** over USB instead of the serial cable.
- **Reset** on a USB request, replacing the request on pin 10.
- **Chainloader:** the program receives a new image over USB and jumps to it, without a reset. rpi-hal does the same over its serial port.

It would take over from the memory console once it exists, with no reset for a reload, and the work counts towards the product.

## Over the air (planned, for the product)

A shipped dongle has no PC attached, so it boots from its SD card and updates itself:

1. **Layout.** The card holds the DRAM setup stage, two slots (A and B) each with a full program image, and a record of which slot is active.
1. **Download.** A new image arrives over Wi-Fi, most likely through the phone app, goes to the inactive slot, and is checked (checksum and signature) before anything else changes.
1. **Try once.** The dongle marks the new slot for a single try and reboots. The new image confirms itself once it is running properly, and becomes the active slot.
1. **Fall back.** If it hangs, the watchdog resets the board, the boot stage sees an unconfirmed try, and boots the old slot. A bad update can't leave the dongle unable to boot.

rpi-hal already has power-safe storage, in-place slots and a one-time try boot on the Pi. Here it needs, in order: the SD card driver, booting a program from the card in a checked image format, and Wi-Fi.
