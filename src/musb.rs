//! The H616's USB0 controller, a Mentor MUSB core, at the register level:
//! what both of its device drivers share, the `embassy-usb` one
//! ([`crate::usb`]) and the `usb-function` one ([`crate::usb_function`]).
//!
//! Written from `docs/musb.md`, a clean-room description of the core built
//! from Mentor's programming guide, the linux-sunxi wiki's register layout
//! and register dumps of this board; section numbers below refer to it.

// The registers are reached through raw pointers.
#![allow(unsafe_code)]

use core::sync::atomic::AtomicBool;

use crate::{mmio, timer};

/// Whether one of the drivers holds the controller.
pub(crate) static TAKEN: AtomicBool = AtomicBool::new(false);

pub(crate) const BASE: usize = 0x0510_0000;
pub(crate) const CCU: usize = 0x0300_1000;
pub(crate) const USB0_CLK_REG: usize = CCU + 0xA70;
pub(crate) const USB_BGR_REG: usize = CCU + 0xA8C;

// Common registers (section 2.1).
pub(crate) const POWER: usize = BASE + 0x40;
pub(crate) const DEVCTL: usize = BASE + 0x41;
pub(crate) const INDEX: usize = BASE + 0x42;
pub(crate) const VEND0: usize = BASE + 0x43;
pub(crate) const INTRTX: usize = BASE + 0x44;
pub(crate) const INTRRX: usize = BASE + 0x46;
pub(crate) const INTRTXE: usize = BASE + 0x48;
pub(crate) const INTRRXE: usize = BASE + 0x4A;
pub(crate) const INTRUSB: usize = BASE + 0x4C;
pub(crate) const INTRUSBE: usize = BASE + 0x50;
/// The last SOF's frame number, bits 10:0.
#[cfg(feature = "usb-function")]
pub(crate) const FRAME: usize = BASE + 0x54;
// Indexed registers (section 2.3).
pub(crate) const TXMAXP: usize = BASE + 0x80;
pub(crate) const CSR0L: usize = BASE + 0x82;
pub(crate) const CSR0H: usize = BASE + 0x83;
pub(crate) const TXCSRL: usize = BASE + 0x82;
pub(crate) const TXCSRH: usize = BASE + 0x83;
pub(crate) const RXMAXP: usize = BASE + 0x84;
pub(crate) const RXCSRL: usize = BASE + 0x86;
pub(crate) const RXCSRH: usize = BASE + 0x87;
pub(crate) const COUNT: usize = BASE + 0x88;
pub(crate) const TXFIFOSZ: usize = BASE + 0x90;
pub(crate) const TXFIFOADD: usize = BASE + 0x92;
pub(crate) const RXFIFOSZ: usize = BASE + 0x94;
pub(crate) const RXFIFOADD: usize = BASE + 0x96;
/// The device address, with INDEX 0 (open question 1 in the spec, settled
/// on the board).
pub(crate) const FADDR: usize = BASE + 0x98;
/// The port controller's ISCR (section 2.5).
pub(crate) const ISCR: usize = BASE + 0x400;

