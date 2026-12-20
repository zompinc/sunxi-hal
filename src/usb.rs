//! USB0 as a USB device for `embassy-usb`: the H616's Mentor MUSB core,
//! behind `embassy_usb_driver::Driver`.
//!
//! Written from `docs/musb.md`, a clean-room description of the core built
//! from Mentor's programming guide, the linux-sunxi wiki's register layout
//! and register dumps of this board; section numbers below refer to it.
//!
//! The core runs at full speed (12 Mbit/s): bulk endpoints have 64-byte
//! packets. Endpoint 0 is the control pipe (64-byte packets), and up to
//! five more endpoints each get their own number, IN or OUT, with a
//! single-buffered FIFO.
//!
//! ```ignore
//! let driver = sunxi_hal::usb::Driver::new();
//! let mut builder = embassy_usb::Builder::new(driver, config, ...);
//! ```
//!
//! To re-enumerate as another device (an Android Open Accessory moving
//! from phone mode to accessory mode), drop the `UsbDevice` with its
//! classes and endpoints: dropping the [`Bus`] takes the device off the bus,
//! which the host sees as an unplug, and [`Driver::new`] can then build the
//! next one. Wait a few hundred milliseconds in between so the host
//! notices the unplug.
//!
//! The interrupt handler only reads the three interrupt status registers,
//! which clear when read, and turns their bits into wakes; tasks look at
//! the endpoint registers themselves, so a wake is only a hint to look
//! again. Endpoint registers sit behind one shared INDEX register, so every
//! access to them runs in a critical section.

// The registers are reached through raw pointers.
#![allow(unsafe_code)]

use core::future::poll_fn;
use core::sync::atomic::{AtomicBool, AtomicU8, AtomicU16, AtomicU32, AtomicU64, Ordering};
use core::task::Poll;

use embassy_sync::waitqueue::AtomicWaker;
use embassy_time::Timer;
use embassy_usb_driver::{
    Direction, EndpointAddress, EndpointAllocError, EndpointConfig, EndpointDisabledError,
    EndpointError, EndpointInfo, EndpointType, Event, Speed, Unsupported,
};

use crate::{irq, mmio, timer};

const BASE: usize = 0x0510_0000;
const CCU: usize = 0x0300_1000;
const USB0_CLK_REG: usize = CCU + 0xA70;
const USB_BGR_REG: usize = CCU + 0xA8C;

// Common registers (section 2.1).
const POWER: usize = BASE + 0x40;
const DEVCTL: usize = BASE + 0x41;
const INDEX: usize = BASE + 0x42;
const VEND0: usize = BASE + 0x43;
const INTRTX: usize = BASE + 0x44;
const INTRRX: usize = BASE + 0x46;
const INTRTXE: usize = BASE + 0x48;
const INTRRXE: usize = BASE + 0x4A;
const INTRUSB: usize = BASE + 0x4C;
const INTRUSBE: usize = BASE + 0x50;
// Indexed registers (section 2.3).
const TXMAXP: usize = BASE + 0x80;
const CSR0L: usize = BASE + 0x82;
const CSR0H: usize = BASE + 0x83;
const TXCSRL: usize = BASE + 0x82;
const TXCSRH: usize = BASE + 0x83;
const RXMAXP: usize = BASE + 0x84;
const RXCSRL: usize = BASE + 0x86;
const RXCSRH: usize = BASE + 0x87;
const COUNT: usize = BASE + 0x88;
const TXFIFOSZ: usize = BASE + 0x90;
const TXFIFOADD: usize = BASE + 0x92;
const RXFIFOSZ: usize = BASE + 0x94;
const RXFIFOADD: usize = BASE + 0x96;
/// The device address, with INDEX 0 (open question 1 in the spec, settled
/// on the board).
const FADDR: usize = BASE + 0x98;
/// The port controller's ISCR (section 2.5).
const ISCR: usize = BASE + 0x400;

/// POWER bits.
const POWER_SOFTCONN: u8 = 1 << 6;
const POWER_HSENAB: u8 = 1 << 5;
const POWER_HSMODE: u8 = 1 << 4;
const POWER_RESUME: u8 = 1 << 2;
/// INTRUSB bits.
const USB_SUSPEND: u8 = 1 << 0;
const USB_RESUME: u8 = 1 << 1;
const USB_RESET: u8 = 1 << 2;
/// CSR0L bits and the values written (section 2.3.1).
const CSR0_RXPKTRDY: u8 = 1 << 0;
const CSR0_TXPKTRDY: u8 = 1 << 1;
const CSR0_SENTSTALL: u8 = 1 << 2;
const CSR0_SETUPEND: u8 = 1 << 4;
const CSR0_SERVICED: u8 = 0x40;
const CSR0_SERVICED_DATAEND: u8 = 0x48;
const CSR0_SERVICED_STALL: u8 = 0x60;
const CSR0_TX: u8 = 0x02;
const CSR0_TX_DATAEND: u8 = 0x0A;
const CSR0_STALL: u8 = 0x20;
const CSR0_CLEAR_SENTSTALL: u8 = 0x00;
const CSR0_SERVICED_SETUPEND: u8 = 0x80;
/// TXCSRL bits and the base value that leaves the clear-by-0 bits alone
/// (section 2.3.3).
const TX_PKTRDY: u8 = 1 << 0;
const TX_FIFONOTEMPTY: u8 = 1 << 1;
const TX_FLUSH: u8 = 1 << 3;
const TX_SENDSTALL: u8 = 1 << 4;
const TX_SENTSTALL: u8 = 1 << 5;
const TX_CLRDATATOG: u8 = 1 << 6;
const TX_KEEP: u8 = 0xA6;
/// TXCSRH: the FIFO is for IN (Mode), and the endpoint is isochronous.
const TXH_MODE: u8 = 1 << 5;
const TXH_ISO: u8 = 1 << 6;
/// RXCSRL bits and the base value (section 2.3.4).
const RX_PKTRDY: u8 = 1 << 0;
const RX_FLUSH: u8 = 1 << 4;
const RX_SENDSTALL: u8 = 1 << 5;
const RX_SENTSTALL: u8 = 1 << 6;
const RX_CLRDATATOG: u8 = 1 << 7;
const RX_KEEP: u8 = 0x45;
/// RXCSRL with `RxPktRdy` cleared and the other flags kept: releases a
/// packet.
const RX_RELEASE: u8 = 0x44;
/// RXCSRL bit 2: an isochronous packet could not be stored (`OverRun`);
/// cleared by writing 0.
const RX_OVERRUN: u8 = 1 << 2;
/// RXCSRH: the endpoint is isochronous.
const RXH_ISO: u8 = 1 << 6;
/// FIFOSZ: double-packet buffering, the FIFO holding two packets.
const FIFOSZ_DPB: u8 = 1 << 4;

