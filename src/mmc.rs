//! The SD/MMC host controllers (SMHC), polled: commands, data transfers
//! through the FIFO, the card clock and the bus width.
//!
//! Controller 0 (`MMC0`, on PF0 to PF5) is the board's card slot
//! ([`Mmc::card_slot`]); it implements [`sd_card::Bus`], so the `sd-card`
//! crate the other boards' HALs share runs the card protocol on it.
//! Controller 1 (`MMC1`, on PG0 to PG5) is wired to the Wi-Fi and Bluetooth
//! module on the Orange Pi Zero 2W. The H616's controllers run in the "new
//! timing mode", in which the card clock is half the module clock that the
//! CCU provides.

use crate::{ccu, gpio, mmio, timer};

pub use sd_card::{self, Data, Response};

/// Base address of controller 0; controller `n` is `0x1000 * n` above it.
pub const MMC0_BASE: usize = 0x0402_0000;

// Registers.
const GCTRL: usize = 0x00;
const CLKCR: usize = 0x04;
const TMOUT: usize = 0x08;
const CTYPE: usize = 0x0C;
const BLKSIZ: usize = 0x10;
const BYTCNT: usize = 0x14;
const CMDR: usize = 0x18;
const CMDARG: usize = 0x1C;
const RESP0: usize = 0x20;
const IMASK: usize = 0x30;
const RINTSTS: usize = 0x38;
const STATUS: usize = 0x3C;
const NTSR: usize = 0x5C;
const SAMP_DL: usize = 0x144;
/// The data FIFO, one 32-bit word per access (at 0x200 on the H6 family).
const FIFO: usize = 0x200;

// GCTRL: reset the controller, its FIFO and its DMA.
const GCTRL_RESET: u32 = 0b111;
/// The CPU moves the data through [`FIFO`], rather than the DMA.
const GCTRL_ACCESS_BY_AHB: u32 = 1 << 31;

// CLKCR.
const CLKCR_CARD_CLOCK_ON: u32 = 1 << 16;
/// Ignore DAT0 (busy) while the clock changes, which these controllers need.
const CLKCR_MASK_DATA0: u32 = 1 << 31;

// CMDR.
const CMD_RESPONSE: u32 = 1 << 6;
const CMD_LONG_RESPONSE: u32 = 1 << 7;
const CMD_CHECK_CRC: u32 = 1 << 8;
const CMD_DATA: u32 = 1 << 9;
const CMD_WRITE: u32 = 1 << 10;
const CMD_WAIT_PREVIOUS: u32 = 1 << 13;
const CMD_INIT_SEQUENCE: u32 = 1 << 15;
const CMD_UPDATE_CLOCK_ONLY: u32 = 1 << 21;
const CMD_START: u32 = 1 << 31;

// RINTSTS.
const INT_RESPONSE_ERROR: u32 = 1 << 1;
const INT_COMMAND_DONE: u32 = 1 << 2;
const INT_DATA_OVER: u32 = 1 << 3;
const INT_RESPONSE_CRC_ERROR: u32 = 1 << 6;
const INT_DATA_CRC_ERROR: u32 = 1 << 7;
const INT_RESPONSE_TIMEOUT: u32 = 1 << 8;
const INT_DATA_TIMEOUT: u32 = 1 << 9;
const INT_FIFO_ERROR: u32 = 1 << 11;
const INT_START_BIT_ERROR: u32 = 1 << 13;
const INT_END_BIT_ERROR: u32 = 1 << 15;
const INT_COMMAND_ERRORS: u32 = INT_RESPONSE_ERROR
    | INT_RESPONSE_CRC_ERROR
    | INT_RESPONSE_TIMEOUT
    | INT_START_BIT_ERROR
    | INT_END_BIT_ERROR;
const INT_DATA_ERRORS: u32 = INT_DATA_CRC_ERROR
    | INT_DATA_TIMEOUT
    | INT_FIFO_ERROR
    | INT_START_BIT_ERROR
    | INT_END_BIT_ERROR;

// STATUS.
const STATUS_FIFO_EMPTY: u32 = 1 << 2;
const STATUS_FIFO_FULL: u32 = 1 << 3;
const STATUS_CARD_BUSY: u32 = 1 << 9;

/// NTSR: the new timing mode.
const NTSR_2X_TIMING_MODE: u32 = 1 << 31;
/// `SAMP_DL`: use the sample delay written here (0) rather than calibrate.
const SAMP_DL_SOFTWARE: u32 = 1 << 7;

