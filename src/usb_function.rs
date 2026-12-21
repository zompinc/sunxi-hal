//! USB0 as a polled `usb-function` controller: the device side the other
//! boards' controllers carry (rockchip-hal's DWC3 through `dwc3-device`),
//! so their classes (`usb-audio`'s headset, `usb-mtp`) run here unchanged.
//!
//! The program owns the [`Function`] and calls [`Controller::poll`] with
//! it in its main loop, then moves data with the [`Endpoints`] methods.
//! Nothing waits and no interrupt is used: `poll` reads the core's latched
//! status, answers endpoint 0 a stage at a time, and reports what happened
//! in a [`Notice`].
//!
//! Chapter 9 is the function's (`usb_function::standard`), and what a
//! control transfer's stages carry is `usb_function::plan`'s; this module
//! only moves the stages through EP0's FIFO (section 6 of `docs/musb.md`)
//! and carries out each [`Effect`].
//!
//! Each endpoint address `n` (1 to 5) has an IN and an OUT side, with a
//! FIFO each, allocated the first time a configuration lists it.
//! Isochronous FIFOs hold two packets.

use core::convert::Infallible;
use core::sync::atomic::Ordering;

use usb_function::{
    Effect, EndpointInfo, Endpoints, Failed, Function, Setup, Speed, Stage, Status, TransferKind,
    plan,
};

#[expect(clippy::wildcard_imports, reason = "the core's register map")]
use crate::musb::*;
use crate::timer;

/// The longest IN data stage: a configuration descriptor and more.
const EP0_BUFFER: usize = 1024;
/// What a bulk IN endpoint holds of a transfer not yet in the FIFO.
const IN_BUFFER: usize = 2048;

/// What a [`Controller::poll`] found, for the program to act on.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent events, as dwc3-device's Notice has them"
)]
pub struct Notice {
    /// The host reset the bus: nothing is configured any more.
    pub reset: bool,
    /// The bus came up after a reset, at this speed.
    pub connected: Option<Speed>,
    /// The host set a configuration, or took it away.
    pub configuration: bool,
    /// An OUT endpoint has bytes to read.
    pub received: bool,
    /// An IN endpoint sent a packet: there may be room to write.
    pub sent: bool,
    /// The link was suspended.
    pub suspended: bool,
    /// The host switched an interface to another alternate setting, which
    /// enabled or disabled endpoints: an audio stream opened or closed.
    pub interface: bool,
}

/// Endpoint 0's place in a control transfer.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Ep0 {
    /// Waiting for a SETUP.
    Idle,
    /// Sending `len` bytes of the buffer, `sent` of them loaded so far,
    /// then a zero-length packet if `zero_packet`.
    In {
        len: usize,
        sent: usize,
        zero_packet: bool,
    },
    /// Receiving `wanted` bytes into the buffer, `got` so far.
    Out { wanted: usize, got: usize },
    /// The status stage of `SET_ADDRESS` is under way: take the address
    /// once it is over (section 6.4).
    Address(u8),
}

/// One direction of endpoint `n`.
#[derive(Clone, Copy)]
struct Side {
    /// Its FIFO, once a configuration has listed it.
    slot: Option<Slot>,
    enabled: bool,
}

const NO_SIDE: Side = Side {
    slot: None,
    enabled: false,
};

/// A bulk or interrupt IN endpoint's transfer: the bytes not yet in the
/// FIFO.
struct InQueue {
    bytes: [u8; IN_BUFFER],
    start: usize,
    end: usize,
    /// Bytes loaded into the FIFO and not yet sent.
    loaded: usize,
    /// The last packet loaded was full, so the transfer still needs its
    /// end: more bytes, or a zero-length packet.
    open: bool,
    zero_length_packets: bool,
}

/// A bulk or interrupt OUT endpoint's packet, read out of the FIFO and not
/// yet all taken.
struct OutStash {
    bytes: [u8; 512],
    start: usize,
    end: usize,
}

/// USB0, running as a device for a [`Function`].
pub struct Controller {
    ep0: Ep0,
    buffer: [u8; EP0_BUFFER],
    fifos: Fifos,
    ins: [Side; ENDPOINTS + 1],
    outs: [Side; ENDPOINTS + 1],
    queues: [InQueue; ENDPOINTS + 1],
    stashes: [OutStash; ENDPOINTS + 1],
}