/// Endpoints besides EP0: the core has five pairs (section 3.2).
const ENDPOINTS: usize = 5;
/// EP0's packet size, fixed by the core.
const EP0_MAX_PACKET: usize = 64;
/// FIFO RAM after EP0's 64 bytes. The H616 manual says 4 KiB + 64; the
/// spec caps it at the 3072 bytes FEL is seen using until RAMINFO is read
/// (section 4).
const FIFO_START: u16 = 64;
const FIFO_END: u16 = 3072;

fn r8(addr: usize) -> u8 {
    // SAFETY: an address of a USB0 register, always mapped as Device memory.
    unsafe { core::ptr::read_volatile(addr as *const u8) }
}
fn w8(addr: usize, value: u8) {
    // SAFETY: as for `r8`.
    unsafe { core::ptr::write_volatile(addr as *mut u8, value) }
}
fn r16(addr: usize) -> u16 {
    // SAFETY: as for `r8`; the 16-bit registers are 2-byte aligned.
    unsafe { core::ptr::read_volatile(addr as *const u16) }
}
fn w16(addr: usize, value: u16) {
    // SAFETY: as for `r16`.
    unsafe { core::ptr::write_volatile(addr as *mut u16, value) }
}
/// Endpoint `n`'s FIFO data port (open question 2, settled on the board).
fn fifo(n: usize) -> usize {
    BASE + 4 * n
}

/// Runs `f` with endpoint `n`'s registers selected, in a critical section:
/// INDEX is one register for all endpoints.
fn indexed<R>(n: usize, f: impl FnOnce() -> R) -> R {
    critical_section::with(|_| {
        #[expect(clippy::cast_possible_truncation, reason = "n < 16")]
        w8(INDEX, n as u8);
        f()
    })
}

fn r32(addr: usize) -> u32 {
    // SAFETY: as for `r8`; the FIFO ports are 4-byte aligned.
    unsafe { core::ptr::read_volatile(addr as *const u32) }
}
fn w32(addr: usize, value: u32) {
    // SAFETY: as for `r32`.
    unsafe { core::ptr::write_volatile(addr as *mut u32, value) }
}

/// Reads a packet from endpoint `n`'s FIFO: 32-bit words, then the odd
/// bytes, as section 2.4 allows (only the last accesses may be narrower).
fn fifo_read(n: usize, buf: &mut [u8]) {
    let (words, rest) = buf.as_chunks_mut::<4>();
    for w in words {
        *w = r32(fifo(n)).to_le_bytes();
    }
    for b in rest {
        *b = r8(fifo(n));
    }
}
/// Writes a packet to endpoint `n`'s FIFO, the same way.
fn fifo_write(n: usize, data: &[u8]) {
    let (words, rest) = data.as_chunks::<4>();
    for &w in words {
        w32(fifo(n), u32::from_le_bytes(w));
    }
    for &b in rest {
        w8(fifo(n), b);
    }
}

// Shared with the interrupt handler.
static BUS_WAKER: AtomicWaker = AtomicWaker::new();
static EP0_WAKER: AtomicWaker = AtomicWaker::new();
static IN_WAKERS: [AtomicWaker; ENDPOINTS + 1] = [const { AtomicWaker::new() }; ENDPOINTS + 1];
static OUT_WAKERS: [AtomicWaker; ENDPOINTS + 1] = [const { AtomicWaker::new() }; ENDPOINTS + 1];
/// The INTRUSB events this driver enables and reports. Not Discon: VBUS
/// is forced valid, so the session never ends (section 5.3).
const USB_ENABLED: u8 = USB_RESET | USB_RESUME | USB_SUSPEND;
/// INTRUSB bits seen and not yet reported by `poll`.
static USB_EVENTS: AtomicU8 = AtomicU8::new(0);
/// Set by every EP0 interrupt; `control_accept_set_address` waits for it.
static EP0_EVENT: AtomicBool = AtomicBool::new(false);
/// Endpoints the stack has enabled, bit n for endpoint n.
static IN_ENABLED: AtomicU16 = AtomicU16::new(0);
static OUT_ENABLED: AtomicU16 = AtomicU16::new(0);
/// Moves on at every bus reset, suspend and `disable`: a control
/// operation started before it is over (the trait's "aborting a control
/// transfer").
static EPOCH: AtomicU32 = AtomicU32::new(0);
/// Whether a [`Driver`] or its [`Bus`] exists.
static TAKEN: AtomicBool = AtomicBool::new(false);
/// POWER while connected: `SoftConn`, and `HSEnab` for high speed. Written
/// whole, never read-modify-write (section 2.2).
static POWER_ON: AtomicU8 = AtomicU8::new(POWER_SOFTCONN);

