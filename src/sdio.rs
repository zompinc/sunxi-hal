//! SDIO card bring-up over an [`Mmc`] host: identify the card, select it,
//! read and write its registers one byte at a time (CMD52) and in bulk
//! (CMD53), as the SDIO Simplified Specification describes.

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
/// `IO_RW_EXTENDED`: bytes or blocks over the data lines (R5).
const CMD53: u8 = 53;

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
/// I/O enable: bit `n` enables function `n`.
const CCCR_IO_ENABLE: u32 = 0x02;
/// I/O ready: bit `n` is set once function `n` is ready.
const CCCR_IO_READY: u32 = 0x03;
/// Function 0's block size, 2 bytes, little-endian. Function `n`'s is at the
/// same offset in its FBR, `0x100 * n` up.
const CCCR_BLOCK_SIZE: u32 = 0x10;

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
    /// A transfer is too long for one CMD53, or not whole words.
    BadLength,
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
    /// Each function's block size, as last set.
    block_size: [u16; 8],
}

/// How CMD53 moves through the card's address space.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Addressing {
    /// The address advances with each byte: a memory or register range.
    Incrementing,
    /// Every byte goes to the same address: a FIFO.
    Fixed,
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
            block_size: [0; 8],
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
        check_r5(r5)?;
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

    /// Enables function `function` and waits up to a second until it is
    /// ready.
    ///
    /// # Errors
    ///
    /// If a register access fails, or [`Error::NotReady`].
    pub fn enable_function(&mut self, function: u8) -> Result<(), Error> {
        let bit = 1 << function;
        let enabled = self.read_byte(0, CCCR_IO_ENABLE)?;
        self.write_byte(0, CCCR_IO_ENABLE, enabled | bit)?;
        let start = timer::now_us();
        while self.read_byte(0, CCCR_IO_READY)? & bit == 0 {
            if timer::now_us() - start > 1_000_000 {
                return Err(Error::NotReady);
            }
            timer::delay_us(1000);
        }
        Ok(())
    }

    /// Sets the block size of function `function`, for block-mode CMD53.
    ///
    /// # Errors
    ///
    /// If a register access fails.
    pub fn set_block_size(&mut self, function: u8, size: u16) -> Result<(), Error> {
        let reg = 0x100 * u32::from(function) + CCCR_BLOCK_SIZE;
        let [lo, hi] = size.to_le_bytes();
        self.write_byte(0, reg, lo)?;
        self.write_byte(0, reg + 1, hi)?;
        self.block_size[usize::from(function & 0b111)] = size;
        Ok(())
    }

    /// Reads `buf.len()` bytes from `addr` of function `function` with one
    /// CMD53: in block mode if the function has a block size and the length
    /// is a whole number of blocks, else in byte mode (up to 512 bytes).
    ///
    /// # Errors
    ///
    /// If the transfer fails, the card flags an error, or the length does
    /// not fit one CMD53 or is not whole words.
    pub fn read(
        &mut self,
        function: u8,
        addr: u32,
        addressing: Addressing,
        buf: &mut [u8],
    ) -> Result<(), Error> {
        let (arg, block) = self.extended(false, function, addr, addressing, buf.len())?;
        let r5 = self.mmc.read(CMD53, arg, block, buf)?[0];
        check_r5(r5)
    }

    /// Writes `buf` to `addr` of function `function` with one CMD53, in the
    /// mode [`read`](Self::read) would pick.
    ///
    /// # Errors
    ///
    /// As [`read`](Self::read).
    pub fn write(
        &mut self,
        function: u8,
        addr: u32,
        addressing: Addressing,
        buf: &[u8],
    ) -> Result<(), Error> {
        let (arg, block) = self.extended(true, function, addr, addressing, buf.len())?;
        let r5 = self.mmc.write(CMD53, arg, block, buf)?[0];
        check_r5(r5)
    }

    /// The CMD53 argument for a transfer, and the block size the host uses.
    fn extended(
        &self,
        write: bool,
        function: u8,
        addr: u32,
        addressing: Addressing,
        len: usize,
    ) -> Result<(u32, u32), Error> {
        let len = u32::try_from(len).map_err(|_| Error::BadLength)?;
        if len == 0 || !len.is_multiple_of(4) {
            return Err(Error::BadLength);
        }
        let mut arg = (u32::from(function & 0b111) << 28) | ((addr & 0x1_FFFF) << 9);
        if write {
            arg |= 1 << 31;
        }
        if addressing == Addressing::Incrementing {
            arg |= 1 << 26;
        }
        let block = u32::from(self.block_size[usize::from(function & 0b111)]);
        if block != 0 && len.is_multiple_of(block) {
            let count = len / block;
            if count > 511 {
                return Err(Error::BadLength);
            }
            // Block mode: the count is in blocks.
            Ok((arg | (1 << 27) | count, block))
        } else if len <= 512 {
            // Byte mode: the count is in bytes, 512 written as 0.
            Ok((arg | (len & 0x1FF), len))
        } else {
            Err(Error::BadLength)
        }
    }
}

fn check_r5(r5: u32) -> Result<(), Error> {
    if r5 & R5_ERRORS != 0 {
        return Err(Error::Card(r5.to_le_bytes()[1]));
    }
    Ok(())
}
