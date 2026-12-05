//! The system watchdog: resets the board on request, or when a program stops
//! feeding it.
//!
//! A reset goes back through the boot ROM, which boots from the SD card
//! again. With `fel-sdboot.sunxi` on the card that means FEL, where
//! `sunxi-run` can load the next program. A program that calls [`start`] and
//! then [`feed`]s from its main loop therefore falls back into FEL by itself
//! when it hangs or panics, with no reset request over the console.

use crate::mmio;

/// Base address of the watchdog (the H6-style one in the timer block).
pub const BASE: usize = 0x0300_90A0;

const CTRL: usize = BASE + 0x10;
const CFG: usize = BASE + 0x14;
const MODE: usize = BASE + 0x18;

/// `CTRL`: restart the count; the key must accompany it.
const CTRL_RESTART: u32 = 1;
const CTRL_KEY: u32 = 0xA57 << 1;
/// `CFG`: a timeout resets the whole system.
const CFG_SYSTEM_RESET: u32 = 1;
/// `MODE`: enabled; the interval index goes in bits 7:4.
const MODE_ENABLE: u32 = 1;
const MODE_INTERVAL_SHIFT: u32 = 4;

/// The intervals the watchdog offers, by index, in milliseconds.
const INTERVALS_MS: [u32; 12] = [
    500, 1000, 2000, 3000, 4000, 5000, 6000, 8000, 10_000, 12_000, 14_000, 16_000,
];

/// Starts the watchdog: unless [`feed`] is called at least every
/// `timeout_ms`, rounded up to an interval the hardware offers, it resets
/// the board.
///
/// # Panics
///
/// If `timeout_ms` is above 16 000, the longest interval.
pub fn start(timeout_ms: u32) {
    let index = INTERVALS_MS
        .iter()
        .position(|&ms| ms >= timeout_ms)
        .expect("the watchdog waits at most 16 s");
    mmio::write(CFG, CFG_SYSTEM_RESET);
    #[expect(clippy::cast_possible_truncation, reason = "index < 12")]
    let index = index as u32;
    mmio::write(MODE, (index << MODE_INTERVAL_SHIFT) | MODE_ENABLE);
    feed();
}

/// Restarts the watchdog's count.
pub fn feed() {
    mmio::write(CTRL, CTRL_KEY | CTRL_RESTART);
}

/// Resets the board through the watchdog, about half a second from now.
pub fn reset() -> ! {
    mmio::write(CFG, CFG_SYSTEM_RESET);
    mmio::write(MODE, MODE_ENABLE);
    feed();
    loop {
        core::hint::spin_loop();
    }
}