// Bring-up diagnostics.
static INTERRUPTS: AtomicU32 = AtomicU32::new(0);
static RESETS: AtomicU32 = AtomicU32::new(0);
static INITS: AtomicU32 = AtomicU32::new(0);
static SESSION_TIMEOUTS: AtomicU32 = AtomicU32::new(0);
/// Every `INTRUSB` value seen, OR-ed, and the last `INTRTX | INTRRX << 16`.
static USB_SEEN: AtomicU8 = AtomicU8::new(0);
static LAST_TX_RX: AtomicU32 = AtomicU32::new(0);
/// Interrupts whose `INTRUSB` read was not zero.
static USB_NONZERO: AtomicU32 = AtomicU32::new(0);
/// The interrupt storm guard: interrupts in the current 100 ms window.
static WINDOW_START_US: AtomicU64 = AtomicU64::new(0);
static WINDOW_COUNT: AtomicU32 = AtomicU32::new(0);
static STORMS: AtomicU32 = AtomicU32::new(0);
/// More interrupts than this in 100 ms is a storm: full speed carries at
/// most about 2000 packets in that time.
const STORM_LIMIT: u32 = 20_000;

/// The controller's state, for bring-up.
#[derive(Clone, Copy, Debug)]
pub struct Diagnostics {
    /// The word at 0x40: POWER, DEVCTL, INDEX, VEND0.
    pub power: u32,
    /// The port controller's ISCR.
    pub iscr: u32,
    /// Interrupts taken.
    pub interrupts: u32,
    /// Bus resets seen.
    pub resets: u32,
    /// Times the controller was set up (`Bus::enable`).
    pub inits: u32,
    /// Times the B-device session did not come up within 100 ms.
    pub session_timeouts: u32,
    /// Every `INTRUSB` value seen, OR-ed.
    pub usb_seen: u8,
    /// The last INTRTX (low half) and INTRRX (high half).
    pub last_tx_rx: u32,
    /// Times the storm guard turned the interrupt off.
    pub storms: u32,
    /// Interrupts whose `INTRUSB` read was not zero.
    pub usb_nonzero: u32,
}

/// The controller's state, for bring-up.
#[must_use]
pub fn diagnostics() -> Diagnostics {
    Diagnostics {
        power: mmio::read(POWER),
        iscr: mmio::read(ISCR),
        interrupts: INTERRUPTS.load(Ordering::Relaxed),
        resets: RESETS.load(Ordering::Relaxed),
        inits: INITS.load(Ordering::Relaxed),
        session_timeouts: SESSION_TIMEOUTS.load(Ordering::Relaxed),
        usb_seen: USB_SEEN.load(Ordering::Relaxed),
        last_tx_rx: LAST_TX_RX.load(Ordering::Relaxed),
        storms: STORMS.load(Ordering::Relaxed),
        usb_nonzero: USB_NONZERO.load(Ordering::Relaxed),
    }
}

/// Each endpoint's FIFO and packet size, set when it is allocated.
#[derive(Clone, Copy)]
struct Slot {
    max_packet: u16,
    /// FIFOSZ register value: log2(size) - 3, plus [`FIFOSZ_DPB`] for an
    /// isochronous endpoint.
    size_code: u8,
    /// Isochronous: one packet a transfer, no handshake, double-buffered.
    iso: bool,
    /// FIFOADD register value: start / 8.
    address: u16,
}
static mut SLOTS: [Option<Slot>; ENDPOINTS + 1] = [None; ENDPOINTS + 1];

fn slot(n: usize) -> Slot {
    // SAFETY: written only by `Driver::new` and `Driver::alloc`, before
    // `start`; read after.
    unsafe { SLOTS[n] }.expect("endpoint allocated")
}

fn wake_all() {
    BUS_WAKER.wake();
    EP0_EVENT.store(true, Ordering::Release);
    EP0_WAKER.wake();
    for w in IN_WAKERS.iter().chain(OUT_WAKERS.iter()) {
        w.wake();
    }
}