/// How long a command may take before [`Error::Hung`].
const COMMAND_TIMEOUT_US: u64 = 100_000;
/// How long a card may take over a block it reads (SD Physical Layer
/// Specification 4.6.2.1: 100 ms) before [`Error::Hung`].
const READ_TIMEOUT_US: u64 = 100_000;
/// How long a card may take over a block it writes before [`Error::Hung`]:
/// 4.6.2.2 allows an SDXC card 500 ms, and a fresh 58 GB card needed more
/// than 100 ms while it was formatted.
const WRITE_TIMEOUT_US: u64 = 500_000;
/// How long a card may stay busy after a [`Response::ShortBusy`] command
/// (CMD7, CMD12) or a write before [`Error::Hung`].
const BUSY_TIMEOUT_US: u64 = 1_000_000;

/// Why a command failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// The card did not answer.
    Timeout,
    /// The answer arrived damaged; the raw interrupt status is attached.
    Bus(u32),
    /// A data transfer failed; the raw interrupt status is attached.
    Data(u32),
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
        mmio::modify(base + GCTRL, 0, GCTRL_ACCESS_BY_AHB);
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

    /// Opens controller 0 on the card slot: routes PF0 to PF5 to it, with
    /// pull-ups on the command and data lines, and leaves the card clock
    /// off. [`sd_card::Card::new`] takes it from there.
    #[must_use]
    pub fn card_slot() -> Self {
        for pin in 0..6 {
            gpio::set_function(gpio::Port::F, pin, gpio::function::PF_MMC0);
            // PF2 is the clock, which the controller drives.
            if pin != 2 {
                gpio::set_pull(gpio::Port::F, pin, gpio::Pull::Up);
            }
        }
        Self::new(0)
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
        self.start(index, arg, response, 0)?;
        let resp = self.response();
        mmio::write(self.base + RINTSTS, 0xFFFF_FFFF);
        if response == Response::ShortBusy {
            self.wait_not_busy()?;
        }
        Ok(resp)
    }

    /// Sends command `index` with `arg`, expecting `response`, and moves
    /// `data` in blocks of `block` bytes through the FIFO; returns the
    /// response as [`command`](Self::command) does. A write returns once
    /// the data is over, without waiting for the card to finish
    /// programming ([`card_busy`](Self::card_busy)).
    ///
    /// # Errors
    ///
    /// As [`command`](Self::command), and [`Error::Data`] if the transfer
    /// fails.
    ///
    /// # Panics
    ///
    /// If the data is not a whole number of blocks, or `block` of 4.
    pub fn data_command(
        &mut self,
        index: u8,
        arg: u32,
        response: Response,
        data: Data<'_>,
        block: u32,
    ) -> Result<[u32; 4], Error> {
        match data {
            Data::Read(buf) => {
                self.prepare_data(block, buf.len());
                self.start(index, arg, response, CMD_DATA)?;
                let resp = self.response();
                for word in buf.as_chunks_mut::<4>().0 {
                    self.wait_fifo(STATUS_FIFO_EMPTY, READ_TIMEOUT_US)?;
                    *word = mmio::read(self.base + FIFO).to_le_bytes();
                }
                self.finish_data(READ_TIMEOUT_US)?;
                Ok(resp)
            }
            Data::Write(buf) => {
                let resp = self.start_write(index, arg, response, block, buf.len())?;
                for word in buf.as_chunks::<4>().0 {
                    self.wait_fifo(STATUS_FIFO_FULL, WRITE_TIMEOUT_US)?;
                    mmio::write(self.base + FIFO, u32::from_le_bytes(*word));
                }
                self.finish_data(WRITE_TIMEOUT_US)?;
                Ok(resp)
            }
        }
    }

    /// Sends write command `index` with `arg` for `len` bytes in blocks of
    /// `block` bytes, and returns its response without moving any data:
    /// [`push`](Self::push) feeds the FIFO, and
    /// [`write_over`](Self::write_over) says when the data is over. The
    /// controller stops the card clock while the FIFO is empty.
    ///
    /// # Errors
    ///
    /// As [`command`](Self::command).
    ///
    /// # Panics
    ///
    /// As [`data_command`](Self::data_command).
    pub fn start_write(
        &mut self,
        index: u8,
        arg: u32,
        response: Response,
        block: u32,
        len: usize,
    ) -> Result<[u32; 4], Error> {
        self.prepare_data(block, len);
        self.start(index, arg, response, CMD_DATA | CMD_WRITE)?;
        Ok(self.response())
    }

    /// Puts as much of `data` into the FIFO as it has room for now, a word
    /// at a time; returns the bytes it took.
    ///
    /// # Errors
    ///
    /// [`Error::Data`] if the transfer failed.
    pub fn push(&mut self, data: &[u8]) -> Result<usize, Error> {
        self.data_error()?;
        let mut taken = 0;
        for chunk in data.chunks(4) {
            if mmio::read(self.base + STATUS) & STATUS_FIFO_FULL != 0 {
                break;
            }
            let mut word = [0; 4];
            word[..chunk.len()].copy_from_slice(chunk);
            mmio::write(self.base + FIFO, u32::from_le_bytes(word));
            taken += chunk.len();
        }
        Ok(taken)
    }

    /// Whether a started write's data is over: all of it sent, and the
    /// card's CRC status back.
    ///
    /// # Errors
    ///
    /// [`Error::Data`] if the transfer failed.
    pub fn write_over(&mut self) -> Result<bool, Error> {
        let status = self.data_error()?;
        if status & INT_DATA_OVER != 0 {
            mmio::write(self.base + RINTSTS, 0xFFFF_FFFF);
            return Ok(true);
        }
        Ok(false)
    }

    /// Whether the card holds data line 0 low: busy programming.
    #[must_use]
    pub fn card_busy(&self) -> bool {
        mmio::read(self.base + STATUS) & STATUS_CARD_BUSY != 0
    }

    /// Sends command `index` with `arg`, then reads `buf.len()` bytes in
    /// blocks of `block` bytes: [`data_command`](Self::data_command) with
    /// an R1 response.
    ///
    /// # Errors
    ///
    /// As [`data_command`](Self::data_command).
    pub fn read(
        &mut self,
        index: u8,
        arg: u32,
        block: u32,
        buf: &mut [u8],
    ) -> Result<[u32; 4], Error> {
        self.data_command(index, arg, Response::Short, Data::Read(buf), block)
    }

    /// Sends command `index` with `arg`, then writes `buf` in blocks of
    /// `block` bytes and waits until the card is no longer busy.
    ///
    /// # Errors
    ///
    /// As [`data_command`](Self::data_command).
    pub fn write(
        &mut self,
        index: u8,
        arg: u32,
        block: u32,
        buf: &[u8],
    ) -> Result<[u32; 4], Error> {
        let resp = self.data_command(index, arg, Response::Short, Data::Write(buf), block)?;
        self.wait_not_busy()?;
        Ok(resp)
    }

    /// Waits while the card holds data line 0 low.
    fn wait_not_busy(&mut self) -> Result<(), Error> {
        let start = timer::now_us();
        while self.card_busy() {
            if timer::now_us() - start > BUSY_TIMEOUT_US {
                return Err(Error::Hung);
            }
        }
        Ok(())
    }

    /// The raw interrupt status, or [`Error::Data`] if it reports a data
    /// error.
    fn data_error(&mut self) -> Result<u32, Error> {
        let status = mmio::read(self.base + RINTSTS);
        if status & INT_DATA_ERRORS != 0 {
            return Err(self.abort(Error::Data(status)));
        }
        Ok(status)
    }

    fn prepare_data(&mut self, block: u32, len: usize) {
        assert!(
            block.is_multiple_of(4) && block > 0,
            "blocks are whole words"
        );
        let len = u32::try_from(len).expect("a transfer is under 4 GiB");
        assert!(len.is_multiple_of(block), "a transfer is whole blocks");
        mmio::write(self.base + BLKSIZ, block);
        mmio::write(self.base + BYTCNT, len);
    }

    /// Starts a command and waits until its response has arrived.
    fn start(&mut self, index: u8, arg: u32, response: Response, extra: u32) -> Result<(), Error> {
        let mut cmd = CMD_START | CMD_WAIT_PREVIOUS | extra | u32::from(index & 0x3F);
        cmd |= match response {
            Response::None => 0,
            Response::Short | Response::ShortBusy => CMD_RESPONSE | CMD_CHECK_CRC,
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
                return Err(self.abort(Error::Hung));
            }
        };
        if status & INT_RESPONSE_TIMEOUT != 0 {
            return Err(self.abort(Error::Timeout));
        }
        if status & INT_COMMAND_ERRORS != 0 {
            return Err(self.abort(Error::Bus(status)));
        }
        Ok(())
    }

    fn response(&self) -> [u32; 4] {
        let mut resp = [0; 4];
        for (i, word) in resp.iter_mut().enumerate() {
            *word = mmio::read(self.base + RESP0 + 4 * i);
        }
        resp
    }

    /// Waits while the FIFO is in `state` (empty for a read, full for a
    /// write), failing on a data error or after `timeout` microseconds.
    fn wait_fifo(&mut self, state: u32, timeout: u64) -> Result<(), Error> {
        let start = timer::now_us();
        while mmio::read(self.base + STATUS) & state != 0 {
            let status = mmio::read(self.base + RINTSTS);
            if status & INT_DATA_ERRORS != 0 {
                return Err(self.abort(Error::Data(status)));
            }
            if timer::now_us() - start > timeout {
                return Err(self.abort(Error::Hung));
            }
        }
        Ok(())
    }

    /// Waits for the end of a data transfer, at most `timeout`
    /// microseconds.
    fn finish_data(&mut self, timeout: u64) -> Result<(), Error> {
        let start = timer::now_us();
        loop {
            let status = mmio::read(self.base + RINTSTS);
            if status & INT_DATA_ERRORS != 0 {
                return Err(self.abort(Error::Data(status)));
            }
            if status & INT_DATA_OVER != 0 {
                mmio::write(self.base + RINTSTS, 0xFFFF_FFFF);
                return Ok(());
            }
            if timer::now_us() - start > timeout {
                return Err(self.abort(Error::Hung));
            }
        }
    }

    /// Clears the interrupt status and empties the FIFO after a failure, so
    /// the next command starts clean; returns `error`.
    fn abort(&mut self, error: Error) -> Error {
        mmio::write(self.base + RINTSTS, 0xFFFF_FFFF);
        mmio::modify(self.base + GCTRL, 0, 1 << 1); // FIFO reset
        error
    }
}

