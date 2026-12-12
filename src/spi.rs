//! SPI0 as a bus master, polled: the controller wired to the board's SPI
//! NOR flash (see [`spi_nor`](crate::spi_nor)).
//!
//! The controller counts bursts (bytes) itself: a transfer sends `tx`, then
//! clocks out dummy bytes while it receives `rx`, all in one exchange
//! (`XCH`). Both FIFOs hold 64 bytes, so longer transfers are fed and
//! drained while the exchange runs; with transmit pause on, the controller
//! stops the clock rather than overflow the receive FIFO. Chip select is
//! driven by software, so several transfers can share one command.
//!
//! Register layout from the H616 user manual, section 9.3.

use crate::{ccu, gpio, mmio, timer};

/// SPI0's pins on port C: clock, MOSI, chip select 0 and MISO (PC1 is
/// not SPI). From the PC configure register's description; the pin table
/// beside it reads as if the pins were PC0 to PC3.
const PINS: [u8; 4] = [0, 2, 3, 4];
const CS_PIN: u8 = 3;

/// SPI0's registers.
const BASE: usize = 0x0501_0000;
/// Global control: soft reset (31), transmit pause (7), master (1),
/// enable (0).
const GCR: usize = BASE + 0x04;
/// Transfer control: exchange (31), sample mode, chip select, clock mode.
const TCR: usize = BASE + 0x08;
/// Interrupt status; write 1 to clear.
const ISR: usize = BASE + 0x14;
/// FIFO control: transmit FIFO reset (31), receive FIFO reset (15).
const FCR: usize = BASE + 0x18;
/// FIFO status: bytes in the transmit FIFO in bits 23:16, in the receive
/// FIFO in bits 7:0.
const FSR: usize = BASE + 0x1C;
/// Clock rate: divide rate 2 select (12), divider N in bits 7:0.
const CCR: usize = BASE + 0x24;
/// Total bursts of the exchange.
const MBC: usize = BASE + 0x30;
/// Bursts to send from the transmit FIFO before the dummy bursts.
const MTC: usize = BASE + 0x34;
/// Bursts sent in single-bit mode, in bits 23:0.
const BCC: usize = BASE + 0x38;
/// The transmit and receive FIFO ports, one byte per access.
const TXD: usize = BASE + 0x200;
const RXD: usize = BASE + 0x300;

const GCR_SRST: u32 = 1 << 31;
const GCR_TP_EN: u32 = 1 << 7;
const GCR_MASTER: u32 = 1 << 1;
const GCR_EN: u32 = 1 << 0;

const TCR_XCH: u32 = 1 << 31;
/// Sample at the edge the SPI mode defines, not half a cycle later.
const TCR_SDM: u32 = 1 << 13;
/// Keep only the bytes received during the dummy bursts, so `rx` does not
/// start with what came in while `tx` went out.
const TCR_DHB: u32 = 1 << 8;
/// Chip select level, while software owns it.
const TCR_SS_LEVEL: u32 = 1 << 7;
/// Software drives chip select through `SS_LEVEL`.
const TCR_SS_OWNER: u32 = 1 << 6;
/// Chip select is active low.
const TCR_SPOL: u32 = 1 << 2;

const ISR_TC: u32 = 1 << 12;
const FIFO_BYTES: u32 = 64;

/// The module clock that [`ccu::enable_spi0`] sets.
const MODULE_HZ: u32 = 24_000_000;
/// The longest a transfer may take per byte before it counts as stuck:
/// generous, as a byte takes under 3 us at the slowest rate here.
const TIMEOUT_US_PER_BYTE: u64 = 100;
/// The most bytes one exchange can count (24-bit counters).
pub const MAX_TRANSFER: usize = (1 << 24) - 1;

/// A failed SPI transfer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// The exchange did not finish in time.
    Timeout,
}

/// SPI0, master, mode 0, chip select 0.
pub struct Spi0 {
    _private: (),
}