/// POWER bits.
pub(crate) const POWER_SOFTCONN: u8 = 1 << 6;
pub(crate) const POWER_HSENAB: u8 = 1 << 5;
pub(crate) const POWER_HSMODE: u8 = 1 << 4;
#[cfg(feature = "usb")]
pub(crate) const POWER_RESUME: u8 = 1 << 2;
/// INTRUSB bits.
pub(crate) const USB_SUSPEND: u8 = 1 << 0;
#[cfg(feature = "usb")]
pub(crate) const USB_RESUME: u8 = 1 << 1;
pub(crate) const USB_RESET: u8 = 1 << 2;
/// CSR0L bits and the values written (section 2.3.1).
pub(crate) const CSR0_RXPKTRDY: u8 = 1 << 0;
pub(crate) const CSR0_TXPKTRDY: u8 = 1 << 1;
pub(crate) const CSR0_SENTSTALL: u8 = 1 << 2;
pub(crate) const CSR0_SETUPEND: u8 = 1 << 4;
pub(crate) const CSR0_SERVICED: u8 = 0x40;
pub(crate) const CSR0_SERVICED_DATAEND: u8 = 0x48;
pub(crate) const CSR0_SERVICED_STALL: u8 = 0x60;
pub(crate) const CSR0_TX: u8 = 0x02;
pub(crate) const CSR0_TX_DATAEND: u8 = 0x0A;
#[cfg(feature = "usb")]
pub(crate) const CSR0_STALL: u8 = 0x20;
pub(crate) const CSR0_CLEAR_SENTSTALL: u8 = 0x00;
pub(crate) const CSR0_SERVICED_SETUPEND: u8 = 0x80;
/// TXCSRL bits and the base value that leaves the clear-by-0 bits alone
/// (section 2.3.3).
pub(crate) const TX_PKTRDY: u8 = 1 << 0;
pub(crate) const TX_FIFONOTEMPTY: u8 = 1 << 1;
pub(crate) const TX_FLUSH: u8 = 1 << 3;
pub(crate) const TX_SENDSTALL: u8 = 1 << 4;
pub(crate) const TX_SENTSTALL: u8 = 1 << 5;
pub(crate) const TX_CLRDATATOG: u8 = 1 << 6;
pub(crate) const TX_KEEP: u8 = 0xA6;
/// TXCSRH: the FIFO is for IN (Mode), and the endpoint is isochronous.
pub(crate) const TXH_MODE: u8 = 1 << 5;
pub(crate) const TXH_ISO: u8 = 1 << 6;
/// RXCSRL bits and the base value (section 2.3.4).
pub(crate) const RX_PKTRDY: u8 = 1 << 0;
pub(crate) const RX_FLUSH: u8 = 1 << 4;
pub(crate) const RX_SENDSTALL: u8 = 1 << 5;
pub(crate) const RX_SENTSTALL: u8 = 1 << 6;
pub(crate) const RX_CLRDATATOG: u8 = 1 << 7;
pub(crate) const RX_KEEP: u8 = 0x45;
/// RXCSRL with `RxPktRdy` cleared and the other flags kept: releases a
/// packet.
pub(crate) const RX_RELEASE: u8 = 0x44;
/// RXCSRL bit 2: an isochronous packet could not be stored (`OverRun`);
/// cleared by writing 0.
pub(crate) const RX_OVERRUN: u8 = 1 << 2;
/// RXCSRH: the endpoint is isochronous.
pub(crate) const RXH_ISO: u8 = 1 << 6;
/// FIFOSZ: double-packet buffering, the FIFO holding two packets.
pub(crate) const FIFOSZ_DPB: u8 = 1 << 4;

/// Endpoints besides EP0: the core has five pairs (section 3.2).
pub(crate) const ENDPOINTS: usize = 5;
/// EP0's packet size, fixed by the core.
pub(crate) const EP0_MAX_PACKET: usize = 64;
/// FIFO RAM after EP0's 64 bytes. The H616 manual says 4 KiB + 64; the
/// spec caps it at the 3072 bytes FEL is seen using until RAMINFO is read
/// (section 4).
pub(crate) const FIFO_START: u16 = 64;
pub(crate) const FIFO_END: u16 = 3072;

pub(crate) fn r8(addr: usize) -> u8 {
    // SAFETY: an address of a USB0 register, always mapped as Device memory.
    unsafe { core::ptr::read_volatile(addr as *const u8) }
}
pub(crate) fn w8(addr: usize, value: u8) {
    // SAFETY: as for `r8`.
    unsafe { core::ptr::write_volatile(addr as *mut u8, value) }
}
pub(crate) fn r16(addr: usize) -> u16 {
    // SAFETY: as for `r8`; the 16-bit registers are 2-byte aligned.
    unsafe { core::ptr::read_volatile(addr as *const u16) }
}
pub(crate) fn w16(addr: usize, value: u16) {
    // SAFETY: as for `r16`.
    unsafe { core::ptr::write_volatile(addr as *mut u16, value) }
}
/// Endpoint `n`'s FIFO data port (open question 2, settled on the board).
pub(crate) fn fifo(n: usize) -> usize {
    BASE + 4 * n
}

/// Runs `f` with endpoint `n`'s registers selected, in a critical section:
/// INDEX is one register for all endpoints.
pub(crate) fn indexed<R>(n: usize, f: impl FnOnce() -> R) -> R {
    critical_section::with(|_| {
        #[expect(clippy::cast_possible_truncation, reason = "n < 16")]
        w8(INDEX, n as u8);
        f()
    })
}

pub(crate) fn r32(addr: usize) -> u32 {
    // SAFETY: as for `r8`; the FIFO ports are 4-byte aligned.
    unsafe { core::ptr::read_volatile(addr as *const u32) }
}
pub(crate) fn w32(addr: usize, value: u32) {
    // SAFETY: as for `r32`.
    unsafe { core::ptr::write_volatile(addr as *mut u32, value) }
}