fn on_interrupt() {
    INTERRUPTS.fetch_add(1, Ordering::Relaxed);
    // An interrupt that never clears would starve every task: turn it off
    // and let `diagnostics` show it.
    let now = timer::now_us();
    if now - WINDOW_START_US.load(Ordering::Relaxed) > 100_000 {
        WINDOW_START_US.store(now, Ordering::Relaxed);
        WINDOW_COUNT.store(0, Ordering::Relaxed);
    }
    if WINDOW_COUNT.fetch_add(1, Ordering::Relaxed) > STORM_LIMIT {
        STORMS.fetch_add(1, Ordering::Relaxed);
        irq::disable(irq::Interrupt::UsbOtg);
    }
    let seen = r8(INTRUSB);
    let tx = r16(INTRTX);
    let rx = r16(INTRRX);
    // On the H616 they clear by writing 1, not on read as the Mentor
    // guide says: write back what was read (section 2.1).
    w8(INTRUSB, seen);
    w16(INTRTX, tx);
    w16(INTRRX, rx);
    if seen != 0 {
        USB_NONZERO.fetch_add(1, Ordering::Relaxed);
    }
    USB_SEEN.fetch_or(seen, Ordering::Relaxed);
    LAST_TX_RX.store(u32::from(tx) | u32::from(rx) << 16, Ordering::Relaxed);
    // SOF and the rest latch whether enabled or not.
    let usb = seen & USB_ENABLED;
    if usb & USB_RESET != 0 {
        RESETS.fetch_add(1, Ordering::Relaxed);
        EPOCH.fetch_add(1, Ordering::AcqRel);
        IN_ENABLED.store(0, Ordering::Release);
        OUT_ENABLED.store(0, Ordering::Release);
        // A reset turns every endpoint interrupt back on (section 5.1).
        // Put them right here, before any endpoint is enabled again.
        w16(INTRTXE, 1);
        w16(INTRRXE, 0);
        // A suspend or resume from before the reset is stale.
        USB_EVENTS.store(USB_RESET, Ordering::Release);
    } else if usb != 0 {
        if usb & USB_SUSPEND != 0 {
            EPOCH.fetch_add(1, Ordering::AcqRel);
        }
        USB_EVENTS.fetch_or(usb, Ordering::AcqRel);
    }
    if usb != 0 {
        wake_all();
    }
    if tx & 1 != 0 {
        EP0_EVENT.store(true, Ordering::Release);
        EP0_WAKER.wake();
        // A SETUP is a bus event for `poll`.
        BUS_WAKER.wake();
    }
    for n in 1..=ENDPOINTS {
        if tx & (1 << n) != 0 {
            IN_WAKERS[n].wake();
        }
        if rx & (1 << n) != 0 {
            OUT_WAKERS[n].wake();
        }
    }
}

/// The USB0 controller as an `embassy-usb` device driver.
pub struct Driver {
    next_endpoint: usize,
    next_fifo: u16,
}

impl Driver {
    /// Takes USB0, to run at `speed` at most: [`Speed::High`] lets the
    /// host negotiate high speed, anything else keeps it at full speed.
    /// At high speed, bulk endpoints must have 512-byte packets, and a
    /// full-speed-only host then cannot use them. Needs interrupts set up
    /// ([`irq::init`], which [`crate::embassy::run`] does).
    ///
    /// Can be called again once the previous [`Bus`] is dropped: the next
    /// [`Bus::enable`](embassy_usb_driver::Bus::enable) resets the
    /// controller, so the new device starts from fresh endpoint and FIFO
    /// state. Endpoints of the previous device must be dropped by then.
    ///
    /// # Panics
    ///
    /// If a `Driver` or its `Bus` still exists.
    #[must_use]
    pub fn new(speed: Speed) -> Self {
        assert!(
            !TAKEN.swap(true, Ordering::AcqRel),
            "usb::Driver taken twice"
        );
        // SAFETY: no other `Driver` or `Bus` exists, and endpoints of the
        // previous device are gone, so nothing reads the slots.
        unsafe {
            SLOTS = [None; ENDPOINTS + 1];
        }
        POWER_ON.store(
            if speed == Speed::High {
                POWER_SOFTCONN | POWER_HSENAB
            } else {
                POWER_SOFTCONN
            },
            Ordering::Relaxed,
        );
        Self {
            next_endpoint: 1,
            next_fifo: FIFO_START,
        }
    }

    fn alloc(
        &mut self,
        config: &EndpointConfig,
        dir: Direction,
    ) -> Result<Endpoint, EndpointAllocError> {
        if config.ep_type == EndpointType::Control {
            return Err(EndpointAllocError);
        }
        // An isochronous FIFO holds two packets, so the next is loaded (IN)
        // or the last kept (OUT) while the core moves one (section 7.6).
        let iso = config.ep_type == EndpointType::Isochronous;
        let n = match config.addr {
            Some(addr) if addr.index() >= self.next_endpoint && addr.index() <= ENDPOINTS => {
                addr.index()
            }
            Some(_) => return Err(EndpointAllocError),
            None => self.next_endpoint,
        };
        if n > ENDPOINTS {
            return Err(EndpointAllocError);
        }
        let max_packet = config.max_packet_size;
        let size = max_packet.max(8).next_power_of_two();
        let fifo = if iso { 2 * size } else { size };
        // Each FIFO aligned to its own size, as FEL's are (section 4).
        let start = self.next_fifo.next_multiple_of(fifo);
        if size > 1024 || start + fifo > FIFO_END {
            return Err(EndpointAllocError);
        }
        #[expect(clippy::cast_possible_truncation, reason = "size <= 1024")]
        let size_code = (size.trailing_zeros() - 3) as u8 | if iso { FIFOSZ_DPB } else { 0 };
        let address = start / 8;
        self.next_fifo = start + fifo;
        self.next_endpoint = n + 1;
        // SAFETY: allocation runs before `start`, on one core; nothing reads
        // the slots yet.
        unsafe {
            SLOTS[n] = Some(Slot {
                max_packet,
                size_code,
                iso,
                address,
            });
        }
        Ok(Endpoint {
            info: EndpointInfo::new(
                EndpointAddress::from_parts(n, dir),
                config.ep_type,
                max_packet,
                config.interval,
            ),
            n,
        })
    }
}

impl embassy_usb_driver::Driver<'_> for Driver {
    type EndpointOut = Endpoint;
    type EndpointIn = Endpoint;
    type Bus = Bus;

    fn alloc_endpoint_out(
        &mut self,
        config: &EndpointConfig,
    ) -> Result<Endpoint, EndpointAllocError> {
        self.alloc(config, Direction::Out)
    }

    fn alloc_endpoint_in(
        &mut self,
        config: &EndpointConfig,
    ) -> Result<Endpoint, EndpointAllocError> {
        self.alloc(config, Direction::In)
    }

    fn start(self, control_max_packet_size: u16) -> Bus {
        assert_eq!(
            usize::from(control_max_packet_size),
            EP0_MAX_PACKET,
            "the MUSB's EP0 packet size is 64"
        );
        irq::set_handler(irq::Interrupt::UsbOtg, on_interrupt);
        // The `Bus` now holds the controller; it frees it when dropped.
        core::mem::forget(self);
        Bus { powered: false }
    }
}

