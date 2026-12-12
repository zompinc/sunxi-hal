//! The Unisoc UWE5622 Wi-Fi and Bluetooth module (sold as AW859A) on the
//! Orange Pi Zero 2W: power-up, and access to the chip's memory over SDIO.
//!
//! The chip has no public documentation. What is here follows a protocol
//! description written from Unisoc's GPL Linux driver (see the feasibility
//! report); none of the driver's code is used. Function 1 carries all data,
//! with a block size of 840 bytes. Chip memory is reached through a "direct
//! window": a 32-bit chip address in function 0 registers `0x15c`-`0x15f`
//! (least significant byte first), then a CMD53 to function 1 address
//! `0x0f` reads or writes from there.

use crate::gpio::{self, Port, Pull, function};
use crate::sdio::{self, Addressing, Sdio};
use crate::{ccu, rtc, timer};
use sha2::{Digest as _, Sha256};

/// Function 1's block size.
pub const BLOCK_SIZE: u16 = 840;
/// The chip ID register; a UWE5622 reads `0x2355_B00x`.
pub const CHIP_ID: u32 = 0x4083_C208;

/// Function 0 registers that hold the window's chip address.
const WINDOW_ADDR: u32 = 0x15C;
/// The function 1 address through which CMD53 reaches the window.
const WINDOW_PORT: u32 = 0x0F;
/// The longest byte-mode CMD53.
const BYTE_MODE_MAX: usize = 512;
/// The most blocks one transfer sends: just under 32 KiB.
const MAX_BLOCKS: usize = 39;

/// The module's reset (`WL_REG_ON`), active low.
const RESET_PIN: u8 = 18;
/// The 32 kHz clock to the module.
const CLOCK_PIN: u8 = 10;

/// Routes the SDIO pins (PG0 to PG5, 1.8 V) and powers the module up as
/// Linux's `mmc-pwrseq-simple` does on this board: reset held while the
/// 32 kHz clock starts, then released, then 200 ms for the module to wake.
pub fn power_up() {
    power_on();
    timer::delay_us(10_000);
    gpio::write(Port::G, RESET_PIN, true);
    timer::delay_us(200_000);
}

/// [`power_up`] up to the start of the 32 kHz clock, with reset still
/// held: [`Boot`] does the waits.
fn power_on() {
    gpio::set_function(Port::G, RESET_PIN, function::OUTPUT);
    gpio::write(Port::G, RESET_PIN, false);
    gpio::set_1v8(Port::G);
    for pin in 0..=5 {
        gpio::set_function(Port::G, pin, function::PG_MMC1);
        gpio::set_drive(Port::G, pin, 2);
        gpio::set_pull(Port::G, pin, Pull::Up);
    }
    rtc::enable_32k_output();
    gpio::set_function(Port::G, CLOCK_PIN, function::PG_X32KFOUT);
}

/// Reads `buf.len()` bytes of chip memory from `addr`.
///
/// # Errors
///
/// If a transfer fails.
pub fn read(
    card: &mut Sdio,
    addr: u32,
    addressing: Addressing,
    buf: &mut [u8],
) -> Result<(), sdio::Error> {
    let mut done = 0;
    while done < buf.len() {
        let len = piece(buf.len() - done);
        set_window(card, addr + offset(done))?;
        card.read(1, WINDOW_PORT, addressing, &mut buf[done..done + len])?;
        done += len;
    }
    Ok(())
}

/// Writes `data` to chip memory at `addr`.
///
/// # Errors
///
/// If a transfer fails.
pub fn write(
    card: &mut Sdio,
    addr: u32,
    addressing: Addressing,
    data: &[u8],
) -> Result<(), sdio::Error> {
    let mut done = 0;
    while done < data.len() {
        let len = piece(data.len() - done);
        set_window(card, addr + offset(done))?;
        card.write(1, WINDOW_PORT, addressing, &data[done..done + len])?;
        done += len;
    }
    Ok(())
}

