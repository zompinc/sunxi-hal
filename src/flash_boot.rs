//! Booting from the SPI NOR flash, from two program slots, so an update
//! that fails leaves the board on the program it had.
//!
//! At power-on with no bootable SD card, the boot ROM runs U-Boot's SPL
//! from flash offset 0; it sets up DRAM and starts boot-select (a program
//! in `firmware/`) from 1 MiB. boot-select reads the boot log, copies the
//! chosen slot's program and files to DRAM with [`load_slot`], checks
//! their SHA-256 and starts the program with [`start`], passing the slot in
//! `x0`. The layout, the slot format and the boot log are in the
//! [`sunxi_flash`] crate, which `sunxi-run --image` and `--slot` build
//! images with.
//!
//! A slot's files land where `sunxi-run --data` would put them, in the same
//! form, so a program reads them with
//! [`sunxi_run::data`](crate::sunxi_run::data) however it started.
//!
//! An update writes the slot not running ([`update_slot`]) with a
//! [`SlotWriter`] and, once it checks out, asks for it to be tried
//! ([`BootLog::try_slot`]). Started from it, the program calls
//! [`confirm`] once it knows it works. If it never does (it hangs, and the
//! watchdog boot-select leaves running resets the board), boot-select goes
//! back to the old slot when the tries run out. A program started from
//! flash must therefore feed the watchdog.

pub use sunxi_flash::log::{BootLog, State, Trial};
pub use sunxi_flash::slot::{self, Header, SlotWriter, WriteError};
pub use sunxi_flash::{BOOT_LOG, LINK_KEYS, LOAD_RANGE, SLOT_SIZE, Slot};

use crate::spi::Spi0;
use crate::spi_nor::{self, SpiNor};
use embedded_storage::nor_flash::ReadNorFlash;

/// The SPI clock boot-select and [`confirm`] use: a rate the manual gives
/// sample timing for, well inside what the board manages (spi-flash reads
/// the whole chip without an error at 24 to 100 MHz).
pub const HZ: u32 = 60_000_000;

/// A failed load or flash access.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// The flash failed.
    Flash(spi_nor::Error),
    /// The slot is not bootable.
    Slot(slot::Error),
}

impl From<spi_nor::Error> for Error {
    fn from(e: spi_nor::Error) -> Self {
        Self::Flash(e)
    }
}

/// The flash, on SPI0 at [`HZ`].
///
/// # Errors
///
/// If the flash does not answer, or is not one [`SpiNor`] knows.
pub fn flash() -> Result<SpiNor, spi_nor::Error> {
    SpiNor::new(Spi0::new(HZ))
}

/// The slot boot-select started this program from, or `None` if something
/// else started it (`sunxi-run` over USB).
#[cfg(feature = "rt")]
#[must_use]
pub fn running_slot() -> Option<Slot> {
    sunxi_flash::from_handoff(crate::rt::boot_arg())
}

/// The slot an update should write: the one not running, or if this
/// program did not start from flash, the one not confirmed.
#[cfg(feature = "rt")]
#[must_use]
pub fn update_slot(state: &State) -> Slot {
    running_slot().unwrap_or(state.confirmed).other()
}

/// The running program works: if it started from a slot that is on trial
/// (or not yet confirmed), boot that slot from now on. Returns whether
/// that changed anything; it only reads the log when nothing changes. Uses
/// SPI0. Call [`timer::init`](crate::timer::init) first.
///
/// # Errors
///
/// If the flash fails.
#[cfg(feature = "rt")]
pub fn confirm() -> Result<bool, spi_nor::Error> {
    let Some(slot) = running_slot() else {
        return Ok(false);
    };
    BootLog::open(flash()?)?.confirm(slot)
}

/// For boot-select: copies `slot`'s program and files to DRAM, then checks
/// them against the slot's digest there.
///
/// # Errors
///
/// [`Error::Slot`] if the slot is not bootable, [`Error::Flash`] if the
/// flash fails.
pub fn load_slot(flash: &mut SpiNor, slot: Slot) -> Result<Header, Error> {
    let mut bytes = [0; slot::HEADER_SIZE];
    flash.read(slot.offset(), &mut bytes)?;
    let header = Header::parse(&bytes).map_err(Error::Slot)?;
    let mut verifier = header.verifier();
    for e in header.entries() {
        let dest = dram(e.addr as usize, e.len as usize);
        flash.read(slot.offset() + e.offset, dest)?;
        verifier.update(dest);
    }
    verifier.finish().map_err(Error::Slot)?;
    Ok(header)
}

#[allow(unsafe_code)]
fn dram(at: usize, len: usize) -> &'static mut [u8] {
    // SAFETY: `Header::parse` checked `at..at + len` lies in LOAD_RANGE:
    // DRAM, which the SPL set up, below boot-select's own code and stack
    // (link-boot.x), and boot-select is the only program running.
    unsafe { core::slice::from_raw_parts_mut(at as *mut u8, len) }
}

/// For boot-select: starts the program [`load_slot`] loaded, at EL3 with
/// the slot in `x0` for [`running_slot`].
///
/// # Safety
///
/// `header` must come from a successful [`load_slot`] of `slot`, with
/// nothing written to that DRAM since. The MMU and data cache must be off
/// ([`mmu::disable`](crate::mmu::disable) after [`mmu::enable`](crate::mmu::enable)),
/// so the program's bytes are in DRAM and it starts as `sunxi-run` would
/// start it.
#[allow(unsafe_code)]
pub unsafe fn start(slot: Slot, header: &Header) -> ! {
    // SAFETY: the caller guarantees the program is in DRAM at its entry
    // point. The instruction cache is invalidated first, as it may hold
    // what was there before.
    unsafe {
        core::arch::asm!(
            "ic iallu",
            "dsb sy",
            "isb",
            "br {entry}",
            entry = in(reg) u64::from(header.entry),
            in("x0") sunxi_flash::handoff(slot),
            options(noreturn, nostack),
        )
    }
}
