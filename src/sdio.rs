//! SDIO card bring-up over an [`Mmc`] host: identify the card, select it,
//! and read and write its registers one byte at a time (CMD52), as the SDIO
//! Simplified Specification describes.

use crate::mmc::{self, Mmc, Response, Width};
use crate::timer;

/// `IO_SEND_OP_COND`: the card's operating conditions (R4).
const CMD5: u8 = 5;
/// `SEND_RELATIVE_ADDR` (R6).
const CMD3: u8 = 3;
/// `SELECT_CARD` (R1b).
const CMD7: u8 = 7;
/// `IO_RW_DIRECT`: one register byte (R5).
const CMD52: u8 = 52;

/// R4: the card has finished powering up.
const OCR_READY: u32 = 1 << 31;
/// R4: the voltage window, 2.0 V to 3.6 V in 0.1 V steps.
const OCR_VOLTAGES: u32 = 0x00FF_FF00;

/// R5 flags that mean the command failed: CRC error, illegal command,
/// general error, bad function number, argument out of range.
const R5_ERRORS: u32 = 0xCB00;

// CCCR registers, in function 0.
/// The CCCR and SDIO revisions.
pub const CCCR_REVISION: u32 = 0x00;
/// The bus interface control register: bus width in bits 1:0.
pub const CCCR_BUS_INTERFACE: u32 = 0x07;
/// The card capability register.
pub const CCCR_CAPABILITY: u32 = 0x08;
/// The common CIS pointer, 3 bytes, little-endian.
pub const CCCR_CIS_POINTER: u32 = 0x09;

const CISTPL_MANFID: u8 = 0x20;
const CISTPL_END: u8 = 0xFF;

/// Why an SDIO operation failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// The host reported an error.
    Mmc(mmc::Error),
    /// The card answered with error flags, attached as R5's bits 15:8.
    Card(u8),
    /// The card never finished powering up.
    NotReady,
    /// The CIS has no manufacturer tuple, or runs past where it should.
    BadCis,
}

impl From<mmc::Error> for Error {
    fn from(e: mmc::Error) -> Self {
        Self::Mmc(e)
    }
}

/// What the card reported while it was being identified.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Identity {
    /// The OCR from the first CMD5: the number of I/O functions in bits
    /// 30:28 and the voltages it supports in bits 23:0.
    pub ocr: u32,
    /// The relative card address it chose.
    pub rca: u16,
}

impl Identity {
    /// The number of I/O functions besides function 0.
    #[must_use]
    pub fn functions(&self) -> u8 {
        ((self.ocr >> 28) & 0b111) as u8
    }
}

/// An SDIO card, selected and ready for register access.
pub struct Sdio {
    mmc: Mmc,
    identity: Identity,
}

impl Sdio {
    /// Identifies the card on `mmc` and selects it. The card must be powered
    /// and the clock at most 400 kHz, in 1-bit mode.
    ///
    /// # Errors
    ///
    /// If the card does not answer, or never finishes powering up.
    pub fn init(mut mmc: Mmc) -> Result<Self, Error> {
        let ocr = mmc.command(CMD5, 0, Response::ShortNoCrc)?[0];
        // Ask for its voltages until it is ready, for up to a second.
        let start = timer::now_us();
        loop {
            let r4 = mmc.command(CMD5, ocr & OCR_VOLTAGES, Response::ShortNoCrc)?[0];
            if r4 & OCR_READY != 0 {
                break;
            }
            if timer::now_us() - start > 1_000_000 {
                return Err(Error::NotReady);
            }
            timer::delay_us(10_000);
        }
        let rca = (mmc.command(CMD3, 0, Response::Short)?[0] >> 16) as u16;
        mmc.command(CMD7, u32::from(rca) << 16, Response::Short)?;
        Ok(Self {
            mmc,
            identity: Identity { ocr, rca },
        })
    }

    /// What the card reported while it was being identified.
    #[must_use]
    pub fn identity(&self) -> Identity {
        self.identity
    }

    /// Reads the register at `addr` of function `function`.
    ///
    /// # Errors
    ///
    /// If the command fails or the card flags an error.
    pub fn read_byte(&mut self, function: u8, addr: u32) -> Result<u8, Error> {
        self.direct(false, function, addr, 0)
    }

    /// Writes `value` to the register at `addr` of function `function`, and
    /// returns what the register holds afterwards.
    ///
    /// # Errors
    ///
    /// If the command fails or the card flags an error.
    pub fn write_byte(&mut self, function: u8, addr: u32, value: u8) -> Result<u8, Error> {
        self.direct(true, function, addr, value)
    }

    fn direct(&mut self, write: bool, function: u8, addr: u32, value: u8) -> Result<u8, Error> {
        let mut arg = (u32::from(function & 0b111) << 28) | ((addr & 0x1_FFFF) << 9);
        if write {
            // Write, and read the register back after the write.
            arg |= (1 << 31) | (1 << 27) | u32::from(value);
        }
        let r5 = self.mmc.command(CMD52, arg, Response::Short)?[0];
        if r5 & R5_ERRORS != 0 {
            return Err(Error::Card(r5.to_le_bytes()[1]));
        }
        Ok(r5.to_le_bytes()[0])
    }

    /// The vendor and device ID from the common CIS's manufacturer tuple.
    ///
    /// # Errors
    ///
    /// If a read fails or the CIS has no manufacturer tuple.
    pub fn manufacturer(&mut self) -> Result<(u16, u16), Error> {
        let mut ptr = 0;
        for i in 0..3 {
            ptr |= u32::from(self.read_byte(0, CCCR_CIS_POINTER + i)?) << (8 * i);
        }
        // Walk the tuples: code, link (the size of the body), body.
        for _ in 0..64 {
            let code = self.read_byte(0, ptr)?;
            if code == CISTPL_END {
                break;
            }
            let link = self.read_byte(0, ptr + 1)?;
            if code == CISTPL_MANFID && link >= 4 {
                let mut body = [0u8; 4];
                for (i, byte) in (0u32..).zip(body.iter_mut()) {
                    *byte = self.read_byte(0, ptr + 2 + i)?;
                }
                return Ok((
                    u16::from_le_bytes([body[0], body[1]]),
                    u16::from_le_bytes([body[2], body[3]]),
                ));
            }
            ptr += 2 + u32::from(link);
        }
        Err(Error::BadCis)
    }

    /// Switches card and host to the 4-bit bus.
    ///
    /// # Errors
    ///
    /// If the card refuses.
    pub fn set_4bit(&mut self) -> Result<(), Error> {
        let bic = self.read_byte(0, CCCR_BUS_INTERFACE)?;
        self.write_byte(0, CCCR_BUS_INTERFACE, (bic & !0b11) | 0b10)?;
        self.mmc.set_width(Width::Four);
        Ok(())
    }

    /// The host, to change its clock.
    pub fn mmc(&mut self) -> &mut Mmc {
        &mut self.mmc
    }
}