/// Reads a 32-bit word of chip memory.
///
/// # Errors
///
/// If a transfer fails.
pub fn read_word(card: &mut Sdio, addr: u32) -> Result<u32, sdio::Error> {
    let mut word = [0u8; 4];
    read(card, addr, Addressing::Incrementing, &mut word)?;
    Ok(u32::from_le_bytes(word))
}

/// Writes a 32-bit word of chip memory.
///
/// # Errors
///
/// If a transfer fails.
pub fn write_word(card: &mut Sdio, addr: u32, value: u32) -> Result<(), sdio::Error> {
    write(card, addr, Addressing::Incrementing, &value.to_le_bytes())
}

fn set_window(card: &mut Sdio, addr: u32) -> Result<(), sdio::Error> {
    for (i, byte) in (0u32..).zip(addr.to_le_bytes()) {
        card.write_byte(0, WINDOW_ADDR + i, byte)?;
    }
    Ok(())
}

/// How much of `remaining` bytes one CMD53 takes: whole blocks if there is
/// at least one, else a byte-mode transfer.
fn piece(remaining: usize) -> usize {
    let block = usize::from(BLOCK_SIZE);
    if remaining >= block {
        (remaining / block).min(MAX_BLOCKS) * block
    } else {
        remaining.min(BYTE_MODE_MAX)
    }
}

fn offset(done: usize) -> u32 {
    u32::try_from(done).expect("chip memory is under 4 GiB")
}

// The boot handshake (docs/uwe5622-protocol.md, section 3).

/// The 80-byte sync block through which host and firmware hand over.
pub const SYNC: u32 = 0x405E_73B0;
/// Bytes in the sync block.
pub const SYNC_LEN: usize = 80;
/// Where the host writes the SDIO config word, from [`SYNC`].
const SYNC_CONFIG: u32 = 0x1C;
/// Where the bind-verify challenge and answer sit, from [`SYNC`].
const SYNC_VERIFY: usize = 0x40;

/// Handshake states in the sync block's first word.
pub mod state {
    /// The firmware waits for the config word.
    pub const CONFIG_WAITING: u32 = 0xF0F0_F0F1;
    /// The host has written the config word.
    pub const CONFIG_WRITTEN: u32 = 0xF0F0_F0F2;
    /// The firmware asks for a bind-verify answer.
    pub const VERIFY_WAITING: u32 = 0xF0F0_F0F6;
    /// The host has written the answer.
    pub const VERIFY_WRITTEN: u32 = 0xF0F0_F0F7;
    /// The firmware is ready for packets.
    pub const READY: u32 = 0xF0F0_F0FF;
}

/// The SDIO config word for a polling host: config applied, packed
/// receive, 840-byte blocks, in-band interrupt type, wake-host pins off,
/// 20 ms wake pulse.
pub const CONFIG_POLLED: u32 = 0x0008_0811;

/// Reads the 80-byte sync block; its first word is the state.
///
/// # Errors
///
/// If a transfer fails.
pub fn read_sync(card: &mut Sdio) -> Result<[u8; SYNC_LEN], sdio::Error> {
    let mut block = [0u8; SYNC_LEN];
    read(card, SYNC, Addressing::Incrementing, &mut block)?;
    Ok(block)
}

/// Answers [`state::CONFIG_WAITING`]: the config word, then the state.
///
/// # Errors
///
/// If a transfer fails.
pub fn write_config(card: &mut Sdio, config: u32) -> Result<(), sdio::Error> {
    write_word(card, SYNC + SYNC_CONFIG, config)?;
    write_word(card, SYNC, state::CONFIG_WRITTEN)
}

/// Answers [`state::VERIFY_WAITING`], given the sync block that showed it.
///
/// # Errors
///
/// If a transfer fails.
pub fn answer_verify(card: &mut Sdio, sync: &[u8; SYNC_LEN]) -> Result<(), sdio::Error> {
    let mut challenge = [0u8; 16];
    challenge.copy_from_slice(&sync[SYNC_VERIFY..SYNC_VERIFY + 16]);
    let answer = verify_answer(&challenge);
    write(
        card,
        SYNC + offset(SYNC_VERIFY),
        Addressing::Incrementing,
        &answer,
    )?;
    write_word(card, SYNC, state::VERIFY_WRITTEN)
}

