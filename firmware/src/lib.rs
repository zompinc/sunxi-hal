//! What the programs in `src/bin` share. Each program is its own binary
//! crate and uses this one as `sunxi_hal_firmware`, as a .NET app
//! references a class library.

#![no_std]

pub mod net_test;
pub mod usb_host_test;
