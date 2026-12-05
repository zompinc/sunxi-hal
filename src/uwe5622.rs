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
use crate::{rtc, timer};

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

    timer::delay_us(10_000);
    gpio::write(Port::G, RESET_PIN, true);
    timer::delay_us(200_000);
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
    let digest = crate::sha256::digest_short(&seed);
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
    if payload.is_empty() || payload.len() > MAX_PAYLOAD {
        return Err(sdio::Error::BadLength);
    }
    // Header, payload padded to a word, end-of-frame, then zeros to whole
    // blocks: at most 4 + 1676 + 4 bytes, so three blocks.
    let mut frame = [0u8; 3 * BLOCK_SIZE as usize];
    let len = u32::try_from(payload.len()).map_err(|_| sdio::Error::BadLength)?;
    let header = (u32::from(channel & 0xF) << 24) | (len << 7);
    frame[..4].copy_from_slice(&header.to_le_bytes());
    frame[4..4 + payload.len()].copy_from_slice(payload);
    let end = 4 + payload.len().next_multiple_of(4);
    frame[end..end + 4].copy_from_slice(&END_OF_FRAME.to_le_bytes());
    let total = (end + 4).next_multiple_of(usize::from(BLOCK_SIZE));
    card.write(1, FIFO, Addressing::Fixed, &frame[..total])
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
