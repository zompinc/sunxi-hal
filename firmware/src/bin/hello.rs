//! Milestone 1: proves the toolchain, FEL loading and the console. Prints on
//! UART0 (header pins 8 and 10, 115200 8N1) the version, the exception level
//! and how long the board took to reach Rust, then ticks once a second. If it
//! hangs or panics, the watchdog resets the board back into FEL.

#![no_std]
#![no_main]

use core::fmt::Write;
use sunxi_hal::{timer, uart::Uart0, watchdog};

sunxi_hal::entry!(main);

fn main() -> ! {
    // First, so a hang anywhere below still ends in FEL.
    watchdog::start(4000);
    timer::init();
    let boot_us = timer::now_us();
    let mut uart = Uart0::new(115_200);

    writeln!(
        uart,
        "\nsunxi-hal {} hello: EL{}, reached Rust {}.{:03} ms after power-on",
        env!("FIRMWARE_VERSION"),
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
            uart.poll_reset_request();
            watchdog::feed();
        }
        ticks = ticks.wrapping_add(1);
        writeln!(uart, "tick {ticks}").ok();
    }
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    let mut uart = Uart0::steal();
    writeln!(uart, "\npanic: {info}").ok();
    // No more feeding: the watchdog resets the board into FEL.
    loop {
        uart.poll_reset_request();
    }
}
