//! Wi-Fi on the UWE5622: commands, replies and events over the chip's
//! packet FIFO, as docs/uwe5622-protocol.md section 11 describes.
//!
//! The Wi-Fi side lives in the same firmware as Bluetooth, so it is up once
//! [`uwe5622::boot`] returns. Commands go out on channel 8, each with a
//! 12-byte header, and wait for a reply on channel 22 matched by ID and the
//! millisecond time the host stamped on it. Events arrive on the same
//! channel at any time.

use crate::sdio::{self, Sdio};
use crate::{timer, uwe5622, wifi_ini};

/// The transmit channel for commands.
const CHANNEL_COMMAND: u8 = 8;
/// The receive channels: replies and events, packet log, data.
const CHANNEL_EVENT: u8 = 22;
const CHANNEL_LOG: u8 = 23;
const CHANNEL_DATA: u8 = 24;

/// Bytes in the header of every command, reply and event.
pub const HEADER_LEN: usize = 12;
/// The longest command message, header included.
pub const MAX_COMMAND: usize = 1596;
/// How long a command waits for its reply.
const REPLY_TIMEOUT_US: u64 = 3_000_000;
/// The receive buffer: a few blocks, enough for a full data message.
const RX_BUF: usize = 8 * uwe5622::BLOCK_SIZE as usize;
/// The gap between polls of an idle chip (see the Bluetooth note in
/// docs/uwe5622-protocol.md section 9).
const POLL_GAP_US: u64 = 1_000;

/// Message types, in bits 2:0 of the common byte.
pub mod kind {
    /// A command, or its reply.
    pub const COMMAND: u8 = 0;
    /// An event.
    pub const EVENT: u8 = 1;
    /// Received data with an RX descriptor.
    pub const RX_DATA: u8 = 3;
}

/// Command IDs the AP path uses.
pub mod command {
    /// Firmware and chip information.
    pub const GET_INFO: u8 = 1;
    /// The regulatory domain.
    pub const SET_REGDOM: u8 = 2;
    /// Creates an interface.
    pub const OPEN: u8 = 3;
    /// Removes an interface.
    pub const CLOSE: u8 = 4;
    /// Exchanges message version tables.
    pub const SYNC_VERSION: u8 = 9;
    /// Adds, deletes or selects a key.
    pub const KEY: u8 = 14;
    /// Starts an AP from a beacon template.
    pub const START_AP: u8 = 17;
    /// Removes a station.
    pub const DEL_STATION: u8 = 18;
    /// Extra elements for given frames.
    pub const SET_IE: u8 = 25;
    /// Answers a Block Ack event.
    pub const BA: u8 = 68;
    /// Sends a special data frame (EAPOL, ARP, DHCP).
    pub const TX_DATA: u8 = 72;
    /// Sends one section of the calibration `.ini`.
    pub const DOWNLOAD_INI: u8 = 76;
}

/// Event IDs the AP path uses.
pub mod event {
    /// A station associated or left.
    pub const NEW_STATION: u8 = 0xA0;
    /// TX data credits.
    pub const SDIO_FLOWCON: u8 = 0xB3;
    /// A Block Ack request or teardown.
    pub const BA: u8 = 0xF3;
    /// A station's table index was added, updated or deleted.
    pub const STA_LUT_INDEX: u8 = 0xF5;
    /// The firmware asks the host to recover it.
    pub const HANG_RECOVERY: u8 = 0xF6;
}

/// Interface modes for [`Wifi::open`].
pub mod mode {
    /// Access point.
    pub const AP: u8 = 2;
}

/// Why a Wi-Fi operation failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// An SDIO transfer failed.
    Sdio(sdio::Error),
    /// The command is longer than a message allows.
    TooLong,
    /// No reply to command `.0` within 3 s.
    NoReply(u8),
    /// The reply to command `.0` has status `.1`, which means it failed.
    Status(u8, i8),
    /// The reply to command `.0` is shorter than expected.
    Short(u8),
}