impl Spi0 {
    /// Routes PC0, PC2, PC3 and PC4 to SPI0, resets the controller and sets the bus
    /// clock to `hz` or the nearest rate below it (24 MHz / 2(N + 1), from
    /// 12 MHz down to about 47 kHz). Call [`timer::init`] first: transfers
    /// time out by the counter.
    #[must_use]
    pub fn new(hz: u32) -> Self {
        for pin in PINS {
            gpio::set_function(gpio::Port::C, pin, gpio::function::PC_SPI0);
            gpio::set_drive(gpio::Port::C, pin, 1);
        }
        // Chip select idles high: keep it there while the pin changes hands.
        gpio::set_pull(gpio::Port::C, CS_PIN, gpio::Pull::Up);
        ccu::enable_spi0();
        mmio::write(GCR, GCR_SRST);
        while mmio::read(GCR) & GCR_SRST != 0 {}
        mmio::write(GCR, GCR_TP_EN | GCR_MASTER | GCR_EN);
        mmio::write(
            TCR,
            TCR_SDM | TCR_DHB | TCR_SS_LEVEL | TCR_SS_OWNER | TCR_SPOL,
        );
        let n = (MODULE_HZ / 2).div_ceil(hz.max(1)).clamp(1, 256) - 1;
        mmio::write(CCR, (1 << 12) | n);
        mmio::write(FCR, (1 << 31) | (1 << 15));
        while mmio::read(FCR) & ((1 << 31) | (1 << 15)) != 0 {}
        Self { _private: () }
    }

    /// The bus clock [`new`](Self::new) set, in Hz.
    #[must_use]
    pub fn hz(&self) -> u32 {
        MODULE_HZ / (2 * ((mmio::read(CCR) & 0xFF) + 1))
    }

    /// Drives chip select low (`true`) or high.
    pub fn select(&mut self, on: bool) {
        if on {
            mmio::modify(TCR, TCR_SS_LEVEL, 0);
        } else {
            mmio::modify(TCR, 0, TCR_SS_LEVEL);
        }
    }

    /// Sends `tx`, then receives `rx.len()` bytes while sending dummy bytes,
    /// in one exchange. Chip select stays as [`select`](Self::select) left
    /// it.
    ///
    /// # Errors
    ///
    /// [`Error::Timeout`] if the exchange stalls; the controller is then
    /// reset to idle.
    ///
    /// # Panics
    ///
    /// If `tx` and `rx` together exceed [`MAX_TRANSFER`].
    pub fn transfer(&mut self, tx: &[u8], rx: &mut [u8]) -> Result<(), Error> {
        let total = tx.len() + rx.len();
        assert!(
            total <= MAX_TRANSFER,
            "one exchange counts at most 2^24 - 1 bytes"
        );
        if total == 0 {
            return Ok(());
        }
        // Lossless: checked against MAX_TRANSFER above.
        #[expect(clippy::cast_possible_truncation, reason = "at most 2^24 - 1")]
        let (total, sent) = (total as u32, tx.len() as u32);
        mmio::write(MBC, total);
        mmio::write(MTC, sent);
        mmio::write(BCC, sent);
        mmio::write(ISR, mmio::read(ISR));

        let mut tx = tx.iter();
        let mut filled = 0;
        while filled < FIFO_BYTES {
            let Some(&b) = tx.next() else { break };
            mmio::write8(TXD, b);
            filled += 1;
        }
        mmio::modify(TCR, 0, TCR_XCH);

        let deadline = timer::now_us() + 1000 + u64::from(total) * TIMEOUT_US_PER_BYTE;
        let mut received = 0;
        loop {
            let fsr = mmio::read(FSR);
            let mut room = FIFO_BYTES.saturating_sub((fsr >> 16) & 0xFF);
            while room > 0 {
                let Some(&b) = tx.next() else { break };
                mmio::write8(TXD, b);
                room -= 1;
            }
            for _ in 0..(fsr & 0xFF) {
                let b = mmio::read8(RXD);
                if let Some(slot) = rx.get_mut(received) {
                    *slot = b;
                    received += 1;
                }
            }
            if received == rx.len() && mmio::read(ISR) & ISR_TC != 0 {
                mmio::write(ISR, ISR_TC);
                return Ok(());
            }
            if timer::now_us() > deadline {
                Self::abort();
                return Err(Error::Timeout);
            }
        }
    }

    /// Stops a stalled exchange and empties both FIFOs, keeping the
    /// configuration.
    fn abort() {
        let (tcr, ccr) = (mmio::read(TCR), mmio::read(CCR));
        mmio::write(GCR, GCR_SRST);
        while mmio::read(GCR) & GCR_SRST != 0 {}
        mmio::write(GCR, GCR_TP_EN | GCR_MASTER | GCR_EN);
        mmio::write(TCR, tcr & !TCR_XCH);
        mmio::write(CCR, ccr);
        mmio::write(FCR, (1 << 31) | (1 << 15));
    }
}