impl Controller {
    /// Takes USB0, brings the core up and connects, at `speed` at most.
    /// Blocks for up to 150 ms (the unplug FEL needs the host to see, and
    /// the B-device session).
    ///
    /// # Panics
    ///
    /// If another driver holds USB0.
    #[must_use]
    pub fn new<F: Function>(speed: Speed, function: &mut F) -> Self {
        assert!(!TAKEN.swap(true, Ordering::AcqRel), "USB0 taken twice");
        if disconnect_fel() {
            timer::delay_us(50_000);
        }
        reset_core();
        let start = timer::now_us();
        while !session_ready() && timer::now_us() - start < 100_000 {}
        clear_state();
        function.reset();
        w8(
            POWER,
            if speed == Speed::High {
                POWER_SOFTCONN | POWER_HSENAB
            } else {
                POWER_SOFTCONN
            },
        );
        Self {
            ep0: Ep0::Idle,
            buffer: [0; EP0_BUFFER],
            fifos: Fifos::new(),
            ins: [NO_SIDE; ENDPOINTS + 1],
            outs: [NO_SIDE; ENDPOINTS + 1],
            queues: [const {
                InQueue {
                    bytes: [0; IN_BUFFER],
                    start: 0,
                    end: 0,
                    loaded: 0,
                    open: false,
                    zero_length_packets: true,
                }
            }; ENDPOINTS + 1],
            stashes: [const {
                OutStash {
                    bytes: [0; 512],
                    start: 0,
                    end: 0,
                }
            }; ENDPOINTS + 1],
        }
    }

    /// Looks at the core: bus events, endpoint 0's control transfers
    /// (answered by `function`), and the bulk IN queues, which it moves
    /// into the FIFOs. Call it often: a control transfer moves one packet
    /// per call, and the host waits at most 5 s for a whole one.
    pub fn poll<F: Function>(&mut self, function: &mut F) -> Notice {
        let mut notice = Notice::default();
        let usb = r8(INTRUSB);
        let tx = r16(INTRTX);
        let rx = r16(INTRRX);
        // On the H616 they clear by writing 1 (section 2.1).
        w8(INTRUSB, usb);
        w16(INTRTX, tx);
        w16(INTRRX, rx);
        if usb & USB_RESET != 0 {
            self.bus_reset(function, &mut notice);
        } else if usb & USB_SUSPEND != 0 {
            notice.suspended = true;
        }
        self.ep0(tx & 1 != 0, function, &mut notice);
        notice.sent = tx & !1 != 0;
        notice.received = rx & !1 != 0;
        for n in 1..=ENDPOINTS {
            if self.ins[n].enabled && self.ins[n].slot.is_some_and(|s| !s.iso) {
                self.pump(n);
            }
        }
        notice
    }

    /// The frame number of the last start-of-frame from the host, 0 to
    /// 2047: it counts milliseconds of bus time, at high speed too.
    #[must_use]
    pub fn frame(&self) -> u16 {
        r16(FRAME) & 0x7FF
    }

    /// Takes the device off the bus and frees USB0 for another driver.
    pub fn stop(self) {
        stop();
        TAKEN.store(false, Ordering::Release);
    }

    fn bus_reset<F: Function>(&mut self, function: &mut F, notice: &mut Notice) {
        self.disable_all();
        self.ep0 = Ep0::Idle;
        w8(FADDR, 0);
        function.reset();
        let speed = if r8(POWER) & POWER_HSMODE != 0 {
            Speed::High
        } else {
            Speed::Full
        };
        function.set_speed(speed);
        notice.reset = true;
        notice.connected = Some(speed);
    }

    /// Endpoint 0: clears an aborted transfer, then moves the current one
    /// on by a stage or a packet. `event` is EP0's interrupt flag, which
    /// ends a status stage.
    fn ep0<F: Function>(&mut self, event: bool, function: &mut F, notice: &mut Notice) {
        let csr = indexed(0, || r8(CSR0L));
        if csr & (CSR0_SETUPEND | CSR0_SENTSTALL) != 0 {
            indexed(0, || {
                if csr & CSR0_SENTSTALL != 0 {
                    w8(CSR0L, CSR0_CLEAR_SENTSTALL);
                }
                if csr & CSR0_SETUPEND != 0 {
                    w8(CSR0L, CSR0_SERVICED_SETUPEND);
                }
            });
            self.ep0 = Ep0::Idle;
        }
        let csr = indexed(0, || r8(CSR0L));
        match self.ep0 {
            Ep0::Address(address) => {
                if event {
                    w8(FADDR, address & 0x7F);
                    self.ep0 = Ep0::Idle;
                }
            }
            Ep0::In { .. } if csr & CSR0_TXPKTRDY == 0 => self.ep0_in(),
            Ep0::Out { .. } if csr & CSR0_RXPKTRDY != 0 => self.ep0_out(function),
            Ep0::Idle if csr & CSR0_RXPKTRDY != 0 => self.ep0_setup(function, notice),
            _ => {}
        }
    }