fn maj(a: u8, b: u8, c: u8) -> u8 {
    (a & b) ^ (a & c) ^ (b & c)
}

fn ch(a: u8, b: u8, c: u8) -> u8 {
    (a & b) ^ (!a & c)
}

/// 36 bytes from 4: each quarter of the seed's SHA-256 digest, followed by
/// that seed byte.
fn expand(seed: [u8; 4]) -> [u8; 36] {
    let digest = Sha256::digest(seed);
    let mut out = [0u8; 36];
    for j in 0..4 {
        out[9 * j..9 * j + 8].copy_from_slice(&digest[8 * j..8 * j + 8]);
        out[9 * j + 8] = seed[j];
    }
    out
}

/// The bind-verify answer to a 16-byte challenge (protocol section 3.4.1).
#[must_use]
pub fn verify_answer(c: &[u8; 16]) -> [u8; 16] {
    let s1: [u8; 4] =
        core::array::from_fn(|j| maj(c[3 * j], c[3 * j + 1], c[3 * j + 2]) ^ c[12 + j]);
    let e1 = expand(s1);
    let t: [u8; 12] = core::array::from_fn(|i| maj(e1[3 * i], e1[3 * i + 1], e1[3 * i + 2]));
    let s2: [u8; 4] = core::array::from_fn(|j| ch(t[3 * j], t[3 * j + 1], t[3 * j + 2]));
    let e2 = expand(s2);
    let mut r = [0u8; 16];
    for i in 0..12 {
        r[i] = ch(e2[3 * i], e2[3 * i + 1], e2[3 * i + 2]);
    }
    for j in 0..4 {
        r[12 + j] = maj(r[3 * j], r[3 * j + 1], r[3 * j + 2]) ^ s2[j];
    }
    r
}

// Packets through the FIFO (protocol section 4), with packed receive.

/// The function 1 address of the packet FIFO.
const FIFO: u32 = 0x20;
/// A header with only end-of-frame set: no more packets in the transfer.
const END_OF_FRAME: u32 = 1 << 23;
/// The most payload bytes one packet carries.
pub const MAX_PAYLOAD: usize = 1676;
/// The first receive read, and the read after one that left nothing
/// pending: two blocks.
pub const RX_FIRST: usize = 2 * BLOCK_SIZE as usize;

/// The transmit channel for AT commands.
pub const CHANNEL_AT: u8 = 0;
/// The receive channel for AT replies.
pub const CHANNEL_AT_REPLY: u8 = 13;

/// Sends one packet on transmit channel `channel`.
///
/// # Errors
///
/// If the transfer fails, or [`sdio::Error::BadLength`] for an empty or
/// oversized payload.
pub fn send(card: &mut Sdio, channel: u8, payload: &[u8]) -> Result<(), sdio::Error> {
    // Header, payload padded to a word, end-of-frame, then zeros to whole
    // blocks: at most 4 + 1676 + 4 bytes, so three blocks.
    let mut batch = TxBatch::<{ 3 * BLOCK_SIZE as usize }>::new();
    if !batch.push(channel, payload)? {
        return Err(sdio::Error::BadLength);
    }
    batch.send(card)
}

/// Packets gathered for one FIFO write (protocol section 4.2): each one's
/// header, payload and pad to a word, then end-of-frame and zeros to whole
/// blocks. `N`, the buffer, is whole blocks.
pub struct TxBatch<const N: usize> {
    buf: [u8; N],
    /// Bytes of packets so far.
    bytes: usize,
    count: usize,
}

impl<const N: usize> TxBatch<N> {
    /// The most packets one write may carry.
    pub const MAX_PACKETS: usize = 100;

