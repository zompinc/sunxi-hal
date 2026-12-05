//! `hello` without a serial cable: prints to the memory console
//! ([`sunxi_hal::memlog`]), which `sunxi-run` reads over USB while FEL goes on
//! running on core 0. Ticks once a second; if it hangs or panics, the
//! watchdog resets the board back into FEL.

#![no_std]
#![no_main]

use core::fmt::Write;
use sunxi_hal::{memlog::MemLog, timer, watchdog};

sunxi_hal::entry!(main);

fn main() -> ! {
    // First, so a hang anywhere below still ends in FEL.
    watchdog::start(4000);
    timer::init();
    let boot_us = timer::now_us();
    let mut log = MemLog::new();

    writeln!(
        log,
        "\nsunxi-hal {} hello-fel: core {}, EL{}, {}.{:03} ms after power-on",
        env!("FIRMWARE_VERSION"),
        timer::core_id(),
        timer::current_el(),
        boot_us / 1000,
        boot_us % 1000,
    )
    .ok();

    let mut ticks: u32 = 0;
    let mut next = timer::now_us();
    loop {
        next += 1_000_000;
        while timer::now_us() < next {
            watchdog::feed();
        }
        ticks = ticks.wrapping_add(1);
        writeln!(log, "tick {ticks}").ok();
    }
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    writeln!(MemLog::steal(), "\npanic: {info}").ok();
    // No more feeding: the watchdog resets the board into FEL.
    loop {}
}