    fn ep0_setup<F: Function>(&mut self, function: &mut F, notice: &mut Notice) {
        let setup = indexed(0, || {
            if r16(COUNT) != 8 {
                return None;
            }
            let mut bytes = [0; 8];
            fifo_read(0, &mut bytes);
            Some(Setup::parse(bytes))
        });
        let Some(setup) = setup else {
            // An OUT data packet nobody waits for: stall it, or EP0 stays
            // stuck on it.
            indexed(0, || w8(CSR0L, CSR0_SERVICED_STALL));
            return;
        };
        // Copy an IN stage's bytes out, so the function is free again.
        let stage = match plan(&setup, function.setup(&setup), EP0_BUFFER, EP0_MAX_PACKET) {
            Stage::In { data, zero_packet } => {
                self.buffer[..data.len()].copy_from_slice(data);
                Ep0::In {
                    len: data.len(),
                    sent: 0,
                    zero_packet,
                }
            }
            Stage::Out(wanted) => Ep0::Out { wanted, got: 0 },
            Stage::Status(effect) => {
                if !self.effect(effect, function, notice) {
                    indexed(0, || w8(CSR0L, CSR0_SERVICED_STALL));
                    return;
                }
                // Serviced + DataEnd: the core answers the status stage.
                indexed(0, || w8(CSR0L, CSR0_SERVICED_DATAEND));
                if let Effect::Address(address) = effect {
                    self.ep0 = Ep0::Address(address);
                }
                return;
            }
            Stage::Stall => {
                indexed(0, || w8(CSR0L, CSR0_SERVICED_STALL));
                return;
            }
        };
        indexed(0, || w8(CSR0L, CSR0_SERVICED));
        self.ep0 = stage;
        self.ep0_in();
    }

    /// Loads the next packet of an IN data stage; the core runs the status
    /// stage after the last (section 6.3).
    fn ep0_in(&mut self) {
        let Ep0::In {
            len,
            sent,
            zero_packet,
        } = self.ep0
        else {
            return;
        };
        // Each data packet in turn; after the data, the zero-length packet
        // if one is due (or the only packet, for no data at all).
        let packet = (len - sent).min(EP0_MAX_PACKET);
        let last = if sent < len {
            sent + packet == len && !zero_packet
        } else {
            true
        };
        indexed(0, || {
            fifo_write(0, &self.buffer[sent..sent + packet]);
            w8(CSR0L, if last { CSR0_TX_DATAEND } else { CSR0_TX });
        });
        self.ep0 = if last {
            Ep0::Idle
        } else {
            Ep0::In {
                len,
                sent: sent + packet,
                zero_packet,
            }
        };
    }

    /// Takes a packet of an OUT data stage; after the last, hands the bytes
    /// to the function and ends the stage with the status it gives.
    fn ep0_out<F: Function>(&mut self, function: &mut F) {
        let Ep0::Out { wanted, got } = self.ep0 else {
            return;
        };
        let count = indexed(0, || usize::from(r16(COUNT)));
        if got + count > wanted {
            indexed(0, || w8(CSR0L, CSR0_SERVICED_STALL));
            self.ep0 = Ep0::Idle;
            return;
        }
        indexed(0, || fifo_read(0, &mut self.buffer[got..got + count]));
        let got = got + count;
        if got < wanted && count == EP0_MAX_PACKET {
            indexed(0, || w8(CSR0L, CSR0_SERVICED));
            self.ep0 = Ep0::Out { wanted, got };
            return;
        }
        let end = match function.out_data(&self.buffer[..got]) {
            Status::Ack => CSR0_SERVICED_DATAEND,
            Status::Stall => CSR0_SERVICED_STALL,
        };
        indexed(0, || w8(CSR0L, end));
        self.ep0 = Ep0::Idle;
    }