/// The controller half of an SD memory card driver, for the `sd-card`
/// crate: `sd_card::Card::new(Mmc::card_slot())`.
impl sd_card::Bus for Mmc {
    type Error = Error;

    fn timed_out(error: &Error) -> bool {
        *error == Error::Timeout
    }

    fn first_command(&mut self, index: u8, arg: u32) -> Result<[u32; 4], Error> {
        self.init_pending = true;
        self.command(index, arg, Response::None)
    }

    fn command(&mut self, index: u8, arg: u32, response: Response) -> Result<[u32; 4], Error> {
        Mmc::command(self, index, arg, response)
    }

    fn data_command(
        &mut self,
        index: u8,
        arg: u32,
        response: Response,
        data: Data<'_>,
        block_size: u16,
    ) -> Result<[u32; 4], Error> {
        Mmc::data_command(self, index, arg, response, data, u32::from(block_size))
    }

    fn start_write(
        &mut self,
        index: u8,
        arg: u32,
        len: usize,
        block_size: u16,
    ) -> Result<[u32; 4], Error> {
        Mmc::start_write(
            self,
            index,
            arg,
            Response::Short,
            u32::from(block_size),
            len,
        )
    }

    fn push(&mut self, data: &[u8]) -> Result<usize, Error> {
        Mmc::push(self, data)
    }

    fn write_over(&mut self) -> Result<bool, Error> {
        Mmc::write_over(self)
    }

    fn card_busy(&mut self) -> bool {
        Mmc::card_busy(self)
    }

    /// From the 24 MHz oscillator up to 12 MHz, above that from
    /// `PLL_PERI0(2X)` if it runs: 25 and 50 MHz come out exactly.
    fn set_clock(&mut self, hz: u32) -> Result<u32, Error> {
        let source = if hz > ccu::MmcSource::Osc24M.hz() / 2 && ccu::pll_peri0_ready() {
            ccu::MmcSource::PllPeri0x2
        } else {
            ccu::MmcSource::Osc24M
        };
        Mmc::set_clock(self, source, hz)
    }

    fn set_bus_width_4(&mut self, four: bool) {
        self.set_width(if four { Width::Four } else { Width::One });
    }

    fn now_us(&self) -> u64 {
        timer::now_us()
    }

    fn delay_us(&mut self, us: u64) {
        timer::delay_us(us);
    }
}