impl From<sdio::Error> for Error {
    fn from(e: sdio::Error) -> Self {
        Self::Sdio(e)
    }
}

/// A message from the chip on one of the Wi-Fi receive channels.
#[derive(Clone, Copy, Debug)]
pub struct Message<'a> {
    /// The receive channel.
    pub channel: u8,
    /// Bits 2:0 of the common byte (see [`kind`]).
    pub kind: u8,
    /// The interface context, bits 7:5 of the common byte.
    pub ctx: u8,
    /// The command or event ID (byte 1); meaningful for commands and
    /// events only.
    pub id: u8,
    /// The whole message, header included.
    pub bytes: &'a [u8],
}

impl Message<'_> {
    /// An event's payload: the bytes after the header.
    #[must_use]
    pub fn payload(&self) -> &[u8] {
        self.bytes.get(HEADER_LEN..).unwrap_or_default()
    }
}

/// What `GET_INFO` reports that the AP path needs.
#[derive(Clone, Copy, Debug, Default)]
pub struct Info {
    /// Chip model.
    pub chip_model: u32,
    /// Chip version.
    pub chip_version: u32,
    /// Firmware version.
    pub fw_version: u32,
    /// Supported standards; bit 0 is 802.11d.
    pub fw_std: u32,
    /// Capabilities; bit 3 is AP SME.
    pub fw_capa: u32,
    /// The most stations an AP takes.
    pub max_ap_assoc_sta: u8,
    /// HT Capabilities Info.
    pub ht_cap_info: u16,
    /// A-MPDU parameters.
    pub ampdu_para: u16,
    /// Supported MCS set.
    pub ht_mcs_set: [u8; 16],
    /// The chip's MAC address.
    pub mac: [u8; 6],
    /// 0 if TX data needs credits.
    pub credit_capa: u8,
}

impl Info {
    /// True if the firmware handles authentication and association itself.
    #[must_use]
    pub fn ap_sme(&self) -> bool {
        self.fw_capa & (1 << 3) != 0
    }
}

/// The Wi-Fi side of a booted UWE5622.
pub struct Wifi {
    card: Sdio,
    rx: [u8; RX_BUF],
    /// The last command's millisecond stamp, kept rising so each reply
    /// matches exactly one command.
    last_stamp: u32,
    last_status: i8,
}

impl Wifi {
    /// Takes the card [`uwe5622::boot`] returned.
    #[must_use]
    pub fn new(card: Sdio) -> Self {
        Self {
            card,
            rx: [0; RX_BUF],
            last_stamp: 0,
            last_status: 0,
        }
    }

    /// The status byte of the last command's reply: 0 for success; see
    /// docs/uwe5622-protocol.md section 11.2.3 for the others.
    #[must_use]
    pub fn last_status(&self) -> i8 {
        self.last_status
    }

    /// The card, for AT commands and Bluetooth meanwhile.
    pub fn card(&mut self) -> &mut Sdio {
        &mut self.card
    }