    /// An empty batch.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            buf: [0; N],
            bytes: 0,
            count: 0,
        }
    }

    /// The packets gathered.
    #[must_use]
    pub fn len(&self) -> usize {
        self.count
    }

    /// Whether no packet is gathered.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    /// Whether a packet of `len` payload bytes would still fit.
    #[must_use]
    pub fn fits(&self, len: usize) -> bool {
        let end = self.bytes + 4 + len.next_multiple_of(4);
        self.count < Self::MAX_PACKETS && (end + 4).next_multiple_of(usize::from(BLOCK_SIZE)) <= N
    }

    /// Adds a packet on transmit channel `channel`; false, adding nothing,
    /// if it does not fit.
    ///
    /// # Errors
    ///
    /// [`sdio::Error::BadLength`] for an empty or oversized payload.
    pub fn push(&mut self, channel: u8, payload: &[u8]) -> Result<bool, sdio::Error> {
        if payload.is_empty() || payload.len() > MAX_PAYLOAD {
            return Err(sdio::Error::BadLength);
        }
        if !self.fits(payload.len()) {
            return Ok(false);
        }
        let len = u32::try_from(payload.len()).map_err(|_| sdio::Error::BadLength)?;
        let header = (u32::from(channel & 0xF) << 24) | (len << 7);
        let at = self.bytes;
        self.buf[at..at + 4].copy_from_slice(&header.to_le_bytes());
        self.buf[at + 4..at + 4 + payload.len()].copy_from_slice(payload);
        let end = at + 4 + payload.len().next_multiple_of(4);
        self.buf[at + 4 + payload.len()..end].fill(0);
        self.bytes = end;
        self.count += 1;
        Ok(true)
    }

    /// Writes the packets gathered, if any, in one transfer and empties
    /// the batch, whether or not the write succeeds.
    ///
    /// # Errors
    ///
    /// If the transfer fails.
    pub fn send(&mut self, card: &mut Sdio) -> Result<(), sdio::Error> {
        if self.count == 0 {
            return Ok(());
        }
        let end = self.bytes;
        self.buf[end..end + 4].copy_from_slice(&END_OF_FRAME.to_le_bytes());
        let total = (end + 4).next_multiple_of(usize::from(BLOCK_SIZE));
        self.buf[end + 4..total].fill(0);
        self.bytes = 0;
        self.count = 0;
        card.write(1, FIFO, Addressing::Fixed, &self.buf[..total])
    }
}

impl<const N: usize> Default for TxBatch<N> {
    fn default() -> Self {
        Self::new()
    }
}

/// What a receive read's last 8 bytes report.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Trailer {
    /// Payload bytes the read holds.
    pub valid: u32,
    /// Bytes still waiting in the chip; 0 if none.
    pub pending: u32,
}

impl Trailer {
    /// How long the next read should be: [`RX_FIRST`] if nothing is
    /// pending, else the pending bytes plus the headroom Linux allows, in
    /// whole blocks.
    #[must_use]
    pub fn next_read(&self) -> usize {
        if self.pending == 0 {
            return RX_FIRST;
        }
        let pending = self.pending as usize;
        (pending + 8 * (pending / 1024 + 1) + 64).next_multiple_of(usize::from(BLOCK_SIZE))
    }
}

/// Reads `buf.len()` bytes (whole blocks) from the FIFO and returns their
/// trailer. [`packets`] parses what came.
///
/// # Errors
///
/// If the transfer fails, or [`sdio::Error::BadLength`] if `buf` is not
/// whole blocks.
pub fn receive(card: &mut Sdio, buf: &mut [u8]) -> Result<Trailer, sdio::Error> {
    if buf.is_empty() || !buf.len().is_multiple_of(usize::from(BLOCK_SIZE)) {
        return Err(sdio::Error::BadLength);
    }
    let mut done = 0;
    while done < buf.len() {
        let len = (buf.len() - done).min(MAX_BLOCKS * usize::from(BLOCK_SIZE));
        card.read(1, FIFO, Addressing::Fixed, &mut buf[done..done + len])?;
        done += len;
    }
    Ok(Trailer {
        valid: le_word(buf, buf.len() - 8),
        pending: le_word(buf, buf.len() - 4),
    })
}

