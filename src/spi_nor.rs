//! The board's SPI NOR flash (16 MiB on the Orange Pi Zero 2W), on
//! [`Spi0`], through `embedded-storage`'s `NorFlash` traits.
//!
//! Only the commands every 25-series NOR chip has: JEDEC ID (`9F`), read
//! (`03`), write enable (`06`), page program (`02`, up to 256 bytes within
//! a page), 4 KiB sector erase (`20`) and read status (`05`). Addresses are
//! 3 bytes, which reach 16 MiB.

use crate::spi::{self, Spi0};
use crate::timer;
use embedded_storage::nor_flash::{
    self, ErrorType, NorFlash, NorFlashError, NorFlashErrorKind, ReadNorFlash,
};

const READ_ID: u8 = 0x9F;
/// Fast Read: a dummy byte after the address, then data at any rate the
/// chip takes (plain Read, 0x03, is limited to about 50 MHz).
const FAST_READ: u8 = 0x0B;
const WRITE_ENABLE: u8 = 0x06;
const PAGE_PROGRAM: u8 = 0x02;
const SECTOR_ERASE: u8 = 0x20;
const READ_STATUS: u8 = 0x05;
/// Status bit 0: an erase or program is still running.
const STATUS_BUSY: u8 = 1 << 0;

/// Bytes one page program may write; it must not cross a page boundary.
pub const PAGE: usize = 256;
/// The smallest erasable unit.
pub const SECTOR: usize = 4096;
/// How much one read command asks for; any length works, this keeps each
/// exchange well inside the controller's 24-bit counter.
const READ_CHUNK: usize = 64 * 1024;
/// Data sheets give at most about 3 ms for a page and 400 ms for a sector.
const PAGE_TIMEOUT_US: u64 = 20_000;
const SECTOR_TIMEOUT_US: u64 = 2_000_000;

/// A failed flash operation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// The bus transfer failed.
    Spi(spi::Error),
    /// The chip stayed busy past its timeout.
    Busy,
    /// The JEDEC ID is not that of a 3-byte-address NOR chip of 64 KiB to
    /// 16 MiB (or nothing answered: all `FF` or all `00`).
    UnknownChip([u8; 3]),
    /// An offset or length is not aligned as the operation needs.
    NotAligned,
    /// An offset or length runs past the end of the chip.
    OutOfBounds,
}

impl From<spi::Error> for Error {
    fn from(e: spi::Error) -> Self {
        Self::Spi(e)
    }
}

impl From<NorFlashErrorKind> for Error {
    fn from(kind: NorFlashErrorKind) -> Self {
        match kind {
            NorFlashErrorKind::NotAligned => Self::NotAligned,
            NorFlashErrorKind::OutOfBounds => Self::OutOfBounds,
            _ => Self::Busy,
        }
    }
}

impl NorFlashError for Error {
    fn kind(&self) -> NorFlashErrorKind {
        match self {
            Self::NotAligned => NorFlashErrorKind::NotAligned,
            Self::OutOfBounds => NorFlashErrorKind::OutOfBounds,
            _ => NorFlashErrorKind::Other,
        }
    }
}

/// The SPI NOR chip on [`Spi0`]'s chip select 0.
pub struct SpiNor {
    spi: Spi0,
    id: [u8; 3],
    capacity: usize,
}

impl SpiNor {
    /// Reads the chip's JEDEC ID and takes its size from it.
    ///
    /// # Errors
    ///
    /// [`Error::UnknownChip`] if the ID gives no size this driver handles,
    /// or [`Error::Spi`].
    pub fn new(spi: Spi0) -> Result<Self, Error> {
        let mut flash = Self {
            spi,
            id: [0; 3],
            capacity: 0,
        };
        let mut id = [0; 3];
        flash.command(&[READ_ID], &mut id)?;
        // The third byte is log2 of the size in bytes on most chips: 0x18 is
        // 16 MiB. Larger chips need 4-byte addresses.
        if !(0x10..=0x18).contains(&id[2]) || id == [0xFF; 3] || id == [0; 3] {
            return Err(Error::UnknownChip(id));
        }
        flash.id = id;
        flash.capacity = 1 << id[2];
        Ok(flash)
    }

    /// The JEDEC ID: manufacturer, memory type, capacity.
    #[must_use]
    pub fn jedec_id(&self) -> [u8; 3] {
        self.id
    }

    /// Gives the bus back.
    #[must_use]
    pub fn release(self) -> Spi0 {
        self.spi
    }

