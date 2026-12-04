//! The system watchdog, used to reset the board.
//!
//! A reset goes back through the boot ROM, which boots from the SD card
//! again. With `fel-sdboot.sunxi` on the card that means FEL, where
//! `sunxi-run` can load the next program.

use crate::mmio;

/// Base address of the watchdog (the H6-style one in the timer block).
pub const BASE: usize = 0x0300_90A0;

const CFG: usize = BASE + 0x14;
const MODE: usize = BASE + 0x18;

/// `CFG`: a timeout resets the whole system.
const CFG_SYSTEM_RESET: u32 = 1;
/// `MODE`: enabled, with the shortest interval (0.5 s) in bits 7:4.
const MODE_ENABLE: u32 = 1;

/// Resets the board through the watchdog, about half a second from now.
pub fn reset() -> ! {
    mmio::write(CFG, CFG_SYSTEM_RESET);
    mmio::write(MODE, MODE_ENABLE);
    loop {
        core::hint::spin_loop();
    }
}