impl Drop for Driver {
    /// A `Driver` dropped before `start` frees the controller.
    fn drop(&mut self) {
        TAKEN.store(false, Ordering::Release);
    }
}

/// The bus and the control pipe. Dropping it takes the device off the bus.
pub struct Bus {
    powered: bool,
}

impl Drop for Bus {
    /// Disconnects (`SoftConn` off, which the host sees as an unplug),
    /// masks the controller's interrupt until the next `enable`, and frees
    /// the controller for the next [`Driver::new`].
    fn drop(&mut self) {
        disconnect();
        TAKEN.store(false, Ordering::Release);
    }
}

/// Takes the device off the bus and stops its interrupts; ends every
/// transfer in progress.
fn disconnect() {
    // Only with the controller clocked and out of reset: its registers do
    // not answer otherwise.
    if mmio::read(USB_BGR_REG) & (1 << 24 | 1 << 8) == (1 << 24 | 1 << 8) {
        w8(POWER, 0);
        w8(INTRUSBE, 0);
        w16(INTRTXE, 0);
        w16(INTRRXE, 0);
    }
    irq::disable(irq::Interrupt::UsbOtg);
    IN_ENABLED.store(0, Ordering::Release);
    OUT_ENABLED.store(0, Ordering::Release);
    EPOCH.fetch_add(1, Ordering::AcqRel);
    wake_all();
}

/// CSR0L, read with EP0 selected.
fn csr0() -> u8 {
    indexed(0, || r8(CSR0L))
}

/// Whether the current control transfer was cut short: a `SetupEnd` or a
/// stall, left for `poll` to clear.
fn ep0_aborted(csr: u8) -> bool {
    csr & (CSR0_SETUPEND | CSR0_SENTSTALL) != 0
}

/// Writes CSR0L, unless the control transfer begun in `epoch` is over:
/// the epoch moved on, the core reports an abort, or (with
/// `needs_packet`) no SETUP or OUT packet waits to be serviced. Clears
/// `EP0_EVENT` first, so an interrupt after the write is the one waited
/// for. Returns whether it wrote.
fn ep0_write(epoch: u32, value: u8, needs_packet: bool) -> bool {
    indexed(0, || {
        let csr = r8(CSR0L);
        if EPOCH.load(Ordering::Acquire) != epoch
            || ep0_aborted(csr)
            || (needs_packet && csr & CSR0_RXPKTRDY == 0)
        {
            return false;
        }
        EP0_EVENT.store(false, Ordering::Release);
        w8(CSR0L, value);
        true
    })
}

/// Waits until CSR0L satisfies `ready`, looking at the register after
/// every EP0 interrupt. `None` if the transfer begun in `epoch` is over.
async fn ep0_wait(epoch: u32, ready: impl Fn(u8) -> bool) -> Option<u8> {
    poll_fn(|cx| {
        EP0_WAKER.register(cx.waker());
        if EPOCH.load(Ordering::Acquire) != epoch {
            return Poll::Ready(None);
        }
        let csr = csr0();
        if ep0_aborted(csr) {
            Poll::Ready(None)
        } else if ready(csr) {
            Poll::Ready(Some(csr))
        } else {
            Poll::Pending
        }
    })
    .await
}

impl Bus {
    async fn init() {
        INITS.fetch_add(1, Ordering::Relaxed);
        // Disconnect if FEL left the controller connected, so the host sees
        // an unplug before the new device (section 4, step 1).
        if mmio::read(USB_BGR_REG) & (1 << 24) != 0 {
            w8(POWER, 0);
            Timer::after_millis(50).await;
        }
        // Clocks and resets: PHY0 reset off and clock on; OTG reset pulsed
        // with its bus clock on.
        mmio::modify(USB0_CLK_REG, 0, 1 << 30 | 1 << 29);
        mmio::modify(USB_BGR_REG, 1 << 24, 0);
        timer::delay_us(1);
        mmio::modify(USB_BGR_REG, 0, 1 << 8);
        mmio::modify(USB_BGR_REG, 0, 1 << 24);
        // ID forced high (B device, so peripheral), VBUS forced valid; the
        // change flags written 0 and the port interrupts off (section 4,
        // step 3).
        mmio::modify(ISCR, 0xFC7F, 0b11 << 14 | 0b11 << 12 | 0b11 << 10);
        // Wait for the B-device session (step 4).
        let mut waited = 0;
        while r8(DEVCTL) & 0x85 != 0x81 {
            if waited == 100 {
                SESSION_TIMEOUTS.fetch_add(1, Ordering::Relaxed);
                break;
            }
            Timer::after_millis(1).await;
            waited += 1;
        }
        w8(VEND0, 0);
        // Full speed only: HSEnab off, SoftConn off (step 5).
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
        USB_EVENTS.store(0, Ordering::Release);
        EP0_EVENT.store(false, Ordering::Release);
        IN_ENABLED.store(0, Ordering::Release);
        OUT_ENABLED.store(0, Ordering::Release);
        EPOCH.fetch_add(1, Ordering::AcqRel);
        w8(INTRUSBE, USB_ENABLED);
        w16(INTRTXE, 1);
        irq::enable(irq::Interrupt::UsbOtg);
        w8(POWER, POWER_ON.load(Ordering::Relaxed));
    }
}