    /// One command with chip select held across it.
    fn command(&mut self, tx: &[u8], rx: &mut [u8]) -> Result<(), Error> {
        self.spi.select(true);
        let result = self.spi.transfer(tx, rx);
        self.spi.select(false);
        Ok(result?)
    }

    fn status(&mut self) -> Result<u8, Error> {
        let mut status = [0];
        self.command(&[READ_STATUS], &mut status)?;
        Ok(status[0])
    }

    fn wait_ready(&mut self, timeout_us: u64) -> Result<(), Error> {
        let deadline = timer::now_us() + timeout_us;
        while self.status()? & STATUS_BUSY != 0 {
            if timer::now_us() > deadline {
                return Err(Error::Busy);
            }
        }
        Ok(())
    }

    /// Sends a write-enable, then `header` and `data` under one chip select,
    /// and waits for the chip to finish.
    fn program(&mut self, header: [u8; 4], data: &[u8], timeout_us: u64) -> Result<(), Error> {
        self.send_program(header, data)?;
        self.wait_ready(timeout_us)
    }

    /// Sends a write-enable, then `header` and `data` under one chip
    /// select, without waiting for the chip.
    fn send_program(&mut self, header: [u8; 4], data: &[u8]) -> Result<(), Error> {
        self.command(&[WRITE_ENABLE], &mut [])?;
        self.spi.select(true);
        let result = self
            .spi
            .transfer(&header, &mut [])
            .and_then(|()| self.spi.transfer(data, &mut []));
        self.spi.select(false);
        Ok(result?)
    }

    /// Starts erasing the 4 KiB sector at `offset` and returns at once, so
    /// async code can wait for [`is_busy`](Self::is_busy) to clear with a
    /// timer instead of blocking for the erase (up to about 400 ms).
    /// Nothing else may be sent to the chip until then.
    ///
    /// # Errors
    ///
    /// [`Error::NotAligned`] or [`Error::OutOfBounds`] for a bad `offset`,
    /// or [`Error::Spi`].
    pub fn start_erase(&mut self, offset: u32) -> Result<(), Error> {
        nor_flash::check_erase(self, offset, offset.saturating_add(4096))?;
        self.send_program(header(SECTOR_ERASE, offset as usize), &[])
    }

    /// Whether an erase or program is still running.
    ///
    /// # Errors
    ///
    /// [`Error::Spi`].
    pub fn is_busy(&mut self) -> Result<bool, Error> {
        Ok(self.status()? & STATUS_BUSY != 0)
    }
}

/// A command byte and a 3-byte big-endian address.
fn header(command: u8, offset: usize) -> [u8; 4] {
    let [_, a, b, c] = u32::try_from(offset).unwrap_or(u32::MAX).to_be_bytes();
    [command, a, b, c]
}

impl ErrorType for SpiNor {
    type Error = Error;
}

impl ReadNorFlash for SpiNor {
    const READ_SIZE: usize = 1;

    fn read(&mut self, offset: u32, bytes: &mut [u8]) -> Result<(), Error> {
        nor_flash::check_read(self, offset, bytes.len())?;
        let mut at = offset as usize;
        for chunk in bytes.chunks_mut(READ_CHUNK) {
            let [c, a, b, d] = header(FAST_READ, at);
            self.command(&[c, a, b, d, 0], chunk)?;
            at += chunk.len();
        }
        Ok(())
    }

    fn capacity(&self) -> usize {
        self.capacity
    }
}

impl NorFlash for SpiNor {
    const WRITE_SIZE: usize = 1;
    const ERASE_SIZE: usize = SECTOR;

    fn erase(&mut self, from: u32, to: u32) -> Result<(), Error> {
        nor_flash::check_erase(self, from, to)?;
        for at in (from as usize..to as usize).step_by(SECTOR) {
            self.program(header(SECTOR_ERASE, at), &[], SECTOR_TIMEOUT_US)?;
        }
        Ok(())
    }

    fn write(&mut self, offset: u32, bytes: &[u8]) -> Result<(), Error> {
        nor_flash::check_write(self, offset, bytes.len())?;
        let mut at = offset as usize;
        let mut rest = bytes;
        while !rest.is_empty() {
            // Up to the end of the page `at` is in.
            let n = (PAGE - at % PAGE).min(rest.len());
            let (now, later) = rest.split_at(n);
            // Programming only clears bits, so all-FF bytes would change
            // nothing: skip them (most of an image's padding).
            if now.iter().any(|&b| b != 0xFF) {
                self.program(header(PAGE_PROGRAM, at), now, PAGE_TIMEOUT_US)?;
            }
            at += n;
            rest = later;
        }
        Ok(())
    }
}
