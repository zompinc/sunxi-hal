//! Pin multiplexing on the main pin controller (ports PC to PI).
//!
//! Each port has four configuration registers with a 3-bit function field per
//! pin (in 4-bit slots), then data, drive and pull registers. Ports are 0x24
//! bytes apart, port A first.

use crate::mmio;

/// Base address of the main pin controller.
pub const BASE: usize = 0x0300_B000;

const PORT_STRIDE: usize = 0x24;
const PULL0: usize = 0x1C;

/// A port of the main pin controller.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
#[expect(missing_docs, reason = "the variants are the port letters")]
pub enum Port {
    C = 2,
    F = 5,
    G = 6,
    H = 7,
    I = 8,
}

/// A pin's internal pull resistor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Pull {
    /// No pull resistor.
    None = 0,
    /// Pull up.
    Up = 1,
    /// Pull down.
    Down = 2,
}

/// Function numbers that the drivers here use.
pub mod function {
    /// Input, the reset state of most pins is `DISABLED`.
    pub const INPUT: u8 = 0;
    /// Output.
    pub const OUTPUT: u8 = 1;
    /// PH0 and PH1: UART0 TX and RX.
    pub const PH_UART0: u8 = 2;
    /// The reset state: the pin's input and output are off.
    pub const DISABLED: u8 = 7;
}

fn port_base(port: Port) -> usize {
    BASE + port as usize * PORT_STRIDE
}

/// Selects the function of pin `pin` of `port`.
///
/// # Panics
///
/// If `pin` is above 31 or `function` above 7.
pub fn set_function(port: Port, pin: u8, function: u8) {
    assert!(pin < 32 && function < 8);
    let reg = port_base(port) + usize::from(pin / 8) * 4;
    let shift = u32::from(pin % 8) * 4;
    mmio::modify(reg, 0x7 << shift, u32::from(function) << shift);
}

/// Sets the pull resistor of pin `pin` of `port`.
///
/// # Panics
///
/// If `pin` is above 31.
pub fn set_pull(port: Port, pin: u8, pull: Pull) {
    assert!(pin < 32);
    let reg = port_base(port) + PULL0 + usize::from(pin / 16) * 4;
    let shift = u32::from(pin % 16) * 2;
    mmio::modify(reg, 0x3 << shift, (pull as u32) << shift);
}