impl embassy_usb_driver::Bus for Bus {
    async fn enable(&mut self) {
        Self::init().await;
    }

    async fn disable(&mut self) {
        disconnect();
    }

    async fn poll(&mut self) -> Event {
        if !self.powered {
            // VBUS is forced valid: power is always there.
            self.powered = true;
            return Event::PowerDetected;
        }
        poll_fn(|cx| {
            BUS_WAKER.register(cx.waker());
            // Bus events first: they make a SETUP received before them stale.
            let events = USB_EVENTS.load(Ordering::Acquire);
            for bit in [USB_RESET, USB_SUSPEND, USB_RESUME] {
                if events & bit == 0 {
                    continue;
                }
                USB_EVENTS.fetch_and(!bit, Ordering::AcqRel);
                return Poll::Ready(match bit {
                    USB_RESET => {
                        let speed = if r8(POWER) & POWER_HSMODE != 0 {
                            Speed::High
                        } else {
                            Speed::Full
                        };
                        Event::Reset(speed)
                    }
                    USB_SUSPEND => Event::Suspend,
                    _ => Event::Resume,
                });
            }
            // EP0 (section 6.1): clear a stall or an aborted transfer, then
            // look for a SETUP.
            let setup = indexed(0, || {
                let csr = r8(CSR0L);
                if csr & CSR0_SENTSTALL != 0 {
                    w8(CSR0L, CSR0_CLEAR_SENTSTALL);
                }
                if csr & CSR0_SETUPEND != 0 {
                    w8(CSR0L, CSR0_SERVICED_SETUPEND);
                }
                if csr & CSR0_RXPKTRDY == 0 {
                    return None;
                }
                if r16(COUNT) != 8 {
                    // An OUT data packet nobody waits for: stall it, or EP0
                    // stays stuck on it.
                    w8(CSR0L, CSR0_SERVICED_STALL);
                    return None;
                }
                let mut setup = [0; 8];
                fifo_read(0, &mut setup);
                Some(setup)
            });
            match setup {
                Some(setup) => Poll::Ready(Event::Setup(setup)),
                None => Poll::Pending,
            }
        })
        .await
    }

    fn control_max_packet_size(&self) -> usize {
        EP0_MAX_PACKET
    }

    async fn control_data_out(&mut self, buf: &mut [u8]) -> Result<usize, EndpointError> {
        let epoch = EPOCH.load(Ordering::Acquire);
        // Done with the SETUP; the data stage follows (section 6.2).
        if !ep0_write(epoch, CSR0_SERVICED, true) {
            return Err(EndpointError::Disabled);
        }
        let mut total = 0;
        loop {
            ep0_wait(epoch, |csr| csr & CSR0_RXPKTRDY != 0)
                .await
                .ok_or(EndpointError::Disabled)?;
            let n = indexed(0, || usize::from(r16(COUNT)));
            if total + n > buf.len() {
                ep0_write(epoch, CSR0_SERVICED_STALL, true);
                return Err(EndpointError::BufferOverflow);
            }
            indexed(0, || fifo_read(0, &mut buf[total..total + n]));
            total += n;
            if total == buf.len() || n < EP0_MAX_PACKET {
                // Leave RxPktRdy set: `control_accept` or `control_reject`
                // ends the stage with the status it chooses (section 6.5).
                return Ok(total);
            }
            if !ep0_write(epoch, CSR0_SERVICED, true) {
                return Err(EndpointError::Disabled);
            }
        }
    }

    async fn control_data_in(
        &mut self,
        data: &[u8],
        needs_zlp: bool,
    ) -> Result<(), EndpointDisabledError> {
        let epoch = EPOCH.load(Ordering::Acquire);
        if !ep0_write(epoch, CSR0_SERVICED, true) {
            return Err(EndpointDisabledError);
        }
        let zlp = needs_zlp && !data.is_empty() && data.len().is_multiple_of(EP0_MAX_PACKET);
        let mut chunks = data.chunks(EP0_MAX_PACKET).peekable();
        loop {
            let chunk = chunks.next().unwrap_or(&[]);
            let last = chunks.peek().is_none() && (!zlp || chunk.is_empty());
            let sent = indexed(0, || {
                if EPOCH.load(Ordering::Acquire) != epoch || ep0_aborted(r8(CSR0L)) {
                    return false;
                }
                fifo_write(0, chunk);
                w8(CSR0L, if last { CSR0_TX_DATAEND } else { CSR0_TX });
                true
            });
            if !sent {
                return Err(EndpointDisabledError);
            }
            if last {
                // The core runs the status stage itself (section 6.3).
                return Ok(());
            }
            ep0_wait(epoch, |csr| csr & CSR0_TXPKTRDY == 0)
                .await
                .ok_or(EndpointDisabledError)?;
        }
    }

    async fn control_accept(&mut self) {
        // Serviced + DataEnd: the core answers the status stage.
        ep0_write(EPOCH.load(Ordering::Acquire), CSR0_SERVICED_DATAEND, true);
    }

    async fn control_reject(&mut self) {
        indexed(0, || {
            let csr = r8(CSR0L);
            if ep0_aborted(csr) {
                return;
            }
            w8(
                CSR0L,
                if csr & CSR0_RXPKTRDY != 0 {
                    CSR0_SERVICED_STALL
                } else {
                    CSR0_STALL
                },
            );
        });
    }

