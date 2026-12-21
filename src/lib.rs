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
pub mod flash_boot;
pub mod gpio;
pub mod irq;
pub mod memlog;
pub mod mmc;
mod mmio;
pub mod mmu;
#[cfg(any(feature = "usb", feature = "usb-function"))]
mod musb;
pub mod rng;
#[cfg(feature = "rt")]
pub mod rt;
pub mod rtc;
pub mod sdio;
pub mod sid;
pub mod spi;
pub mod spi_nor;
pub mod sunxi_run;
pub mod timer;
pub mod uart;
#[cfg(feature = "usb")]
pub mod usb;
#[cfg(feature = "usb-function")]
pub mod usb_function;
pub mod usb_host;
pub mod uwe5622;
pub mod uwe5622_bt;
#[cfg(feature = "net")]
pub mod uwe5622_net;
pub mod uwe5622_wifi;
pub mod watchdog;
pub mod wifi_ini;

/// Runs `future` to completion on this core by polling it in a loop: for
/// the async parts of drivers (such as [`uwe5622_wifi`]'s commands) in a
/// program with no executor.
pub fn block_on<F: core::future::Future>(future: F) -> F::Output {
    let mut future = core::pin::pin!(future);
    let mut cx = core::task::Context::from_waker(core::task::Waker::noop());
    loop {
        if let core::task::Poll::Ready(value) = future.as_mut().poll(&mut cx) {
            return value;
        }
    }
}
