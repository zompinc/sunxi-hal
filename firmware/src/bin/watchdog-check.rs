//! Checks the watchdog safety net: arms it, says so, then hangs without
//! feeding it. The board should reset into FEL by itself about 2 s later,
//! so the next `cargo run` finds FEL without asking for a reset.

#![no_std]
#![no_main]

use core::fmt::Write;
use sunxi_hal::{uart::Uart0, watchdog};

sunxi_hal::entry!(main);

fn main() -> ! {
    watchdog::start(2000);
    let mut uart = Uart0::new(115_200);
    writeln!(
        uart,
        "\nsunxi-hal {} watchdog-check: hanging; FEL in about 2 s",
        env!("FIRMWARE_VERSION")
    )
    .ok();
    loop {
        core::hint::spin_loop();
    }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    loop {
        core::hint::spin_loop();
    }
}