fn le_word(buf: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(buf[at..at + 4].try_into().expect("4 bytes"))
}

/// A packet from a receive read.
#[derive(Clone, Copy, Debug)]
pub struct Packet<'a> {
    /// The receive channel: the header's subtype plus 12.
    pub channel: u8,
    /// The payload, without any checksum bytes.
    pub payload: &'a [u8],
}

/// The packets in a packed receive read, up to end-of-frame, the trailer's
/// valid length, or the first header that makes no sense.
pub fn packets(buf: &[u8], trailer: Trailer) -> impl Iterator<Item = Packet<'_>> {
    let body = &buf[..buf.len().saturating_sub(8)];
    let mut at = 0;
    let mut seen = 0usize;
    core::iter::from_fn(move || {
        loop {
            if seen >= trailer.valid as usize || at + 4 > body.len() {
                return None;
            }
            let header = le_word(body, at);
            if header & END_OF_FRAME != 0 {
                return None;
            }
            let len = ((header >> 7) & 0xFFFF) as usize;
            let stored = len + if header & (1 << 6) != 0 { 2 } else { 0 };
            if len == 0 || len > MAX_PAYLOAD || at + 4 + stored > body.len() {
                return None;
            }
            let start = at + 4;
            at = start + stored.next_multiple_of(4);
            seen += len;
            if header >> 28 == 0xF {
                continue;
            }
            return Some(Packet {
                channel: ((header >> 24) & 0xF) as u8 + 12,
                payload: &body[start..start + len],
            });
        }
    })
}

// The whole bring-up, and polling for packets.

/// Where the firmware image goes in the chip.
pub const LOAD_ADDR: u32 = 0x4050_0000;
/// Bit 0 holds the chip's CPU in reset.
const CPU_RESET: u32 = 0x4008_8288;
/// The CCCR's interrupt enable and interrupt pending registers.
const CCCR_INT_ENABLE: u32 = 0x04;
const CCCR_INT_PENDING: u32 = 0x05;
/// The SDIO clock once the card is up: SDIO's default speed, at most
/// 25 MHz (12 MHz without `PLL_PERI0`).
const CLOCK_HZ: u32 = 25_000_000;

/// Why [`boot`] failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BootError {
    /// An SDIO transfer failed.
    Sdio(sdio::Error),
    /// The chip ID is not a UWE5622's.
    WrongChip(u32),
    /// The firmware did not reach ready within 3 s; the last state seen.
    NotReady(u32),
}

impl From<sdio::Error> for BootError {
    fn from(e: sdio::Error) -> Self {
        Self::Sdio(e)
    }
}

impl From<crate::mmc::Error> for BootError {
    fn from(e: crate::mmc::Error) -> Self {
        Self::Sdio(e.into())
    }
}

/// Powers the module up, loads `firmware` (`wcnmodem.bin`), starts it and
/// runs the handshake until the firmware is ready for packets. Calls `tick`
/// now and then, to feed a watchdog. Takes about 1.2 s, most of it the
/// firmware write. [`Boot`] does the same in steps, for async code.
///
/// # Errors
///
/// See [`BootError`].
pub fn boot(firmware: &[u8], mut tick: impl FnMut()) -> Result<Sdio, BootError> {
    let mut boot = Boot::new(firmware);
    loop {
        match boot.step()? {
            BootStep::Ready(card) => return Ok(card),
            BootStep::Wait(us) => timer::delay_us(u64::from(us)),
            BootStep::Next => {}
        }
        tick();
    }
}

/// What a [`Boot::step`] left to do.
pub enum BootStep {
    /// More to do: call [`Boot::step`] again.
    Next,
    /// Call [`Boot::step`] again after this many microseconds.
    Wait(u32),
    /// The firmware is ready; the card goes to the Wi-Fi and Bluetooth
    /// drivers.
    Ready(Sdio),
}

