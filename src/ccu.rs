//! Clock control unit (CCU): bus clock gates, resets and module clocks.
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

/// The SD/MMC module clocks, one per controller: source in bits 25:24,
/// divider N (1, 2, 4 or 8) in bits 9:8, divider M (1 to 16) in bits 3:0, and
/// the gate in bit 31.
const SMHC0_CLK: usize = BASE + 0x830;
/// The SD/MMC bus gate and reset register: bit `n` gates controller `n`,
/// bit `16 + n` releases its reset.
const SMHC_BGR: usize = BASE + 0x84C;

/// A source for an SD/MMC module clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum MmcSource {
    /// The 24 MHz oscillator.
    Osc24M = 0,
    /// `PLL_PERI0(2X)`, 1.2 GHz once U-Boot's SPL has set the PLL up; the
    /// boot ROM alone may leave it off.
    PllPeri0x2 = 1,
}

impl MmcSource {
    /// The source's frequency, in Hz.
    #[must_use]
    pub const fn hz(self) -> u32 {
        match self {
            Self::Osc24M => 24_000_000,
            Self::PllPeri0x2 => 1_200_000_000,
        }
    }
}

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

/// Opens the bus clock gate of SD/MMC controller `n` and takes it out of
/// reset.
///
/// # Panics
///
/// If `n` is not 0 to 2.
pub fn enable_mmc(n: u8) {
    assert!(n <= 2, "the H616 has SD/MMC controllers 0 to 2");
    let gate = 1 << n;
    let reset = 1 << (16 + n);
    mmio::modify(SMHC_BGR, gate | reset, 0);
    mmio::modify(SMHC_BGR, 0, gate);
    mmio::modify(SMHC_BGR, 0, reset);
}

/// Sets SD/MMC controller `n`'s module clock to `source / div_n / div_m`, and
/// turns it on; returns the rate in Hz. In the new timing mode the
/// controller halves it again for the card.
///
/// # Panics
///
/// If `n` is not 0 to 2, `div_n` not 1, 2, 4 or 8, or `div_m` not 1 to 16.
#[must_use]
pub fn set_mmc_clock(n: u8, source: MmcSource, div_n: u32, div_m: u32) -> u32 {
    assert!(n <= 2, "the H616 has SD/MMC controllers 0 to 2");
    assert!(matches!(div_n, 1 | 2 | 4 | 8) && (1..=16).contains(&div_m));
    let reg = SMHC0_CLK + usize::from(n) * 4;
    let value = ((source as u32) << 24) | (div_n.trailing_zeros() << 8) | (div_m - 1);
    // Change the dividers with the gate shut, then open it.
    mmio::write(reg, value);
    mmio::write(reg, value | (1 << 31));
    source.hz() / div_n / div_m
}

/// `PLL_PERI0`'s control register: enable in bit 31, lock in bit 28,
/// factor N - 1 in bits 15:8, dividers in bits 1 and 0.
const PLL_PERI0_CTRL: usize = BASE + 0x020;

/// Whether `PLL_PERI0` runs, locked, at its usual 1.2 GHz (2X), as U-Boot's
/// SPL leaves it. The boot ROM alone may leave it off.
#[must_use]
pub fn pll_peri0_ready() -> bool {
    mmio::read(PLL_PERI0_CTRL) & 0x9000_FF03 == 0x9000_3100
}

/// The Crypto Engine's module clock: source in bit 24, divider N (1, 2, 4
/// or 8) in bits 9:8, divider M (1 to 16) in bits 3:0, and the gate in bit
/// 31.
const CE_CLK: usize = BASE + 0x680;
/// The Crypto Engine's bus gate (bit 0) and reset (bit 16).
const CE_BGR: usize = BASE + 0x68C;
/// The MBUS gates of the bus masters that reach DRAM themselves.
const MBUS_GATES: usize = BASE + 0x804;
/// The Crypto Engine's gate in `MBUS_GATES`.
const MBUS_CE: u32 = 1 << 2;

/// Clocks the Crypto Engine at 300 MHz, its maximum (`PLL_PERI0(2X)` / 4),
/// opens its bus and MBUS gates and takes it out of reset. Starts it from
/// its reset state each time.
pub fn enable_ce() {
    let value = ((MmcSource::PllPeri0x2 as u32) << 24) | 3;
    mmio::write(CE_CLK, value);
    mmio::write(CE_CLK, value | (1 << 31));
    mmio::modify(CE_BGR, 1 | (1 << 16), 0);
    mmio::modify(CE_BGR, 0, 1);
    mmio::modify(CE_BGR, 0, 1 << 16);
    mmio::modify(MBUS_GATES, 0, MBUS_CE);
}

/// SPI0's module clock: source in bits 26:24 (0 is the 24 MHz oscillator),
/// divider N (1, 2, 4 or 8) in bits 9:8, divider M (1 to 16) in bits 3:0,
/// and the gate in bit 31.
const SPI0_CLK: usize = BASE + 0x940;
/// The SPI bus gate and reset register: bit `n` gates SPI `n`, bit `16 + n`
/// releases its reset.
const SPI_BGR: usize = BASE + 0x96C;

/// Where SPI0's module clock comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpiSource {
    /// The 24 MHz oscillator.
    Osc24M = 0,
    /// `PLL_PERI0(1X)`, 600 MHz once U-Boot's SPL has set the PLL up
    /// ([`pll_peri0_ready`]).
    PllPeri0 = 1,
}

impl SpiSource {
    /// The source's frequency, in Hz.
    #[must_use]
    pub const fn hz(self) -> u32 {
        match self {
            Self::Osc24M => 24_000_000,
            Self::PllPeri0 => 600_000_000,
        }
    }
}

/// Clocks SPI0 at `source / div_m`, opens its bus gate and takes it out of
/// reset, from its reset state each time; returns the rate in Hz. The
/// controller may divide the clock further for the bus.
///
/// # Panics
///
/// If `div_m` is not 1 to 16.
#[must_use]
pub fn enable_spi0(source: SpiSource, div_m: u32) -> u32 {
    assert!((1..=16).contains(&div_m));
    let value = ((source as u32) << 24) | (div_m - 1);
    mmio::write(SPI0_CLK, value);
    mmio::write(SPI0_CLK, value | (1 << 31));
    mmio::modify(SPI_BGR, 1 | (1 << 16), 0);
    mmio::modify(SPI_BGR, 0, 1);
    mmio::modify(SPI_BGR, 0, 1 << 16);
    source.hz() / div_m
}