    /// Carries out what a request with no data stage asked, before its
    /// status stage; the address waits for the stage to be over. Returns
    /// whether it could.
    fn effect<F: Function>(&mut self, effect: Effect, function: &F, notice: &mut Notice) -> bool {
        match effect {
            Effect::None | Effect::Address(_) => true,
            Effect::Configure(value) => {
                notice.configuration = true;
                self.disable_all();
                if value != 0 {
                    self.fifos = Fifos::new();
                    self.ins = [NO_SIDE; ENDPOINTS + 1];
                    self.outs = [NO_SIDE; ENDPOINTS + 1];
                }
                self.reconcile(function.endpoints())
            }
            Effect::Halt { endpoint, halted } => {
                let n = usize::from(endpoint & 0x7F);
                if n == 0 || n > ENDPOINTS {
                    return n == 0;
                }
                set_halt(n, endpoint & 0x80 != 0, halted);
                true
            }
            Effect::Interface { .. } => {
                notice.interface = true;
                self.reconcile(function.endpoints())
            }
        }
    }

    /// Enables the endpoints in `wanted` that are not, and disables those
    /// that are and are not in it. False if one does not fit.
    fn reconcile(&mut self, wanted: &[EndpointInfo]) -> bool {
        for n in 1..=ENDPOINTS {
            for is_in in [true, false] {
                let listed = wanted
                    .iter()
                    .any(|e| usize::from(e.address & 0x7F) == n && e.is_in() == is_in);
                let side = if is_in { &self.ins[n] } else { &self.outs[n] };
                if side.enabled && !listed {
                    self.disable(n, is_in);
                }
            }
        }
        for info in wanted {
            let n = usize::from(info.address & 0x7F);
            if n == 0 || n > ENDPOINTS {
                return false;
            }
            let is_in = info.is_in();
            let iso = info.kind == TransferKind::Isochronous;
            let side = if is_in {
                &mut self.ins[n]
            } else {
                &mut self.outs[n]
            };
            if side.enabled {
                continue;
            }
            let fits = side
                .slot
                .is_some_and(|s| s.iso == iso && s.max_packet >= info.max_packet);
            if !fits {
                match self.fifos.alloc(info.max_packet, iso) {
                    Some(slot) => side.slot = Some(slot),
                    None => return false,
                }
            }
            let Some(mut slot) = side.slot else {
                return false;
            };
            slot.max_packet = info.max_packet;
            side.slot = Some(slot);
            side.enabled = true;
            if is_in {
                enable_in(n, slot, false);
                let queue = &mut self.queues[n];
                queue.start = 0;
                queue.end = 0;
                queue.loaded = 0;
                queue.open = false;
            } else {
                enable_out(n, slot, false);
                self.stashes[n].start = 0;
                self.stashes[n].end = 0;
            }
        }
        true
    }

    fn disable(&mut self, n: usize, is_in: bool) {
        if is_in {
            self.ins[n].enabled = false;
            disable_in(n);
        } else {
            self.outs[n].enabled = false;
            disable_out(n);
        }
    }

    fn disable_all(&mut self) {
        for n in 1..=ENDPOINTS {
            for is_in in [true, false] {
                self.disable(n, is_in);
            }
        }
    }

    /// The enabled side of the endpoint at `address`, with its number.
    fn side(&self, address: u8) -> Option<(usize, Slot)> {
        let n = usize::from(address & 0x7F);
        if n == 0 || n > ENDPOINTS {
            return None;
        }
        let side = if address & 0x80 != 0 {
            self.ins[n]
        } else {
            self.outs[n]
        };
        side.slot.filter(|_| side.enabled).map(|slot| (n, slot))
    }

    /// Moves bulk IN endpoint `n`'s queue into its FIFO, a packet at a
    /// time while the FIFO is free, ending the transfer with a short or
    /// zero-length packet.
    fn pump(&mut self, n: usize) {
        let Some(slot) = self.ins[n].slot else {
            return;
        };
        let max = usize::from(slot.max_packet);
        let queue = &mut self.queues[n];
        loop {
            let busy = indexed(n, || r8(TXCSRL) & (TX_PKTRDY | TX_FIFONOTEMPTY) != 0);
            if busy {
                return;
            }
            queue.loaded = 0;
            let waiting = queue.end - queue.start;
            if waiting == 0 {
                if queue.open && queue.zero_length_packets {
                    indexed(n, || w8(TXCSRL, TX_KEEP | TX_PKTRDY));
                }
                queue.open = false;
                queue.start = 0;
                queue.end = 0;
                return;
            }
            let packet = waiting.min(max);
            let bytes = &queue.bytes[queue.start..queue.start + packet];
            indexed(n, || {
                fifo_write(n, bytes);
                let stall = r8(TXCSRL) & TX_SENDSTALL;
                w8(TXCSRL, TX_KEEP | stall | TX_PKTRDY);
            });
            queue.start += packet;
            queue.loaded = packet;
            queue.open = packet == max;
        }
    }
}

