//! The 16550-compatible UARTs, polled.
//!
//! UART0 on PH0 (TX) and PH1 (RX) is the console: pins 8 and 10 of the Orange
//! Pi Zero 2W's 40-pin header.

use core::fmt;

use crate::{ccu, gpio, mmio};

/// Base address of UART0; UART `n` is `0x400 * n` above it.
pub const UART0_BASE: usize = 0x0500_0000;

// 16550 registers, 4 bytes apart.
const RBR_THR_DLL: usize = 0x00;
const IER_DLH: usize = 0x04;
const FCR: usize = 0x08;
const LCR: usize = 0x0C;
const LSR: usize = 0x14;
/// Allwinner's status register: bit 0 is set while the UART is busy, when
/// the divisor latch cannot be written.
const USR: usize = 0x7C;

const LCR_DLAB: u32 = 1 << 7;
const LCR_8N1: u32 = 0b11;
const LSR_DATA_READY: u32 = 1 << 0;
const LSR_TX_IDLE: u32 = 1 << 6;
const USR_BUSY: u32 = 1 << 0;
const USR_TX_NOT_FULL: u32 = 1 << 1;

/// UART0, the console, polled.
pub struct Uart0 {
    base: usize,
    /// How many bytes of [`RESET_REQUEST`] have arrived in a row.
    reset_count: usize,
}

impl Uart0 {
    /// Routes PH0 and PH1 to UART0, opens its clock and sets it to `baud`,
    /// 8N1, with the FIFOs on.
    #[must_use]
    pub fn new(baud: u32) -> Self {
        gpio::set_function(gpio::Port::H, 0, gpio::function::PH_UART0);
        gpio::set_function(gpio::Port::H, 1, gpio::function::PH_UART0);
        gpio::set_pull(gpio::Port::H, 1, gpio::Pull::Up);
        ccu::enable_uart(0);

        let base = UART0_BASE;
        // The divisor rounds to nearest: 13 at 115200 baud, 0.2% fast.
        let divisor = (ccu::APB2_HZ + 8 * baud) / (16 * baud);
        while mmio::read(base + USR) & USR_BUSY != 0 {}
        mmio::write(base + LCR, LCR_DLAB);
        mmio::write(base + RBR_THR_DLL, divisor & 0xFF);
        mmio::write(base + IER_DLH, (divisor >> 8) & 0xFF);
        mmio::write(base + LCR, LCR_8N1);
        mmio::write(base + IER_DLH, 0);
        // Enable and clear both FIFOs.
        mmio::write(base + FCR, 0b111);
        Self {
            base,
            reset_count: 0,
        }
    }

    /// The console as `new` left it, for a panic handler that cannot reach
    /// the program's own `Uart0`.
    #[must_use]
    pub fn steal() -> Self {
        Self {
            base: UART0_BASE,
            reset_count: 0,
        }
    }

    /// Sends one byte, waiting for room in the transmit FIFO.
    pub fn write_byte(&mut self, byte: u8) {
        while !self.try_write_byte(byte) {}
    }

    /// Sends one byte if the transmit FIFO has room, without waiting:
    /// `false` when it is full. A program with time-critical work drains its
    /// console a byte at a time between that work.
    pub fn try_write_byte(&mut self, byte: u8) -> bool {
        if mmio::read(self.base + USR) & USR_TX_NOT_FULL == 0 {
            return false;
        }
        mmio::write(self.base + RBR_THR_DLL, u32::from(byte));
        true
    }

    /// Returns a received byte, if one is waiting.
    #[must_use]
    pub fn read_byte(&mut self) -> Option<u8> {
        if mmio::read(self.base + LSR) & LSR_DATA_READY == 0 {
            return None;
        }
        Some((mmio::read(self.base + RBR_THR_DLL) & 0xFF) as u8)
    }

    /// Waits until every byte has left the transmitter.
    pub fn flush(&mut self) {
        while mmio::read(self.base + LSR) & LSR_TX_IDLE == 0 {}
    }

    /// Resets the board through the watchdog if the host has sent
    /// [`RESET_REQUEST`], so `sunxi-run` can load the next program without a
    /// power cycle. Call it from the program's main loop; other received
    /// bytes are dropped.
    pub fn poll_reset_request(&mut self) {
        while let Some(byte) = self.read_byte() {
            if byte == RESET_REQUEST[0] {
                self.reset_count += 1;
                if self.reset_count == RESET_REQUEST.len() {
                    self.flush();
                    crate::watchdog::reset();
                }
            } else {
                self.reset_count = 0;
            }
        }
    }
}

/// The bytes `sunxi-run` sends to ask a running program to reset the board.
pub const RESET_REQUEST: [u8; 3] = [0x04; 3];

impl fmt::Write for Uart0 {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        for byte in s.bytes() {
            if byte == b'\n' {
                self.write_byte(b'\r');
            }
            self.write_byte(byte);
        }
        Ok(())
    }
}