/// [`boot`] in steps, none longer than one 32 KiB SDIO write (a few ms),
/// so an async task can yield or sleep between them.
pub struct Boot<'f> {
    firmware: &'f [u8],
    phase: Phase,
    card: Option<Sdio>,
}

enum Phase {
    /// Reset held, the 32 kHz clock running.
    PowerOn,
    /// Still in reset, the clock running.
    Clocked,
    /// Reset released 200 ms ago: the module is awake.
    Awake,
    /// The firmware written up to this chunk.
    Loading(usize),
    /// The chip's CPU runs; waiting for the firmware since this time.
    Starting { since: u64, last: u32 },
}

/// The firmware goes over in chunks of this size.
const CHUNK: usize = 32 * 1024;

impl<'f> Boot<'f> {
    /// Starts a boot with `firmware` (`wcnmodem.bin`). Nothing happens
    /// before the first [`step`](Self::step).
    #[must_use]
    pub fn new(firmware: &'f [u8]) -> Self {
        Self {
            firmware,
            phase: Phase::PowerOn,
            card: None,
        }
    }

    /// Does the next piece of the boot.
    ///
    /// # Errors
    ///
    /// See [`BootError`]; the boot is over then.
    ///
    /// # Panics
    ///
    /// If called again after it returned the card.
    pub fn step(&mut self) -> Result<BootStep, BootError> {
        use crate::ccu::MmcSource;
        use crate::mmc::Mmc;

        match self.phase {
            Phase::PowerOn => {
                power_on();
                self.phase = Phase::Clocked;
                // Reset held while the 32 kHz clock starts.
                Ok(BootStep::Wait(10_000))
            }
            Phase::Clocked => {
                gpio::write(Port::G, RESET_PIN, true);
                self.phase = Phase::Awake;
                Ok(BootStep::Wait(200_000))
            }
            Phase::Awake => {
                let mut mmc = Mmc::new(1);
                mmc.set_clock(MmcSource::Osc24M, 400_000)?;
                let mut card = Sdio::init(mmc)?;
                card.set_4bit()?;
                // The card clock is half the module clock, so the 24 MHz
                // oscillator gives at most 12 MHz; 25 MHz needs PLL_PERI0,
                // which runs once U-Boot's SPL has set it up.
                let source = if ccu::pll_peri0_ready() {
                    MmcSource::PllPeri0x2
                } else {
                    MmcSource::Osc24M
                };
                card.mmc().set_clock(source, CLOCK_HZ)?;
                card.enable_function(1)?;
                card.set_block_size(1, BLOCK_SIZE)?;
                let id = read_word(&mut card, CHIP_ID)?;
                if id & !0xF != 0x2355_B000 {
                    return Err(BootError::WrongChip(id));
                }
                self.card = Some(card);
                self.phase = Phase::Loading(0);
                Ok(BootStep::Next)
            }
            Phase::Loading(i) => {
                let card = self.card.as_mut().expect("card set up");
                if let Some(chunk) = self.firmware.chunks(CHUNK).nth(i) {
                    write(
                        card,
                        LOAD_ADDR + offset(i * CHUNK),
                        Addressing::Incrementing,
                        chunk,
                    )?;
                    self.phase = Phase::Loading(i + 1);
                } else {
                    let reset = read_word(card, CPU_RESET)?;
                    write_word(card, CPU_RESET, reset & !1)?;
                    self.phase = Phase::Starting {
                        since: timer::now_us(),
                        last: 0,
                    };
                }
                Ok(BootStep::Next)
            }
            Phase::Starting { since, last } => {
                if timer::now_us() - since >= 3_000_000 {
                    return Err(BootError::NotReady(last));
                }
                let card = self.card.as_mut().expect("card set up");
                let sync = read_sync(card)?;
                let state = u32::from_le_bytes([sync[0], sync[1], sync[2], sync[3]]);
                self.phase = Phase::Starting { since, last: state };
                match state {
                    state::CONFIG_WAITING => write_config(card, CONFIG_POLLED)?,
                    state::VERIFY_WAITING => answer_verify(card, &sync)?,
                    state::READY => {
                        // The card flags waiting packets in CCCR 0x05 once
                        // its function 1 interrupt is enabled; the host polls
                        // that.
                        card.write_byte(0, CCCR_INT_ENABLE, 0b11)?;
                        return Ok(BootStep::Ready(self.card.take().expect("card set up")));
                    }
                    _ => return Ok(BootStep::Wait(20_000)),
                }
                Ok(BootStep::Next)
            }
        }
    }
}

