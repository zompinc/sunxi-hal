//! The SPI NOR flash layout an Orange Pi Zero 2W boots from with
//! sunxi-hal, shared by the board (`sunxi_hal::flash_boot`, the
//! boot-select program) and the PC tool that builds images (sunxi-run).
//! The slot format, the boot log and the code for both are in
//! [ab-boot](ab_boot), which this crate re-exports.
//!
//! | Offset     | Size    | Holds                                                    |
//! | ---------- | ------- | -------------------------------------------------------- |
//! | `0x000000` | 1 MiB   | U-Boot's SPL, which the boot ROM runs                    |
//! | `0x100000` | 1 MiB   | boot-select, as the U-Boot legacy image the SPL loads    |
//! | `0x200000` | 6 MiB   | [`Slot::A`]: a program and its files ([`slot`])          |
//! | `0x800000` | 6 MiB   | [`Slot::B`]                                              |
//! | `0xE00000` | 1.98 MiB | free                                                    |
//! | `0xFFC000` | 8 KiB   | the boot log ([`log`]): which slot boots                 |
//! | `0xFFE000` | 8 KiB   | Bluetooth link keys (aa-dongle's key store)              |

#![no_std]

use core::ops::Range;

#[cfg(feature = "update")]
pub use ab_boot::update;
pub use ab_boot::{Layout, LogArea, Slot, from_handoff, handoff, log, slot};

/// The flash's erase unit.
pub const SECTOR: u32 = 4096;
/// Flash offset of U-Boot's SPL, where the boot ROM looks.
pub const BOOT: u32 = 0;
/// Flash offset of boot-select, where the SPL looks (U-Boot's
/// `CONFIG_SYS_SPI_U_BOOT_OFFS`).
pub const SELECTOR: u32 = 0x10_0000;
/// Bytes each program slot holds.
pub const SLOT_SIZE: u32 = 0x60_0000;
/// The two sectors of the boot log, written in turn.
pub const BOOT_LOG: [u32; 2] = [0xFF_C000, 0xFF_D000];
/// The two sectors aa-dongle keeps Bluetooth link keys in, written in turn.
pub const LINK_KEYS: [u32; 2] = [0xFF_E000, 0xFF_F000];
/// The DRAM a slot's files may load into: from DRAM's start up to
/// boot-select, which runs from the top 16 MiB of the smallest board's
/// 1 GiB.
pub const LOAD_RANGE: Range<u32> = 0x4000_0000..0x7F00_0000;

/// Where the slots and the boot log are, for ab-boot: slot A right after
/// boot-select, slot B after it.
pub const LAYOUT: Layout = Layout {
    slots: [0x20_0000, 0x80_0000],
    slot_size: SLOT_SIZE,
    load_range: LOAD_RANGE,
    log: LogArea {
        at: BOOT_LOG,
        size: SECTOR,
    },
};

const _: () = assert!(LAYOUT.is_valid());
// Slot A follows boot-select's megabyte, the slots end before the log, and
// the link keys fill the end of the 16 MiB chip after it.
const _: () = assert!(LAYOUT.slots[0] == SELECTOR + 0x10_0000);
const _: () = assert!(LAYOUT.slots[1] + SLOT_SIZE <= BOOT_LOG[0]);
const _: () = assert!(BOOT_LOG[1] + SECTOR == LINK_KEYS[0]);
const _: () = assert!(LINK_KEYS[1] + SECTOR == 0x100_0000);