    async fn control_accept_set_address(&mut self, addr: u8) {
        // Accept first; the address takes effect once the status stage is
        // done, which the next EP0 interrupt says (section 6.4).
        let epoch = EPOCH.load(Ordering::Acquire);
        if !ep0_write(epoch, CSR0_SERVICED_DATAEND, true) {
            return;
        }
        let done = poll_fn(|cx| {
            EP0_WAKER.register(cx.waker());
            if EPOCH.load(Ordering::Acquire) != epoch {
                Poll::Ready(false)
            } else if EP0_EVENT.swap(false, Ordering::AcqRel) {
                Poll::Ready(true)
            } else {
                Poll::Pending
            }
        })
        .await;
        if done && !ep0_aborted(csr0()) {
            indexed(0, || w8(FADDR, addr & 0x7F));
        }
    }

    #[expect(
        clippy::unused_async_trait_impl,
        reason = "the trait's signature; the work is synchronous"
    )]
    async fn endpoint_set_enabled(&mut self, ep_addr: EndpointAddress, enabled: bool) {
        let n = ep_addr.index();
        if n == 0 || n > ENDPOINTS {
            return;
        }
        let bit = 1u16 << n;
        if ep_addr.is_in() {
            if enabled {
                let s = slot(n);
                indexed(n, || {
                    w8(TXFIFOSZ, s.size_code);
                    w16(TXFIFOADD, s.address);
                    w16(TXMAXP, s.max_packet);
                    w8(TXCSRH, TXH_MODE | if s.iso { TXH_ISO } else { 0 });
                    // Twice: a double-buffered FIFO may hold two packets.
                    for _ in 0..2 {
                        if r8(TXCSRL) & TX_FIFONOTEMPTY != 0 {
                            w8(TXCSRL, TX_KEEP | TX_FLUSH);
                        }
                    }
                    w8(TXCSRL, TX_KEEP | TX_CLRDATATOG);
                    w16(INTRTXE, r16(INTRTXE) | bit);
                });
                IN_ENABLED.fetch_or(bit, Ordering::AcqRel);
            } else {
                IN_ENABLED.fetch_and(!bit, Ordering::AcqRel);
                indexed(n, || {
                    w16(INTRTXE, r16(INTRTXE) & !bit);
                    if r8(TXCSRL) & (TX_PKTRDY | TX_FIFONOTEMPTY) != 0 {
                        w8(TXCSRL, TX_KEEP | TX_FLUSH);
                    }
                });
            }
            IN_WAKERS[n].wake();
        } else {
            if enabled {
                let s = slot(n);
                indexed(n, || {
                    w8(RXFIFOSZ, s.size_code);
                    w16(RXFIFOADD, s.address);
                    w16(RXMAXP, s.max_packet);
                    w8(RXCSRH, if s.iso { RXH_ISO } else { 0 });
                    for _ in 0..2 {
                        if r8(RXCSRL) & RX_PKTRDY != 0 {
                            w8(RXCSRL, RX_KEEP | RX_FLUSH);
                        }
                    }
                    w8(RXCSRL, RX_KEEP | RX_CLRDATATOG);
                    w16(INTRRXE, r16(INTRRXE) | bit);
                });
                OUT_ENABLED.fetch_or(bit, Ordering::AcqRel);
            } else {
                OUT_ENABLED.fetch_and(!bit, Ordering::AcqRel);
                indexed(n, || {
                    w16(INTRRXE, r16(INTRRXE) & !bit);
                    if r8(RXCSRL) & RX_PKTRDY != 0 {
                        w8(RXCSRL, RX_KEEP | RX_FLUSH);
                    }
                });
            }
            OUT_WAKERS[n].wake();
        }
    }

    fn endpoint_is_enabled(&mut self, ep_addr: EndpointAddress) -> bool {
        is_enabled(ep_addr)
    }

    async fn endpoint_set_stalled(&mut self, ep_addr: EndpointAddress, stalled: bool) {
        set_stalled(ep_addr, stalled);
    }

    fn endpoint_is_stalled(&mut self, ep_addr: EndpointAddress) -> bool {
        is_stalled(ep_addr)
    }

    async fn remote_wakeup(&mut self) -> Result<(), Unsupported> {
        // Resume signalling for 10 ms (section 5.2).
        let on = POWER_ON.load(Ordering::Relaxed);
        w8(POWER, on | POWER_RESUME);
        Timer::after_millis(10).await;
        w8(POWER, on);
        Ok(())
    }
}

fn is_enabled(ep_addr: EndpointAddress) -> bool {
    let mask = if ep_addr.is_in() {
        &IN_ENABLED
    } else {
        &OUT_ENABLED
    };
    ep_addr.index() == 0 || mask.load(Ordering::Acquire) & (1 << ep_addr.index()) != 0
}

fn set_stalled(ep_addr: EndpointAddress, stalled: bool) {
    let n = ep_addr.index();
    if n == 0 {
        if stalled {
            indexed(0, || w8(CSR0L, CSR0_STALL));
        }
        return;
    }
    // Section 7.4: setting the halt keeps SendStall on; clearing it also
    // resets the data toggle. Both clear SentStall (a 0 in its bit).
    indexed(n, || {
        if ep_addr.is_in() {
            w8(
                TXCSRL,
                (TX_KEEP & !TX_SENTSTALL) | if stalled { TX_SENDSTALL } else { TX_CLRDATATOG },
            );
        } else {
            w8(
                RXCSRL,
                (RX_KEEP & !RX_SENTSTALL) | if stalled { RX_SENDSTALL } else { RX_CLRDATATOG },
            );
        }
    });
}

