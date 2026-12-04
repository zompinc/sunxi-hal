//! Clock control unit (CCU): bus clock gates and resets.
//!
//! Only what the drivers here use so far. The boot ROM leaves the bus clocks
//! at their reset values: APB2, which clocks the UARTs and I2C, runs from the
//! 24 MHz oscillator undivided.

use crate::mmio;

/// Base address of the CCU.
pub const BASE: usize = 0x0300_1000;

/// The UART bus gate and reset register: bit `n` gates UART `n`, bit
/// `16 + n` releases its reset.
const UART_BGR: usize = BASE + 0x90C;

/// The frequency of APB2 as the boot ROM leaves it, in Hz.
pub const APB2_HZ: u32 = 24_000_000;

/// Opens the bus clock gate of UART `n` and takes it out of reset.
///
/// # Panics
///
/// If `n` is not 0 to 5.
pub fn enable_uart(n: u8) {
    assert!(n <= 5, "the H616 has UART0 to UART5");
    let gate = 1 << n;
    let reset = 1 << (16 + n);
    // Assert the reset first, so the UART starts from its reset state even if
    // something before us used it.
    mmio::modify(UART_BGR, gate | reset, 0);
    mmio::modify(UART_BGR, 0, gate);
    mmio::modify(UART_BGR, 0, reset);
}