/// Receives every packet the chip has waiting, if it flags any, and hands
/// each to `on_packet`. `buf` must hold at least [`RX_FIRST`] bytes; a
/// larger one takes more per read. Returns the number of packets.
///
/// # Errors
///
/// If a transfer fails.
pub fn poll(
    card: &mut Sdio,
    buf: &mut [u8],
    on_packet: impl FnMut(Packet<'_>),
) -> Result<usize, sdio::Error> {
    if card.read_byte(0, CCCR_INT_PENDING)? & 0b10 == 0 {
        return Ok(0);
    }
    drain(card, buf, on_packet)
}

/// Like [`poll`], but reads the FIFO without first checking that the chip
/// flags data, as Linux's polling mode does (docs/uwe5622-protocol.md
/// section 4.3). A read that finds nothing yields no packets.
///
/// # Errors
///
/// If a transfer fails.
pub fn drain(
    card: &mut Sdio,
    buf: &mut [u8],
    mut on_packet: impl FnMut(Packet<'_>),
) -> Result<usize, sdio::Error> {
    let whole = buf.len() / usize::from(BLOCK_SIZE) * usize::from(BLOCK_SIZE);
    let mut size = RX_FIRST;
    let mut count = 0;
    loop {
        let read = size.min(whole);
        let trailer = receive(card, &mut buf[..read])?;
        for packet in packets(&buf[..read], trailer) {
            on_packet(packet);
            count += 1;
        }
        if trailer.pending == 0 {
            return Ok(count);
        }
        size = trailer.next_read();
    }
}

/// Why [`at`] failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AtError {
    /// An SDIO transfer failed.
    Sdio(sdio::Error),
    /// The command is longer than a packet allows.
    TooLong,
    /// No reply within 3 s.
    NoReply,
}

impl From<sdio::Error> for AtError {
    fn from(e: sdio::Error) -> Self {
        Self::Sdio(e)
    }
}

/// Sends AT command `command` (without a line ending) and waits up to 3 s
/// for the reply, which it copies into `reply` (cut at its first NUL) and
/// returns. Packets on other channels that arrive meanwhile go to
/// `on_other`. `buf` is as for [`poll`].
///
/// # Errors
///
/// See [`AtError`].
pub fn at<'r>(
    card: &mut Sdio,
    command: &str,
    buf: &mut [u8],
    reply: &'r mut [u8],
    mut on_other: impl FnMut(Packet<'_>),
) -> Result<&'r [u8], AtError> {
    // The text, CR LF and a NUL, as Linux sends it.
    let mut payload = [0u8; 128];
    let len = command.len() + 3;
    if len > payload.len() {
        return Err(AtError::TooLong);
    }
    payload[..command.len()].copy_from_slice(command.as_bytes());
    payload[command.len()..command.len() + 2].copy_from_slice(b"\r\n");
    send(card, CHANNEL_AT, &payload[..len])?;

    let start = timer::now_us();
    let mut got = None;
    while timer::now_us() - start < 3_000_000 {
        poll(card, buf, |packet| {
            if packet.channel == CHANNEL_AT_REPLY && got.is_none() {
                let text = packet.payload.split(|&b| b == 0).next().unwrap_or_default();
                let n = text.len().min(reply.len());
                reply[..n].copy_from_slice(&text[..n]);
                got = Some(n);
            } else {
                on_other(packet);
            }
        })?;
        if let Some(n) = got {
            return Ok(&reply[..n]);
        }
        timer::delay_us(2_000);
    }
    Err(AtError::NoReply)
}
