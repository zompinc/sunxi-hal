//! Bare-metal drivers for the Allwinner H618 (4 x Cortex-A53), as found on
//! the Orange Pi Zero 2W.
//!
//! The H618 is an H616 with more L2 cache; Allwinner's documentation, U-Boot
//! and Linux call the family H616, and so does this crate where the two are
//! the same.
//!
//! Programs start in `AArch64` at EL3 on core 0, with the MMU and caches off,
//! from a warm reset that `sunxi-run` requests over FEL (see [`rt`]).

#![no_std]

pub mod bt_ini;
pub mod ccu;
#[cfg(feature = "critical-section")]
mod critical;
#[cfg(feature = "embassy")]
pub mod embassy;
pub mod gpio;
pub mod irq;
pub mod memlog;
pub mod mmc;
mod mmio;
pub mod mmu;
pub mod rng;
#[cfg(feature = "rt")]
pub mod rt;
pub mod rtc;
pub mod sdio;
pub mod sha256;
pub mod timer;
pub mod uart;
#[cfg(feature = "usb")]
pub mod usb;
pub mod uwe5622;
pub mod uwe5622_bt;
#[cfg(feature = "net")]
pub mod uwe5622_net;
pub mod uwe5622_wifi;
pub mod watchdog;
pub mod wifi_ini;
pub mod wpa2;
