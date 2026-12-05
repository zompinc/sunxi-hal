//! The SD/MMC host controllers (SMHC), polled: commands, the card clock and
//! the bus width. Data transfers come later.
//!
//! Controller 1 (`MMC1`, on PG0 to PG5) is wired to the Wi-Fi and Bluetooth
//! module on the Orange Pi Zero 2W. The H616's controllers run in the "new
//! timing mode", in which the card clock is half the module clock that the
//! CCU provides.

use crate::{ccu, mmio, timer};

/// Base address of controller 0; controller `n` is `0x1000 * n` above it.
pub const MMC0_BASE: usize = 0x0402_0000;

// Registers.
const GCTRL: usize = 0x00;
const CLKCR: usize = 0x04;
const TMOUT: usize = 0x08;
const CTYPE: usize = 0x0C;
const CMDR: usize = 0x18;
const CMDARG: usize = 0x1C;
const RESP0: usize = 0x20;
const IMASK: usize = 0x30;
const RINTSTS: usize = 0x38;
const NTSR: usize = 0x5C;
const SAMP_DL: usize = 0x144;

// GCTRL: reset the controller, its FIFO and its DMA.
const GCTRL_RESET: u32 = 0b111;

// CLKCR.
const CLKCR_CARD_CLOCK_ON: u32 = 1 << 16;
/// Ignore DAT0 (busy) while the clock changes, which these controllers need.
const CLKCR_MASK_DATA0: u32 = 1 << 31;

// CMDR.
const CMD_RESPONSE: u32 = 1 << 6;
const CMD_LONG_RESPONSE: u32 = 1 << 7;
const CMD_CHECK_CRC: u32 = 1 << 8;
const CMD_WAIT_PREVIOUS: u32 = 1 << 13;
const CMD_INIT_SEQUENCE: u32 = 1 << 15;
const CMD_UPDATE_CLOCK_ONLY: u32 = 1 << 21;
const CMD_START: u32 = 1 << 31;

// RINTSTS.
const INT_RESPONSE_ERROR: u32 = 1 << 1;
const INT_COMMAND_DONE: u32 = 1 << 2;
const INT_RESPONSE_CRC_ERROR: u32 = 1 << 6;
const INT_RESPONSE_TIMEOUT: u32 = 1 << 8;
const INT_START_BIT_ERROR: u32 = 1 << 13;
const INT_END_BIT_ERROR: u32 = 1 << 15;
const INT_COMMAND_ERRORS: u32 = INT_RESPONSE_ERROR
    | INT_RESPONSE_CRC_ERROR
    | INT_RESPONSE_TIMEOUT
    | INT_START_BIT_ERROR
    | INT_END_BIT_ERROR;

/// NTSR: the new timing mode.
const NTSR_2X_TIMING_MODE: u32 = 1 << 31;
/// `SAMP_DL`: use the sample delay written here (0) rather than calibrate.
const SAMP_DL_SOFTWARE: u32 = 1 << 7;

/// How long a command may take before [`Error::Hung`].
const COMMAND_TIMEOUT_US: u64 = 100_000;

/// What the card is expected to answer with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Response {
    /// No response.
    None,
    /// A 48-bit response with a CRC (R1, R5, R6, R7).
    Short,
    /// A 48-bit response without a valid CRC (R3, R4).
    ShortNoCrc,
    /// A 136-bit response (R2).
    Long,
}

/// Why a command failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// The card did not answer.
    Timeout,
    /// The answer arrived damaged; the raw interrupt status is attached.
    Bus(u32),
    /// The controller never finished the command.
    Hung,
}

/// The bus width.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Width {
    /// DAT0 only.
    One = 0,
    /// DAT0 to DAT3.
    Four = 1,
}

/// An SD/MMC host controller.
pub struct Mmc {
    n: u8,
    base: usize,
    /// Whether the next command must first send the 74 clocks a card needs
    /// after power-up.
    init_pending: bool,
}

impl Mmc {
    /// Opens controller `n`'s bus clock, resets it, and leaves the card
    /// clock off. The caller routes its pins.
    ///
    /// # Panics
    ///
    /// If `n` is not 0 to 2.
    #[must_use]
    pub fn new(n: u8) -> Self {
        ccu::enable_mmc(n);
        // The controller's reset runs on its module clock: start that first,
        // at 24 MHz; `set_clock` picks the real rate.
        let _ = ccu::set_mmc_clock(n, ccu::MmcSource::Osc24M, 1, 1);
        let base = MMC0_BASE + 0x1000 * usize::from(n);
        mmio::write(base + GCTRL, GCTRL_RESET);
        let start = timer::now_us();
        while mmio::read(base + GCTRL) & GCTRL_RESET != 0 {
            assert!(
                timer::now_us() - start < COMMAND_TIMEOUT_US,
                "the SD/MMC controller stays in reset"
            );
        }
        mmio::write(base + TMOUT, 0xFFFF_FFFF);
        // Polled: no interrupts, and none pending.
        mmio::write(base + IMASK, 0);
        mmio::write(base + RINTSTS, 0xFFFF_FFFF);
        mmio::write(base + CTYPE, Width::One as u32);
        Self {
            n,
            base,
            init_pending: true,
        }
    }