/// Reads a packet from endpoint `n`'s FIFO: 32-bit words, then the odd
/// bytes, as section 2.4 allows (only the last accesses may be narrower).
pub(crate) fn fifo_read(n: usize, buf: &mut [u8]) {
    let (words, rest) = buf.as_chunks_mut::<4>();
    for w in words {
        *w = r32(fifo(n)).to_le_bytes();
    }
    for b in rest {
        *b = r8(fifo(n));
    }
}
/// Writes a packet to endpoint `n`'s FIFO, the same way.
pub(crate) fn fifo_write(n: usize, data: &[u8]) {
    let (words, rest) = data.as_chunks::<4>();
    for &w in words {
        w32(fifo(n), u32::from_le_bytes(w));
    }
    for &b in rest {
        w8(fifo(n), b);
    }
}

/// An endpoint's FIFO and packet size, set when it is allocated.
#[derive(Clone, Copy)]
pub(crate) struct Slot {
    pub(crate) max_packet: u16,
    /// FIFOSZ register value: log2(size) - 3, plus [`FIFOSZ_DPB`] for an
    /// isochronous endpoint.
    pub(crate) size_code: u8,
    /// Isochronous: one packet a transfer, no handshake, double-buffered.
    pub(crate) iso: bool,
    /// FIFOADD register value: start / 8.
    pub(crate) address: u16,
}

/// Hands out the FIFO RAM after EP0's.
pub(crate) struct Fifos {
    next: u16,
}

impl Fifos {
    pub(crate) const fn new() -> Self {
        Self { next: FIFO_START }
    }

    /// A FIFO for packets of `max_packet` bytes, two of them if `iso`, so
    /// the next is loaded (IN) or the last kept (OUT) while the core moves
    /// one (section 7.6). `None` if it does not fit.
    pub(crate) fn alloc(&mut self, max_packet: u16, iso: bool) -> Option<Slot> {
        let size = max_packet.max(8).next_power_of_two();
        let fifo = if iso { 2 * size } else { size };
        // Each FIFO aligned to its own size, as FEL's are (section 4).
        let start = self.next.next_multiple_of(fifo);
        if size > 1024 || start + fifo > FIFO_END {
            return None;
        }
        #[expect(clippy::cast_possible_truncation, reason = "size <= 1024")]
        let size_code = (size.trailing_zeros() - 3) as u8 | if iso { FIFOSZ_DPB } else { 0 };
        self.next = start + fifo;
        Some(Slot {
            max_packet,
            size_code,
            iso,
            address: start / 8,
        })
    }
}

/// Sets IN endpoint `n` up on `slot` with an empty FIFO and DATA0, and
/// with `interrupt`, turns its interrupt on.
pub(crate) fn enable_in(n: usize, slot: Slot, interrupt: bool) {
    indexed(n, || {
        w8(TXFIFOSZ, slot.size_code);
        w16(TXFIFOADD, slot.address);
        w16(TXMAXP, slot.max_packet);
        w8(TXCSRH, TXH_MODE | if slot.iso { TXH_ISO } else { 0 });
        // Twice: a double-buffered FIFO may hold two packets.
        for _ in 0..2 {
            if r8(TXCSRL) & TX_FIFONOTEMPTY != 0 {
                w8(TXCSRL, TX_KEEP | TX_FLUSH);
            }
        }
        w8(TXCSRL, TX_KEEP | TX_CLRDATATOG);
        if interrupt {
            w16(INTRTXE, r16(INTRTXE) | 1 << n);
        }
    });
}

/// Turns IN endpoint `n`'s interrupt off and drops what its FIFO holds.
pub(crate) fn disable_in(n: usize) {
    indexed(n, || {
        w16(INTRTXE, r16(INTRTXE) & !(1 << n));
        for _ in 0..2 {
            if r8(TXCSRL) & (TX_PKTRDY | TX_FIFONOTEMPTY) != 0 {
                w8(TXCSRL, TX_KEEP | TX_FLUSH);
            }
        }
    });
}

/// Sets OUT endpoint `n` up on `slot`, as [`enable_in`].
pub(crate) fn enable_out(n: usize, slot: Slot, interrupt: bool) {
    indexed(n, || {
        w8(RXFIFOSZ, slot.size_code);
        w16(RXFIFOADD, slot.address);
        w16(RXMAXP, slot.max_packet);
        w8(RXCSRH, if slot.iso { RXH_ISO } else { 0 });
        for _ in 0..2 {
            if r8(RXCSRL) & RX_PKTRDY != 0 {
                w8(RXCSRL, RX_KEEP | RX_FLUSH);
            }
        }
        w8(RXCSRL, RX_KEEP | RX_CLRDATATOG);
        if interrupt {
            w16(INTRRXE, r16(INTRRXE) | 1 << n);
        }
    });
}

