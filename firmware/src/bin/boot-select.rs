//! Picks the program slot to boot from the SPI flash and starts it: what
//! U-Boot's SPL runs from flash offset 1 MiB (see `sunxi_hal::flash_boot`).
//!
//! Reads the boot log; a slot on trial after an update gets one of its
//! tries, otherwise the confirmed slot boots. Loads the slot to DRAM and
//! checks its digest; if that fails it tries the other slot. Leaves the
//! watchdog running at its longest interval, so a program that hangs
//! before taking it over resets the board, and a slot on trial uses up a
//! try.
//!
//! Over USB it runs like any program, which tests it without removing the
//! SD card:
//!
//! ```text
//! sunxi-run boot-select.elf --until "WIFI AP READY"
//! ```

#![no_std]
#![no_main]

use core::fmt::Write;
use sunxi_hal::flash_boot::{self, BootLog};
use sunxi_hal::{mmu, timer, uart::Uart0, watchdog};

sunxi_hal::entry!(main);

fn main() -> ! {
    watchdog::start(16_000);
    timer::init();
    // The digest runs several times faster on cached data.
    mmu::enable();
    let mut uart = Uart0::new(115_200);
    writeln!(uart, "\nsunxi-hal {} boot-select", env!("FIRMWARE_VERSION")).ok();
    let t0 = timer::now_us();
    let mut flash = flash_boot::flash().unwrap_or_else(|e| panic!("no flash: {e:?}"));
    let mut log =
        BootLog::open(&mut flash).unwrap_or_else(|e| panic!("reading the boot log: {e:?}"));
    let first = log
        .begin_boot()
        .unwrap_or_else(|e| panic!("writing the boot log: {e:?}"));
    let state = log.state();
    for slot in [first, first.other()] {
        let how = match state.trial {
            Some(t) if t.slot == slot => "on trial, try",
            _ if state.confirmed == slot => "confirmed",
            _ => "unconfirmed",
        };
        match flash_boot::load_slot(log.flash(), slot) {
            Ok(header) => {
                let tries = state
                    .trial
                    .filter(|t| t.slot == slot)
                    .map(|t| (t.used, t.tries));
                write!(uart, "slot {slot}: {how}").ok();
                if let Some((used, tries)) = tries {
                    write!(uart, " {used} of {tries}").ok();
                }
                writeln!(
                    uart,
                    "; {} bytes loaded in {} ms; starting {:#x}",
                    header.length,
                    (timer::now_us() - t0) / 1000,
                    header.entry
                )
                .ok();
                uart.flush();
                // The program starts as sunxi-run would start it, with
                // everything it needs in DRAM.
                mmu::disable();
                // SAFETY: just loaded and checked, and the cache is off.
                #[allow(unsafe_code)]
                unsafe {
                    flash_boot::start(slot, &header)
                }
            }
            Err(e) => {
                writeln!(uart, "slot {slot}: {how}, not bootable: {e:?}").ok();
                if let Err(e) = log.boot_failed(slot) {
                    writeln!(uart, "writing the boot log: {e:?}").ok();
                }
            }
        }
    }
    panic!("BOOT FAILED: no bootable slot");
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    let mut uart = Uart0::steal();
    writeln!(uart, "\nboot-select: {info}").ok();
    // The watchdog resets the board and the boot ROM tries again.
    loop {}
}