    /// Hands each message on a Wi-Fi receive channel to `on_message`;
    /// packets on other channels go to `on_other`.
    ///
    /// # Errors
    ///
    /// If a transfer fails.
    pub fn poll(
        &mut self,
        mut on_message: impl FnMut(Message<'_>),
        mut on_other: impl FnMut(uwe5622::Packet<'_>),
    ) -> Result<(), Error> {
        uwe5622::poll(&mut self.card, &mut self.rx, |packet| {
            match message(packet) {
                Some(m) => on_message(m),
                None => on_other(packet),
            }
        })?;
        Ok(())
    }

    /// Sends command `id` for interface `ctx` with `payload` and waits up
    /// to 3 s for its reply, whose payload it copies into `reply` and
    /// returns with the reply's ctx. Other messages meanwhile go to
    /// `on_other`. Like Linux, it takes any reply as success; its status is
    /// in [`Wifi::last_status`].
    ///
    /// # Errors
    ///
    /// [`Error::NoReply`] if no reply came, [`Error::TooLong`], or a
    /// transfer failure.
    pub fn command<'r>(
        &mut self,
        ctx: u8,
        id: u8,
        payload: &[u8],
        reply: &'r mut [u8],
        mut on_other: impl FnMut(Message<'_>),
    ) -> Result<(u8, &'r [u8]), Error> {
        let len = HEADER_LEN + payload.len();
        if len > MAX_COMMAND {
            return Err(Error::TooLong);
        }
        let stamp = self.stamp();
        let mut out = [0u8; MAX_COMMAND];
        // Type 0 (command), resume 0, rsp 1 (a reply is wanted), ctx.
        out[0] = (ctx << 5) | (1 << 4) | kind::COMMAND;
        out[1] = id;
        out[2..4].copy_from_slice(
            &u16::try_from(len)
                .map_err(|_| Error::TooLong)?
                .to_le_bytes(),
        );
        out[4..8].copy_from_slice(&stamp.to_le_bytes());
        out[HEADER_LEN..len].copy_from_slice(payload);
        uwe5622::send(&mut self.card, CHANNEL_COMMAND, &out[..len])?;

        let start = timer::now_us();
        let mut got: Option<(u8, i8, usize)> = None;
        while timer::now_us() - start < REPLY_TIMEOUT_US {
            uwe5622::poll(&mut self.card, &mut self.rx, |packet| {
                let Some(m) = message(packet) else {
                    return;
                };
                let matches = m.kind == kind::COMMAND
                    && m.id == id
                    && m.bytes.len() >= HEADER_LEN
                    && m.bytes[4..8] == stamp.to_le_bytes();
                if matches && got.is_none() {
                    let body = m.payload();
                    let n = body.len().min(reply.len());
                    reply[..n].copy_from_slice(&body[..n]);
                    got = Some((m.ctx, i8::from_le_bytes([m.bytes[8]]), n));
                } else {
                    on_other(m);
                }
            })?;
            if let Some((ctx, status, n)) = got {
                self.last_status = status;
                return Ok((ctx, &reply[..n]));
            }
            timer::delay_us(POLL_GAP_US);
        }
        Err(Error::NoReply(id))
    }

    /// `SYNC_VERSION` with the version table Linux sends. Returns the
    /// firmware's main version and its table.
    ///
    /// # Errors
    ///
    /// See [`Wifi::command`].
    pub fn sync_version(
        &mut self,
        on_other: impl FnMut(Message<'_>),
    ) -> Result<(u32, [u8; 256]), Error> {
        let mut payload = [0u8; 260];
        payload[..4].copy_from_slice(&1u32.to_le_bytes());
        let table = &mut payload[4..];
        let known = [
            0..=41,
            56..=80,
            84..=84,
            0x80..=0x86,
            0x88..=0x89,
            0xA0..=0xA1,
            0xB0..=0xB3,
            0xE0..=0xE0,
            0xF2..=0xF8,
        ];
        for range in known {
            for id in range {
                table[id] = 1;
            }
        }
        let mut reply = [0u8; 260];
        let (_, body) = self.command(0, command::SYNC_VERSION, &payload, &mut reply, on_other)?;
        if body.len() < 260 {
            return Err(Error::Short(command::SYNC_VERSION));
        }
        let main = u32::from_le_bytes([body[0], body[1], body[2], body[3]]);
        let mut theirs = [0u8; 256];
        theirs.copy_from_slice(&body[4..260]);
        Ok((main, theirs))
    }

    /// `DOWNLOAD_INI` for each section of `ini`; section 3 only if it has
    /// values.
    ///
    /// # Errors
    ///
    /// See [`Wifi::command`], and [`Error::Status`] if the firmware rejected
    /// a section's CRC, number or length (status -9, -10 or -11).
    pub fn download_ini(
        &mut self,
        ini: &wifi_ini::Ini,
        mut on_other: impl FnMut(Message<'_>),
    ) -> Result<(), Error> {
        let sections: [(u8, &[u8]); 3] =
            [(1, &ini.section1), (2, &ini.section2), (3, ini.section3())];
        for (number, data) in sections {
            if data.is_empty() {
                continue;
            }
            let mut payload = [0u8; 4 + wifi_ini::SECTION3_MAX + 2];
            let n = data.len();
            payload[0] = number;
            payload[4..4 + n].copy_from_slice(data);
            payload[4 + n..6 + n].copy_from_slice(&wifi_ini::crc16(data).to_le_bytes());
            let mut reply = [0u8; 16];
            self.command(
                0,
                command::DOWNLOAD_INI,
                &payload[..6 + n],
                &mut reply,
                &mut on_other,
            )?;
            if matches!(self.last_status, -11..=-9) {
                return Err(Error::Status(command::DOWNLOAD_INI, self.last_status));
            }
        }
        Ok(())
    }

    /// `GET_INFO`, telling the firmware the host pads TX data descriptors.
    ///
    /// # Errors
    ///
    /// See [`Wifi::command`], or [`Error::Short`] if the reply lacks the
    /// MAC address and credit mode.
    pub fn get_info(&mut self, on_other: impl FnMut(Message<'_>)) -> Result<Info, Error> {
        // TLV type 2 ("AP version") 0, then type 1 (4-byte alignment) 1.
        let payload = [2, 0, 1, 0, 0, 1, 0, 1, 0, 1];
        let mut reply = [0u8; 256];
        let (_, b) = self.command(0, command::GET_INFO, &payload, &mut reply, on_other)?;
        if b.len() < 83 {
            return Err(Error::Short(command::GET_INFO));
        }
        let word = |at: usize| u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]);
        let mut info = Info {
            chip_model: word(0),
            chip_version: word(4),
            fw_version: word(8),
            fw_std: word(12),
            fw_capa: word(16),
            max_ap_assoc_sta: b[20],
            ht_cap_info: u16::from_le_bytes([b[24], b[25]]),
            ampdu_para: u16::from_le_bytes([b[26], b[27]]),
            credit_capa: b[82],
            ..Info::default()
        };
        info.ht_mcs_set.copy_from_slice(&b[28..44]);
        info.mac.copy_from_slice(&b[76..82]);
        Ok(info)
    }

    /// `SET_REGDOM` with `country` and `rules`, each (start kHz, end kHz,
    /// maximum bandwidth kHz, antenna gain mBi, EIRP mBm, flags, CAC ms).
    ///
    /// # Errors
    ///
    /// See [`Wifi::command`].
    pub fn set_regdom(
        &mut self,
        country: [u8; 2],
        rules: &[[u32; 7]],
        on_other: impl FnMut(Message<'_>),
    ) -> Result<(), Error> {
        let mut payload = [0u8; 8 + 28 * 16];
        if rules.len() > 16 {
            return Err(Error::TooLong);
        }
        let count = u32::try_from(rules.len()).map_err(|_| Error::TooLong)?;
        payload[..4].copy_from_slice(&count.to_le_bytes());
        payload[4..6].copy_from_slice(&country);
        for (i, rule) in rules.iter().enumerate() {
            for (j, word) in rule.iter().enumerate() {
                let at = 8 + 28 * i + 4 * j;
                payload[at..at + 4].copy_from_slice(&word.to_le_bytes());
            }
        }
        let mut reply = [0u8; 16];
        self.command(
            0,
            command::SET_REGDOM,
            &payload[..8 + 28 * rules.len()],
            &mut reply,
            on_other,
        )?;
        Ok(())
    }

    /// `OPEN` an interface of `mode` with address `mac`; returns the context
    /// ID the firmware gave it.
    ///
    /// # Errors
    ///
    /// See [`Wifi::command`].
    pub fn open(
        &mut self,
        mode: u8,
        mac: [u8; 6],
        on_other: impl FnMut(Message<'_>),
    ) -> Result<u8, Error> {
        let mut payload = [0u8; 8];
        payload[0] = mode;
        payload[2..8].copy_from_slice(&mac);
        let mut reply = [0u8; 16];
        let (ctx, _) = self.command(0, command::OPEN, &payload, &mut reply, on_other)?;
        Ok(ctx)
    }

    /// `START_AP` on interface `ctx` from a beacon `template` (see
    /// [`beacon`]).
    ///
    /// # Errors
    ///
    /// See [`Wifi::command`].
    pub fn start_ap(
        &mut self,
        ctx: u8,
        template: &[u8],
        on_other: impl FnMut(Message<'_>),
    ) -> Result<(), Error> {
        let mut payload = [0u8; MAX_COMMAND - HEADER_LEN];
        let n = template.len();
        if 2 + n > payload.len() {
            return Err(Error::TooLong);
        }
        payload[..2].copy_from_slice(&u16::try_from(n).map_err(|_| Error::TooLong)?.to_le_bytes());
        payload[2..2 + n].copy_from_slice(template);
        let mut reply = [0u8; 16];
        self.command(
            ctx,
            command::START_AP,
            &payload[..2 + n],
            &mut reply,
            on_other,
        )?;
        Ok(())
    }

    fn stamp(&mut self) -> u32 {
        // The low 32 bits of the millisecond time, as Linux sends it; kept
        // rising so two commands in one millisecond still differ.
        let now = (timer::now_us() / 1000).to_le_bytes();
        let now = u32::from_le_bytes([now[0], now[1], now[2], now[3]]);
        self.last_stamp = now.max(self.last_stamp.wrapping_add(1));
        self.last_stamp
    }
}

/// The message in a packet on one of the Wi-Fi receive channels.
fn message(packet: uwe5622::Packet<'_>) -> Option<Message<'_>> {
    if !matches!(packet.channel, CHANNEL_EVENT | CHANNEL_LOG | CHANNEL_DATA) {
        return None;
    }
    let bytes = packet.payload;
    let common = *bytes.first()?;
    Some(Message {
        channel: packet.channel,
        kind: common & 0b111,
        ctx: common >> 5,
        id: bytes.get(1).copied().unwrap_or(0),
        bytes,
    })
}

/// Builds an open AP's beacon template for `START_AP`: SSID `ssid` (visible),
/// address `mac`, `channel` (2.4 GHz), beacon interval 100 TU, 802.11b and
/// 802.11g rates. Returns the template's length in `out`.
///
/// # Panics
///
/// If `ssid` is longer than 32 bytes or `out` is shorter than 128 bytes.
pub fn beacon(out: &mut [u8], mac: [u8; 6], ssid: &[u8], channel: u8) -> usize {
    assert!(ssid.len() <= 32 && out.len() >= 128);
    let mut n = 0;
    let mut put = |bytes: &[u8]| {
        out[n..n + bytes.len()].copy_from_slice(bytes);
        n += bytes.len();
    };
    // Frame control (beacon), duration, DA, SA, BSSID, sequence control.
    put(&[0x80, 0x00, 0x00, 0x00]);
    put(&[0xFF; 6]);
    put(&mac);
    put(&mac);
    put(&[0, 0]);
    // Timestamp (the firmware fills it in), interval 100 TU, capability:
    // ESS, short preamble, short slot time.
    put(&[0; 8]);
    put(&100u16.to_le_bytes());
    put(&0x0421u16.to_le_bytes());
    // SSID, with the hidden-SSID byte (0: visible) counted in its length.
    #[expect(clippy::cast_possible_truncation, reason = "at most 32, checked")]
    put(&[0, ssid.len() as u8 + 1]);
    put(ssid);
    put(&[0]);
    // Supported rates: 1, 2, 5.5 and 11 Mb/s basic; 6, 9, 12, 18.
    put(&[1, 8, 0x82, 0x84, 0x8B, 0x96, 0x0C, 0x12, 0x18, 0x24]);
    // DS Parameter Set, TIM (DTIM count 0, period 1), ERP.
    put(&[3, 1, channel]);
    put(&[5, 4, 0, 1, 0, 0]);
    put(&[42, 1, 0]);
    // Extended supported rates: 24, 36, 48, 54.
    put(&[50, 4, 0x30, 0x48, 0x60, 0x6C]);
    n
}