impl Endpoints for Controller {
    type Error = Infallible;

    fn write(&mut self, address: u8, bytes: &[u8]) -> Result<usize, Failed<usize, Infallible>> {
        let Some((n, slot)) = self.side(address | 0x80) else {
            return Ok(0);
        };
        if slot.iso {
            return Ok(0);
        }
        let queue = &mut self.queues[n];
        if queue.start == queue.end && !queue.open {
            queue.start = 0;
            queue.end = 0;
        } else if queue.start > 0 {
            queue.bytes.copy_within(queue.start..queue.end, 0);
            queue.end -= queue.start;
            queue.start = 0;
        }
        let taken = bytes.len().min(IN_BUFFER - queue.end);
        queue.bytes[queue.end..queue.end + taken].copy_from_slice(&bytes[..taken]);
        queue.end += taken;
        self.pump(n);
        Ok(taken)
    }

    fn read(&mut self, address: u8, bytes: &mut [u8]) -> Result<usize, Failed<usize, Infallible>> {
        let Some((n, slot)) = self.side(address & 0x7F) else {
            return Ok(0);
        };
        if slot.iso {
            return Ok(0);
        }
        let mut total = 0;
        loop {
            let stash = &mut self.stashes[n];
            if stash.start < stash.end {
                let take = (stash.end - stash.start).min(bytes.len() - total);
                bytes[total..total + take]
                    .copy_from_slice(&stash.bytes[stash.start..stash.start + take]);
                stash.start += take;
                total += take;
            }
            if total == bytes.len() {
                return Ok(total);
            }
            // The stash is empty: take the next packet, if one waits.
            let got = indexed(n, || {
                if r8(RXCSRL) & RX_PKTRDY == 0 {
                    return None;
                }
                let len = usize::from(r16(COUNT)).min(stash.bytes.len());
                fifo_read(n, &mut stash.bytes[..len]);
                let stall = r8(RXCSRL) & RX_SENDSTALL;
                w8(RXCSRL, RX_RELEASE | stall);
                Some(len)
            });
            match got {
                Some(len) => {
                    stash.start = 0;
                    stash.end = len;
                }
                None => return Ok(total),
            }
        }
    }

    fn pending(&self, address: u8) -> usize {
        let n = usize::from(address & 0x7F);
        if n == 0 || n > ENDPOINTS {
            return 0;
        }
        let queue = &self.queues[n];
        queue.end - queue.start + queue.loaded
    }

    fn set_zero_length_packets(&mut self, address: u8, on: bool) {
        let n = usize::from(address & 0x7F);
        if n != 0 && n <= ENDPOINTS {
            self.queues[n].zero_length_packets = on;
        }
    }

    fn iso_write(&mut self, address: u8, packet: &[u8]) -> Result<bool, Failed<bool, Infallible>> {
        let Some((n, slot)) = self.side(address | 0x80) else {
            return Ok(false);
        };
        if !slot.iso || packet.len() > usize::from(slot.max_packet) {
            return Ok(false);
        }
        // With double buffering, TxPktRdy clears as soon as the core has a
        // free half to load (section 7.6).
        Ok(indexed(n, || {
            if r8(TXCSRL) & TX_PKTRDY != 0 {
                return false;
            }
            fifo_write(n, packet);
            w8(TXCSRL, TX_KEEP | TX_PKTRDY);
            true
        }))
    }

    fn iso_space(&self, address: u8) -> usize {
        let Some((n, slot)) = self.side(address | 0x80) else {
            return 0;
        };
        if !slot.iso {
            return 0;
        }
        indexed(n, || {
            let csr = r8(TXCSRL);
            if csr & TX_PKTRDY != 0 {
                0
            } else if csr & TX_FIFONOTEMPTY != 0 {
                1
            } else {
                2
            }
        })
    }

    fn iso_read(
        &mut self,
        address: u8,
        bytes: &mut [u8],
    ) -> Result<Option<usize>, Failed<Option<usize>, Infallible>> {
        let Some((n, slot)) = self.side(address & 0x7F) else {
            return Ok(None);
        };
        if !slot.iso {
            return Ok(None);
        }
        Ok(indexed(n, || {
            if r8(RXCSRL) & RX_PKTRDY == 0 {
                return None;
            }
            let len = usize::from(r16(COUNT)).min(bytes.len());
            fifo_read(n, &mut bytes[..len]);
            // Releasing the packet drops what was not read; OverRun has
            // been seen.
            w8(RXCSRL, RX_RELEASE & !RX_OVERRUN);
            Some(len)
        }))
    }
}
