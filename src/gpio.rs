//! Pin multiplexing on the main pin controller (ports PC to PI).
//!
//! Each port has four configuration registers with a 3-bit function field per
//! pin (in 4-bit slots), then data, drive and pull registers. Ports are 0x24
//! bytes apart, port A first.

use crate::mmio;

/// Base address of the main pin controller.
pub const BASE: usize = 0x0300_B000;

const PORT_STRIDE: usize = 0x24;
const DATA: usize = 0x10;
const DRV0: usize = 0x14;
const PULL0: usize = 0x1C;
/// Each bit selects a port's I/O voltage mode: set for 1.8 V, clear for
/// 3.3 V. The supply itself comes from the board (VCC-Px).
const POW_MOD_SEL: usize = BASE + 0x340;
/// Each bit set means the port's supply is between 1.8 V and 2.5 V.
const POW_MOD_CTL: usize = BASE + 0x344;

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
    /// PF0 to PF5: MMC0 (the card slot) data 1, data 0, clock, command,
    /// data 3 and data 2.
    pub const PF_MMC0: u8 = 2;
    /// PG0 to PG5: MMC1 (SDIO) clock, command and data 0 to 3.
    pub const PG_MMC1: u8 = 2;
    /// PC0, PC2, PC3 and PC4: SPI0 clock, MOSI, chip select 0 and MISO
    /// (the board's SPI NOR flash).
    pub const PC_SPI0: u8 = 4;
    /// PG10: the RTC's 32 kHz clock output (X32KFOUT).
    pub const PG_X32KFOUT: u8 = 3;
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

/// Drives pin `pin` of `port` high or low, once it is an output.
///
/// # Panics
///
/// If `pin` is above 31.
pub fn write(port: Port, pin: u8, high: bool) {
    assert!(pin < 32);
    let bit = 1 << pin;
    let reg = port_base(port) + DATA;
    if high {
        mmio::modify(reg, 0, bit);
    } else {
        mmio::modify(reg, bit, 0);
    }
}

/// Sets the drive strength of pin `pin` of `port`, 0 (weakest) to 3.
///
/// # Panics
///
/// If `pin` is above 31 or `level` above 3.
pub fn set_drive(port: Port, pin: u8, level: u8) {
    assert!(pin < 32 && level < 4);
    let reg = port_base(port) + DRV0 + usize::from(pin / 16) * 4;
    let shift = u32::from(pin % 16) * 2;
    mmio::modify(reg, 0x3 << shift, u32::from(level) << shift);
}

/// Sets `port`'s I/O to 1.8 V mode, to match a 1.8 V supply on its VCC pin.
pub fn set_1v8(port: Port) {
    let bit = 1 << (port as u32);
    mmio::modify(POW_MOD_SEL, 0, bit);
    mmio::modify(POW_MOD_CTL, bit, 0);
}
