//! The RTC block: for now only its 32 kHz clock output (X32KFOUT, on PG10),
//! which the Wi-Fi and Bluetooth module needs as its low-power clock.

use crate::mmio;

/// Base address of the RTC.
pub const BASE: usize = 0x0700_0000;

/// The 32 kHz output: enable in bit 0, source in bits 2:1, and the gate of
/// the 24 MHz oscillator's divided-down 32 kHz in bit 16.
const LOSC_OUT_GATING: usize = BASE + 0x60;
const OUT_ENABLE: u32 = 1 << 0;
const OUT_SOURCE_SHIFT: u32 = 1;
/// Source 2: the 24 MHz oscillator divided down, which is as stable as the
/// crystal (sources 0 and 1 are the RTC's own oscillator and a PLL).
const OUT_SOURCE_OSC24M: u32 = 2;
const OSC24M_32K_GATE: u32 = 1 << 16;

/// Drives the 32 kHz clock out of the RTC from the 24 MHz oscillator. The
/// caller routes PG10 to it.
pub fn enable_32k_output() {
    mmio::modify(
        LOSC_OUT_GATING,
        (0b11 << OUT_SOURCE_SHIFT) | OUT_ENABLE,
        OSC24M_32K_GATE | (OUT_SOURCE_OSC24M << OUT_SOURCE_SHIFT),
    );
    mmio::modify(LOSC_OUT_GATING, 0, OUT_ENABLE);
}