fn is_stalled(ep_addr: EndpointAddress) -> bool {
    let n = ep_addr.index();
    if n == 0 {
        return false;
    }
    indexed(n, || {
        if ep_addr.is_in() {
            r8(TXCSRL) & TX_SENDSTALL != 0
        } else {
            r8(RXCSRL) & RX_SENDSTALL != 0
        }
    })
}

/// A bulk, interrupt or isochronous endpoint, IN or OUT. An isochronous
/// one moves one packet per [`read_transfer`] or [`write_transfer`]: the
/// host takes or sends at most one each interval.
///
/// [`read_transfer`]: embassy_usb_driver::EndpointOut::read_transfer
/// [`write_transfer`]: embassy_usb_driver::EndpointIn::write_transfer
pub struct Endpoint {
    info: EndpointInfo,
    n: usize,
}

impl Endpoint {
    fn iso(&self) -> bool {
        self.info.ep_type == EndpointType::Isochronous
    }

    fn waker(&self) -> &'static AtomicWaker {
        if self.info.addr.is_in() {
            &IN_WAKERS[self.n]
        } else {
            &OUT_WAKERS[self.n]
        }
    }

    /// Waits until `ready` holds for the endpoint's control/status register
    /// (read with the endpoint selected), or the endpoint is disabled.
    async fn wait_csr(
        &self,
        csr: usize,
        ready: impl Fn(u8) -> bool,
    ) -> Result<(), EndpointDisabledError> {
        poll_fn(|cx| {
            self.waker().register(cx.waker());
            if !is_enabled(self.info.addr) {
                return Poll::Ready(Err(EndpointDisabledError));
            }
            if ready(indexed(self.n, || r8(csr))) {
                Poll::Ready(Ok(()))
            } else {
                Poll::Pending
            }
        })
        .await
    }
}

impl embassy_usb_driver::Endpoint for Endpoint {
    fn info(&self) -> EndpointInfo {
        self.info
    }

    async fn wait_enabled(&mut self) {
        poll_fn(|cx| {
            self.waker().register(cx.waker());
            if is_enabled(self.info.addr) {
                Poll::Ready(())
            } else {
                Poll::Pending
            }
        })
        .await;
    }

    fn is_enabled(&self) -> bool {
        is_enabled(self.info.addr)
    }

    async fn set_stalled(&mut self, stalled: bool) {
        set_stalled(self.info.addr, stalled);
    }

    fn is_stalled(&self) -> bool {
        is_stalled(self.info.addr)
    }
}

impl embassy_usb_driver::EndpointOut for Endpoint {
    async fn read_transfer(&mut self, buf: &mut [u8]) -> Result<usize, EndpointError> {
        let max = usize::from(self.info.max_packet_size);
        let iso = self.iso();
        let mut total = 0;
        loop {
            self.wait_csr(RXCSRL, |csr| csr & RX_PKTRDY != 0).await?;
            let n = self.n;
            let got = indexed(n, || {
                let len = usize::from(r16(COUNT));
                let stall = r8(RXCSRL) & RX_SENDSTALL;
                if total + len > buf.len() {
                    w8(RXCSRL, RX_KEEP | stall | RX_FLUSH);
                    return None;
                }
                fifo_read(n, &mut buf[total..total + len]);
                // Release the FIFO: RxPktRdy cleared, other flags kept, but
                // an isochronous OverRun cleared: it has been seen.
                let release = if iso {
                    RX_RELEASE & !RX_OVERRUN
                } else {
                    RX_RELEASE
                };
                w8(RXCSRL, release | stall);
                Some(len)
            });
            let len = got.ok_or(EndpointError::BufferOverflow)?;
            total += len;
            if iso || len < max || total == buf.len() {
                return Ok(total);
            }
        }
    }
}

impl embassy_usb_driver::EndpointIn for Endpoint {
    async fn write_transfer(
        &mut self,
        buf: &[u8],
        needs_zlp: bool,
    ) -> Result<(), EndpointDisabledError> {
        let max = usize::from(self.info.max_packet_size);
        if self.iso() {
            return self.write_iso(buf).await;
        }
        let zlp = needs_zlp && !buf.is_empty() && buf.len().is_multiple_of(max);
        let mut chunks = buf.chunks(max);
        let mut first = true;
        loop {
            let chunk = match chunks.next() {
                Some(chunk) => chunk,
                None if first || zlp => &[][..],
                None => return Ok(()),
            };
            let empty = chunk.is_empty();
            self.wait_csr(TXCSRL, |csr| csr & (TX_PKTRDY | TX_FIFONOTEMPTY) == 0)
                .await?;
            let n = self.n;
            indexed(n, || {
                fifo_write(n, chunk);
                let stall = r8(TXCSRL) & TX_SENDSTALL;
                w8(TXCSRL, TX_KEEP | stall | TX_PKTRDY);
            });
            if empty {
                return Ok(());
            }
            first = false;
        }
    }
}

impl Endpoint {
    /// Queues one isochronous packet (a longer `buf` is cut to the
    /// endpoint's packet size) once a half of the FIFO is free.
    async fn write_iso(&mut self, buf: &[u8]) -> Result<(), EndpointDisabledError> {
        let packet = &buf[..buf.len().min(usize::from(self.info.max_packet_size))];
        // With double buffering, TxPktRdy clears as soon as the core has a
        // free half to load (section 7.6).
        self.wait_csr(TXCSRL, |csr| csr & TX_PKTRDY == 0).await?;
        let n = self.n;
        indexed(n, || {
            fifo_write(n, packet);
            w8(TXCSRL, TX_KEEP | TX_PKTRDY);
        });
        Ok(())
    }
}