    /// Sets the card clock to at most `hz` from `source` and turns it on;
    /// returns the rate it got.
    ///
    /// # Errors
    ///
    /// [`Error::Hung`] if the controller does not take the new clock.
    ///
    /// # Panics
    ///
    /// If `hz` is too low to reach from `source`.
    pub fn set_clock(&mut self, source: ccu::MmcSource, hz: u32) -> Result<u32, Error> {
        self.card_clock(false)?;
        // The card clock is module clock / 2: find the smallest N * M with
        // source / (N * M) / 2 <= hz.
        let divisor = source.hz().div_ceil(2 * hz);
        let (div_n, div_m) = [1, 2, 4, 8]
            .into_iter()
            .map(|n| (n, divisor.div_ceil(n)))
            .find(|&(_, m)| m <= 16)
            .expect("the card clock is too slow for this source");
        let module = ccu::set_mmc_clock(self.n, source, div_n, div_m.max(1));
        // The controller's own divider stays at 1; the new timing mode halves.
        mmio::modify(self.base + CLKCR, 0xFF, 0);
        mmio::modify(self.base + NTSR, 0, NTSR_2X_TIMING_MODE);
        mmio::write(self.base + SAMP_DL, SAMP_DL_SOFTWARE);
        self.card_clock(true)?;
        Ok(module / 2)
    }

    /// Turns the card clock on or off.
    fn card_clock(&mut self, on: bool) -> Result<(), Error> {
        let mut clkcr = mmio::read(self.base + CLKCR) & !CLKCR_CARD_CLOCK_ON;
        if on {
            clkcr |= CLKCR_CARD_CLOCK_ON;
        }
        mmio::write(self.base + CLKCR, clkcr | CLKCR_MASK_DATA0);
        // A clock change takes effect through a command that sends nothing.
        mmio::write(
            self.base + CMDR,
            CMD_START | CMD_UPDATE_CLOCK_ONLY | CMD_WAIT_PREVIOUS,
        );
        let start = timer::now_us();
        let result = loop {
            if mmio::read(self.base + CMDR) & CMD_START == 0 {
                break Ok(());
            }
            if timer::now_us() - start > COMMAND_TIMEOUT_US {
                break Err(Error::Hung);
            }
        };
        mmio::write(self.base + RINTSTS, 0xFFFF_FFFF);
        mmio::modify(self.base + CLKCR, CLKCR_MASK_DATA0, 0);
        result
    }

    /// Sets the bus width the controller uses; the card must be told first.
    pub fn set_width(&mut self, width: Width) {
        mmio::write(self.base + CTYPE, width as u32);
    }

    /// Sends command `index` with `arg` and waits for its response, which
    /// it returns: word 0 holds a short response's bits 39:8, and a long
    /// response is bits 127:0 (without the CRC), least significant word
    /// first.
    ///
    /// # Errors
    ///
    /// [`Error::Timeout`] if the card does not answer, [`Error::Bus`] if
    /// the answer is damaged, and [`Error::Hung`] if the controller never
    /// finishes.
    pub fn command(&mut self, index: u8, arg: u32, response: Response) -> Result<[u32; 4], Error> {
        let mut cmd = CMD_START | CMD_WAIT_PREVIOUS | u32::from(index & 0x3F);
        cmd |= match response {
            Response::None => 0,
            Response::Short => CMD_RESPONSE | CMD_CHECK_CRC,
            Response::ShortNoCrc => CMD_RESPONSE,
            Response::Long => CMD_RESPONSE | CMD_LONG_RESPONSE | CMD_CHECK_CRC,
        };
        if self.init_pending {
            cmd |= CMD_INIT_SEQUENCE;
            self.init_pending = false;
        }
        mmio::write(self.base + RINTSTS, 0xFFFF_FFFF);
        mmio::write(self.base + CMDARG, arg);
        mmio::write(self.base + CMDR, cmd);

        let start = timer::now_us();
        let status = loop {
            let status = mmio::read(self.base + RINTSTS);
            if status & (INT_COMMAND_DONE | INT_COMMAND_ERRORS) != 0 {
                break status;
            }
            if timer::now_us() - start > COMMAND_TIMEOUT_US {
                return Err(Error::Hung);
            }
        };
        mmio::write(self.base + RINTSTS, 0xFFFF_FFFF);
        if status & INT_RESPONSE_TIMEOUT != 0 {
            return Err(Error::Timeout);
        }
        if status & INT_COMMAND_ERRORS != 0 {
            return Err(Error::Bus(status));
        }
        let mut resp = [0; 4];
        for (i, word) in resp.iter_mut().enumerate() {
            *word = mmio::read(self.base + RESP0 + 4 * i);
        }
        Ok(resp)
    }
}
