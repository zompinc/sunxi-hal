//! Booting from the SPI NOR flash: its layout, and the files a program
//! needs (the UWE5622's firmware and `.ini` files) kept there.
//!
//! At power-on with no bootable SD card, the boot ROM runs U-Boot's SPL
//! from flash offset 0; it sets up DRAM, loads the program's image from
//! [`SLOT_A`] to the address in its header and starts it at EL3, as
//! `sunxi-run` does over FEL. `sunxi-run --image` builds the whole image
//! and `spi-write` writes it (see the README).
//!
//! Under `sunxi-run` the files arrive in DRAM by `--data`. Booted from
//! flash, [`load_files`] copies them from [`FILES`] to the same addresses,
//! in the same form (a 32-bit length, then the bytes), so the program reads
//! them with [`sunxi_run::data`](crate::sunxi_run::data) either way.
//!
//! The file table at [`FILES`], all words little-endian:
//!
//! | Offset     | Contents                                                        |
//! | ---------- | --------------------------------------------------------------- |
//! | 0          | `SXFL`                                                          |
//! | 4          | number of files, at most [`MAX_FILES`]                          |
//! | 8 + 12 * i | file `i`: DRAM address, length, offset of its bytes from `FILES` |
//!
//! `tools/sunxi-run` writes the same format.

use crate::mmio;
use crate::spi::Spi0;
use crate::spi_nor::{self, SpiNor};
use embedded_storage::nor_flash::ReadNorFlash;

/// Flash offset of U-Boot's SPL, where the boot ROM looks (1 MiB).
pub const BOOT: u32 = 0;
/// Flash offset of the program image the SPL loads (4 MiB).
pub const SLOT_A: u32 = 0x10_0000;
/// Flash offset of the second program slot, for updates (4 MiB).
pub const SLOT_B: u32 = 0x50_0000;
/// Flash offset of the file table and files (2 MiB).
pub const FILES: u32 = 0x90_0000;
/// The two 4 KiB sectors aa-dongle keeps Bluetooth link keys in, written
/// in turn.
pub const LINK_KEYS: [u32; 2] = [0xFF_E000, 0xFF_F000];

/// Bytes each program slot holds.
pub const SLOT_SIZE: u32 = SLOT_B - SLOT_A;
/// Bytes the file area holds.
pub const FILES_SIZE: u32 = 0x20_0000;
/// The most files the table lists.
pub const MAX_FILES: usize = 16;
const MAGIC: [u8; 4] = *b"SXFL";

/// Where the boot ROM put the header of the SPL it ran.
const SPL_HEADER: usize = 0x2_0000;

/// A failed load of the files from flash.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// Reading the flash failed.
    Flash(spi_nor::Error),
    /// No file table at [`FILES`].
    NoTable,
    /// A table entry points outside the file area or outside DRAM.
    BadEntry(usize),
}

impl From<spi_nor::Error> for Error {
    fn from(e: spi_nor::Error) -> Self {
        Self::Flash(e)
    }
}

/// Whether the boot ROM started the SPL from boot media (here, the flash)
/// rather than `sunxi-run` starting it over FEL: `sunxi-run` changes the
/// header's signature to `eGON.FEL`, and the boot ROM leaves `eGON.BT0`.
#[must_use]
pub fn booted_from_flash() -> bool {
    let word = |i: usize| mmio::read(SPL_HEADER + 4 + 4 * i).to_le_bytes();
    let (a, b) = (word(0), word(1));
    a == *b"eGON" && b == *b".BT0"
}

/// If the board booted from flash, copies the files in the flash's file
/// table to DRAM where `sunxi-run --data` would have put them, and returns
/// how many; otherwise does nothing and returns 0. Uses SPI0 and gives it
/// back reset. Call [`timer::init`](crate::timer::init) first.
///
/// # Errors
///
/// [`Error`] if the table is missing or bad, or the flash cannot be read.
pub fn load_files() -> Result<usize, Error> {
    if !booted_from_flash() {
        return Ok(0);
    }
    let mut flash = SpiNor::new(Spi0::new(12_000_000))?;
    let mut head = [0u8; 8 + 12 * MAX_FILES];
    flash.read(FILES, &mut head)?;
    let word = |at: usize| u32::from_le_bytes([head[at], head[at + 1], head[at + 2], head[at + 3]]);
    if head[..4] != MAGIC || word(4) as usize > MAX_FILES {
        return Err(Error::NoTable);
    }
    let count = word(4) as usize;
    for i in 0..count {
        let (addr, len, offset) = (word(8 + 12 * i), word(12 + 12 * i), word(16 + 12 * i));
        let in_files = offset.checked_add(len).is_some_and(|end| end <= FILES_SIZE);
        let in_dram = addr >= 0x4000_0000
            && addr
                .checked_add(len + 4)
                .is_some_and(|end| end < 0x8000_0000);
        if !in_files || !in_dram || addr % 4 != 0 {
            return Err(Error::BadEntry(i));
        }
        flash.read(FILES + offset, dram(addr as usize + 4, len as usize))?;
        mmio::write(addr as usize, len);
    }
    Ok(count)
}

#[allow(unsafe_code)]
fn dram(at: usize, len: usize) -> &'static mut [u8] {
    // SAFETY: `load_files` checked `at..at + len` lies in DRAM, which the
    // SPL set up; it is where `sunxi-run --data` would write, which the
    // program keeps free for these files.
    unsafe { core::slice::from_raw_parts_mut(at as *mut u8, len) }
}