/// Turns OUT endpoint `n`'s interrupt off and drops what its FIFO holds.
pub(crate) fn disable_out(n: usize) {
    indexed(n, || {
        w16(INTRRXE, r16(INTRRXE) & !(1 << n));
        for _ in 0..2 {
            if r8(RXCSRL) & RX_PKTRDY != 0 {
                w8(RXCSRL, RX_KEEP | RX_FLUSH);
            }
        }
    });
}

/// Halts endpoint `n` (1 to 5) in the direction `is_in`, or clears the
/// halt. Section 7.4: setting the halt keeps `SendStall` on; clearing it
/// also resets the data toggle. Both clear `SentStall` (a 0 in its bit).
pub(crate) fn set_halt(n: usize, is_in: bool, halted: bool) {
    indexed(n, || {
        if is_in {
            w8(
                TXCSRL,
                (TX_KEEP & !TX_SENTSTALL) | if halted { TX_SENDSTALL } else { TX_CLRDATATOG },
            );
        } else {
            w8(
                RXCSRL,
                (RX_KEEP & !RX_SENTSTALL) | if halted { RX_SENDSTALL } else { RX_CLRDATATOG },
            );
        }
    });
}

/// Whether endpoint `n` (1 to 5) is halted in the direction `is_in`.
#[cfg(feature = "usb")]
pub(crate) fn is_halted(n: usize, is_in: bool) -> bool {
    indexed(n, || {
        if is_in {
            r8(TXCSRL) & TX_SENDSTALL != 0
        } else {
            r8(RXCSRL) & RX_SENDSTALL != 0
        }
    })
}

/// If FEL left the controller connected, disconnects it, so the host sees
/// an unplug before the new device (section 4, step 1): the caller then
/// waits 50 ms. Returns whether it did.
pub(crate) fn disconnect_fel() -> bool {
    if mmio::read(USB_BGR_REG) & (1 << 24) != 0 {
        w8(POWER, 0);
        return true;
    }
    false
}

/// Clocks and resets: PHY0 reset off and clock on; OTG reset pulsed with
/// its bus clock on. Then ID forced high (B device, so peripheral), VBUS
/// forced valid; the change flags written 0 and the port interrupts off
/// (section 4, steps 2 and 3). [`session_ready`] says when to go on.
pub(crate) fn reset_core() {
    mmio::modify(USB0_CLK_REG, 0, 1 << 30 | 1 << 29);
    mmio::modify(USB_BGR_REG, 1 << 24, 0);
    timer::delay_us(1);
    mmio::modify(USB_BGR_REG, 0, 1 << 8);
    mmio::modify(USB_BGR_REG, 0, 1 << 24);
    mmio::modify(ISCR, 0xFC7F, 0b11 << 14 | 0b11 << 12 | 0b11 << 10);
}

/// Whether the B-device session is up (section 4, step 4).
pub(crate) fn session_ready() -> bool {
    r8(DEVCTL) & 0x85 == 0x81
}

/// Leaves the core disconnected with every interrupt off and none
/// pending, EP0 idle, and endpoints 1 to 5 unconfigured (section 4,
/// step 5).
pub(crate) fn clear_state() {
    w8(VEND0, 0);
    w8(POWER, 0);
    w16(INTRTXE, 0);
    w16(INTRRXE, 0);
    w8(INTRUSBE, 0);
    r8(INTRUSB);
    r16(INTRTX);
    r16(INTRRX);
    indexed(0, || {
        let csr = r8(CSR0L);
        if csr & CSR0_RXPKTRDY != 0 {
            w8(CSR0H, 1);
        }
        if csr & CSR0_SETUPEND != 0 {
            w8(CSR0L, CSR0_SERVICED_SETUPEND);
        }
        if csr & CSR0_SENTSTALL != 0 {
            w8(CSR0L, CSR0_CLEAR_SENTSTALL);
        }
    });
    for n in 1..=ENDPOINTS {
        indexed(n, || {
            w16(TXMAXP, 0);
            w16(RXMAXP, 0);
            w8(TXCSRH, 0);
            w8(RXCSRH, 0);
        });
    }
}

/// Takes the device off the bus and turns the core's interrupts off, if
/// the controller is clocked and out of reset: its registers do not
/// answer otherwise.
pub(crate) fn stop() {
    if mmio::read(USB_BGR_REG) & (1 << 24 | 1 << 8) == (1 << 24 | 1 << 8) {
        w8(POWER, 0);
        w8(INTRUSBE, 0);
        w16(INTRTXE, 0);
        w16(INTRRXE, 0);
    }
}
