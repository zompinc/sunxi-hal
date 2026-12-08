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
/// The transmit channel for data.
const CHANNEL_DATA_TX: u8 = 10;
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
/// The receive buffer: 40 blocks. A burst of data can leave more pending
/// than a few blocks hold, and a read cut short of what the chip has
/// pending stalled reception on the board.
const RX_BUF: usize = 40 * uwe5622::BLOCK_SIZE as usize;
/// The most data frames [`Wifi::flush`] sends in one transfer. Linux
/// sends up to 100, as credit allows (docs/uwe5622-protocol.md section
/// 11.8.6); the firmware grants 64 at a time.
const TX_FRAMES: usize = 32;
/// Bytes for [`TX_FRAMES`] full-size data messages as bus packets, with
/// end-of-frame, in whole blocks.
const TX_BUF: usize = (TX_FRAMES * (4 + (3 + TX_DESCRIPTOR + MAX_FRAME).next_multiple_of(4)) + 4)
    .next_multiple_of(uwe5622::BLOCK_SIZE as usize);
/// How often [`Wifi::poll`] reads the FIFO without being asked.
const DRAIN_US: u64 = 100_000;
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
    /// Asks a station for a transmit Block Ack session.
    pub const ADDBA_REQ: u8 = 40;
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

/// `KEY` sub-commands (docs/uwe5622-protocol.md section 11.7.1).
mod key_op {
    pub const SET_DEFAULT: u8 = 2;
    pub const ADD: u8 = 3;
    pub const DELETE: u8 = 4;
}

/// The `KEY` cipher value for CCMP, which Linux sends in AP mode too.
const CIPHER_CCMP: u8 = 4;

/// Interface modes for [`Wifi::open`].
pub mod mode {
    /// Station.
    pub const STATION: u8 = 1;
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

/// The most stations the host keeps track of.
const MAX_STATIONS: usize = 16;
/// The LUT index of group (broadcast and multicast) frames from an AP.
pub const GROUP_LUT: u8 = 4;
/// Bytes in the RX descriptor in front of each received frame.
const RX_DESCRIPTOR: usize = 28;
/// Bytes in the TX descriptor.
const TX_DESCRIPTOR: usize = 11;
/// The longest Ethernet frame, without the FCS.
pub const MAX_FRAME: usize = 1514;

/// A joined station, from `STA_LUT_INDEX`.
#[derive(Clone, Copy)]
struct Station {
    mac: [u8; 6],
    lut: u8,
    ht: bool,
    /// Unicast frames sent on the data channel since the station was added.
    sent: u32,
    /// The TIDs a transmit Block Ack session was asked for, one bit each.
    tx_ba: u8,
}

/// What the host learns from events and received data: TX credits and the
/// firmware's station table.
struct Link {
    credits: [u32; 4],
    /// The last ADDBA request not yet answered: TID and LUT index.
    addba: Option<(u8, u8)>,
    stations: [Option<Station>; MAX_STATIONS],
}

impl Link {
    fn note(&mut self, m: &Message<'_>) {
        let p = m.payload();
        match (m.kind, m.id) {
            (kind::EVENT, event::SDIO_FLOWCON) if p.len() >= 4 => {
                if p[..4] == [0; 4] {
                    self.credits = [0; 4];
                } else {
                    self.add_credits(&p[..4]);
                }
            }
            (kind::EVENT, event::STA_LUT_INDEX) if p.len() >= 9 => {
                let lut = p[2];
                let mut mac = [0u8; 6];
                mac.copy_from_slice(&p[3..9]);
                self.stations.iter_mut().for_each(|s| {
                    if s.is_some_and(|s| s.mac == mac || s.lut == lut) {
                        *s = None;
                    }
                });
                // 1 add, 2 update; 0 delete. Either restarts the count of
                // frames sent (docs/uwe5622-protocol.md section 11.8.8).
                if p[1] != 0
                    && let Some(free) = self.stations.iter_mut().find(|s| s.is_none())
                {
                    *free = Some(Station {
                        mac,
                        lut,
                        ht: p.get(9) == Some(&1),
                        sent: 0,
                        tx_ba: 0,
                    });
                }
            }
            (kind::EVENT, event::BA) if p.len() >= 3 && p[0] == 0 => {
                self.addba = Some((p[1], p[2]));
            }
            // Once per bus packet, from the first descriptor only, on any
            // Wi-Fi channel (section 11.8.4).
            (kind::RX_DATA, _) if m.bytes.len() >= RX_DESCRIPTOR => {
                self.add_credits(&m.bytes[24..28]);
            }
            _ => {}
        }
    }

    fn add_credits(&mut self, added: &[u8]) {
        for (count, &n) in self.credits.iter_mut().zip(added) {
            *count += u32::from(n);
        }
    }
}

/// A frame received on the data channel, as 802.3 Ethernet.
#[derive(Clone, Copy, Debug)]
pub struct RxFrame<'a> {
    /// The interface it arrived on.
    pub ctx: u8,
    /// The sender's LUT index, if the firmware gave one.
    pub lut: Option<u8>,
    /// The flag word at RX descriptor offset 12 (see
    /// docs/uwe5622-protocol.md section 11.9).
    pub flags: u32,
    /// The Ethernet frame: destination, source, `EtherType`, payload.
    pub frame: &'a [u8],
}

impl RxFrame<'_> {
    /// True if the frame is EAPOL.
    #[must_use]
    pub fn eapol(&self) -> bool {
        self.flags & (1 << 6) != 0
    }

    /// True if the frame is unicast from one station of this AP to
    /// another, for the host to relay.
    #[must_use]
    pub fn station_to_station(&self) -> bool {
        self.flags & (1 << 5) != 0
    }
}

/// Where each frame's RX descriptor starts in a data message.
fn descriptors(bytes: &[u8]) -> impl Iterator<Item = usize> + '_ {
    let count = bytes.get(8).map_or(1, |&n| usize::from(n).max(1));
    let mut at = 0;
    (0..count).map_while(move |_| {
        let d = at;
        if d + RX_DESCRIPTOR > bytes.len() {
            return None;
        }
        let w0 = u32::from_le_bytes([bytes[d], bytes[d + 1], bytes[d + 2], bytes[d + 3]]);
        let offset = ((w0 >> 8) & 0xFF) as usize;
        let len = (w0 >> 16) as usize;
        if d + offset + len > bytes.len() {
            return None;
        }
        // The stride the spec gives for packed frames (section 11.9,
        // unverified).
        at = d + (offset + len + RX_DESCRIPTOR).next_multiple_of(8);
        Some(d)
    })
}

/// The frames in a data message.
fn frames(bytes: &[u8]) -> impl Iterator<Item = RxFrame<'_>> + '_ {
    descriptors(bytes).map(move |d| {
        let b = &bytes[d..];
        let w0 = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
        let offset = ((w0 >> 8) & 0xFF) as usize;
        let len = (w0 >> 16) as usize;
        let w10 = u16::from_le_bytes([b[10], b[11]]);
        let lut = (w10 & (1 << 10) != 0).then_some(((w10 >> 11) & 0x1F) as u8);
        RxFrame {
            ctx: ((w0 >> 4) & 0xF) as u8,
            lut,
            flags: u32::from_le_bytes([b[12], b[13], b[14], b[15]]),
            frame: &b[offset..offset + len],
        }
    })
}

/// Messages that arrived while the driver waited for the reply to a command
/// of its own (`TX_DATA`, `KEY`, ...), kept for the next
/// [`Wifi::receive`] so no frame or event is lost meanwhile.
struct Backlog {
    bytes: [[u8; BACKLOG_BYTES]; BACKLOG],
    lens: [usize; BACKLOG],
    channels: [u8; BACKLOG],
    count: usize,
    /// Messages that did not fit.
    lost: u32,
}

/// How many packets the backlog keeps, and how long each may be.
const BACKLOG: usize = 8;
const BACKLOG_BYTES: usize = 2048;

impl Backlog {
    fn push(&mut self, p: uwe5622::Packet<'_>) {
        if self.count == BACKLOG || p.payload.len() > BACKLOG_BYTES {
            self.lost += 1;
            return;
        }
        let i = self.count;
        self.bytes[i][..p.payload.len()].copy_from_slice(p.payload);
        self.lens[i] = p.payload.len();
        self.channels[i] = p.channel;
        self.count += 1;
    }
}

/// The Wi-Fi side of a booted UWE5622.
pub struct Wifi {
    card: Sdio,
    rx: [u8; RX_BUF],
    link: Link,
    /// The last command's millisecond stamp, kept rising so each reply
    /// matches exactly one command.
    last_stamp: u32,
    last_status: i8,
    last_drain: u64,
    data_channel: bool,
    dialog_token: u8,
    backlog: Backlog,
    tx: TxQueue,
}

/// Data frames gathered for one transfer on the data channel.
struct TxQueue {
    batch: uwe5622::TxBatch<TX_BUF>,
    /// Each unicast frame's LUT index and TID, counted once it is sent.
    unicast: [(u8, u8); TX_FRAMES],
    unicast_len: usize,
    /// The credits the batch spent, per color, given back if it fails.
    spent: [u32; 4],
}

impl Wifi {
    /// Takes the card [`uwe5622::boot`] returned.
    #[must_use]
    #[expect(
        clippy::large_stack_arrays,
        reason = "programs run from DRAM with megabytes of stack"
    )]
    pub fn new(card: Sdio) -> Self {
        Self {
            card,
            rx: [0; RX_BUF],
            last_stamp: 0,
            last_status: 0,
            last_drain: 0,
            data_channel: true,
            dialog_token: 0,
            tx: TxQueue {
                batch: uwe5622::TxBatch::new(),
                unicast: [(0, 0); TX_FRAMES],
                unicast_len: 0,
                spent: [0; 4],
            },
            backlog: Backlog {
                bytes: [[0; BACKLOG_BYTES]; BACKLOG],
                lens: [0; BACKLOG],
                channels: [0; BACKLOG],
                count: 0,
                lost: 0,
            },
            link: Link {
                credits: [0; 4],
                addba: None,
                stations: [None; MAX_STATIONS],
            },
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
        // Also read blindly now and then: on the board the chip once
        // stopped flagging pending data after a burst, and reception
        // stalled for good.
        let now = timer::now_us();
        let blind = now - self.last_drain >= DRAIN_US;
        if blind {
            self.last_drain = now;
        }
        let Self { card, rx, link, .. } = self;
        let handle = |packet: uwe5622::Packet<'_>| match message(packet) {
            Some(m) => {
                link.note(&m);
                on_message(m);
            }
            None => on_other(packet),
        };
        if blind {
            uwe5622::drain(card, rx, handle)?;
        } else {
            uwe5622::poll(card, rx, handle)?;
        }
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
    pub async fn command<'r>(
        &mut self,
        ctx: u8,
        id: u8,
        payload: &[u8],
        reply: &'r mut [u8],
        mut on_other: impl FnMut(Message<'_>),
    ) -> Result<(u8, &'r [u8]), Error> {
        self.exchange(ctx, id, payload, reply, Some(&mut on_other))
            .await
    }

    /// [`Wifi::command`], for the driver's own commands when `on_other` is
    /// `None`: other messages then go to the backlog that
    /// [`Wifi::receive`] hands over next.
    async fn exchange<'r>(
        &mut self,
        ctx: u8,
        id: u8,
        payload: &[u8],
        reply: &'r mut [u8],
        mut on_other: Option<&mut dyn FnMut(Message<'_>)>,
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
            let Self {
                card,
                rx,
                link,
                backlog,
                ..
            } = &mut *self;
            uwe5622::poll(card, rx, |packet| {
                // Packets on other channels (Bluetooth) wait for
                // `receive` too.
                let Some(m) = message(packet) else {
                    backlog.push(packet);
                    return;
                };
                link.note(&m);
                let matches = m.kind == kind::COMMAND
                    && m.id == id
                    && m.bytes.len() >= HEADER_LEN
                    && m.bytes[4..8] == stamp.to_le_bytes();
                if matches && got.is_none() {
                    let body = m.payload();
                    let n = body.len().min(reply.len());
                    reply[..n].copy_from_slice(&body[..n]);
                    got = Some((m.ctx, i8::from_le_bytes([m.bytes[8]]), n));
                } else if let Some(on_other) = on_other.as_mut() {
                    on_other(m);
                } else {
                    backlog.push(packet);
                }
            })?;
            if let Some((ctx, status, n)) = got {
                self.last_status = status;
                return Ok((ctx, &reply[..n]));
            }
            pause(POLL_GAP_US).await;
        }
        Err(Error::NoReply(id))
    }

    /// `SYNC_VERSION` with the version table Linux sends. Returns the
    /// firmware's main version and its table.
    ///
    /// # Errors
    ///
    /// See [`Wifi::command`].
    pub async fn sync_version(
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
        let (_, body) = self
            .command(0, command::SYNC_VERSION, &payload, &mut reply, on_other)
            .await?;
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
    pub async fn download_ini(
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
            )
            .await?;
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
    pub async fn get_info(&mut self, on_other: impl FnMut(Message<'_>)) -> Result<Info, Error> {
        // TLV type 1 (4-byte alignment) 1, and a zero byte, exactly as
        // Armbian's Linux sends it on this board (docs/uwe5622-protocol.md
        // section 11.4.3).
        let payload = [1, 0, 1, 0, 1, 0];
        let mut reply = [0u8; 256];
        let (_, b) = self
            .command(0, command::GET_INFO, &payload, &mut reply, on_other)
            .await?;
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
    pub async fn set_regdom(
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
        )
        .await?;
        Ok(())
    }

    /// `OPEN` an interface of `mode` with address `mac`; returns the context
    /// ID the firmware gave it.
    ///
    /// # Errors
    ///
    /// See [`Wifi::command`].
    pub async fn open(
        &mut self,
        mode: u8,
        mac: [u8; 6],
        on_other: impl FnMut(Message<'_>),
    ) -> Result<u8, Error> {
        let mut payload = [0u8; 8];
        payload[0] = mode;
        payload[2..8].copy_from_slice(&mac);
        let mut reply = [0u8; 16];
        let (ctx, _) = self
            .command(0, command::OPEN, &payload, &mut reply, on_other)
            .await?;
        Ok(ctx)
    }

    /// Opens the access point interface with address `mac`; returns its
    /// context ID. Like Linux, it first opens a station interface and closes
    /// it again: without that the firmware faults (MPU fault) after some
    /// dozens of frames on the data channel (docs/uwe5622-protocol.md
    /// section 11.4.5).
    ///
    /// # Errors
    ///
    /// See [`Wifi::command`].
    pub async fn open_ap(
        &mut self,
        mac: [u8; 6],
        mut on_other: impl FnMut(Message<'_>),
    ) -> Result<u8, Error> {
        let station = self.open(mode::STATION, mac, &mut on_other).await?;
        self.close(station, mode::STATION, &mut on_other).await?;
        self.open(mode::AP, mac, on_other).await
    }

    /// `CLOSE` interface `ctx`, opened in `mode`. The reply is ignored, as
    /// Linux does.
    ///
    /// # Errors
    ///
    /// See [`Wifi::command`].
    pub async fn close(
        &mut self,
        ctx: u8,
        mode: u8,
        on_other: impl FnMut(Message<'_>),
    ) -> Result<(), Error> {
        let mut reply = [0u8; 16];
        self.command(ctx, command::CLOSE, &[mode], &mut reply, on_other)
            .await?;
        Ok(())
    }

    /// `START_AP` on interface `ctx` from a beacon `template` (see
    /// [`beacon`]).
    ///
    /// # Errors
    ///
    /// See [`Wifi::command`].
    pub async fn start_ap(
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
        )
        .await?;
        Ok(())
    }

    /// Runs the bring-up of docs/uwe5622-protocol.md section 11.4 up to an
    /// interface: `SYNC_VERSION`, `DOWNLOAD_INI` with `ini`, `GET_INFO`, then
    /// `SET_REGDOM` with `rules` for `country` if the firmware does 802.11d.
    ///
    /// # Errors
    ///
    /// See [`Wifi::command`] and [`Wifi::download_ini`].
    pub async fn bring_up(
        &mut self,
        ini: &wifi_ini::Ini,
        country: [u8; 2],
        rules: &[[u32; 7]],
        mut on_other: impl FnMut(Message<'_>),
    ) -> Result<Info, Error> {
        self.sync_version(&mut on_other).await?;
        self.download_ini(ini, &mut on_other).await?;
        let info = self.get_info(&mut on_other).await?;
        if info.fw_std & 1 != 0 {
            self.set_regdom(country, rules, &mut on_other).await?;
        }
        Ok(info)
    }

    /// Hands each received data frame to `on_frame` and every other Wi-Fi
    /// message (events, mostly) to `on_message`, and packets on other
    /// channels (such as a firmware assert's text) to `on_other`. A data message with
    /// several frames packed in it, or none that parse, also goes to
    /// `on_message`, so a program can log it.
    ///
    /// # Errors
    ///
    /// If a transfer fails.
    pub fn receive(
        &mut self,
        mut on_frame: impl FnMut(RxFrame<'_>),
        mut on_message: impl FnMut(Message<'_>),
        mut on_other: impl FnMut(uwe5622::Packet<'_>),
    ) -> Result<(), Error> {
        let mut dispatch = |m: Message<'_>| {
            if m.kind == kind::RX_DATA && m.channel == CHANNEL_DATA {
                let mut n = 0;
                frames(m.bytes).for_each(|f| {
                    n += 1;
                    on_frame(f);
                });
                if n != 1 {
                    on_message(m);
                }
            } else {
                on_message(m);
            }
        };
        // What arrived during the driver's own commands first; the link
        // state already took it into account.
        let b = &self.backlog;
        for i in 0..b.count {
            let packet = uwe5622::Packet {
                channel: b.channels[i],
                payload: &b.bytes[i][..b.lens[i]],
            };
            match message(packet) {
                Some(m) => dispatch(m),
                None => on_other(packet),
            }
        }
        self.backlog.count = 0;
        self.poll(dispatch, on_other)
    }

    /// Packets lost because the backlog was full while the driver waited
    /// for one of its own commands.
    #[must_use]
    pub fn backlog_lost(&self) -> u32 {
        self.backlog.lost
    }

    /// The LUT index of the station with address `mac`, if it is joined.
    #[must_use]
    pub fn station_lut(&self, mac: [u8; 6]) -> Option<u8> {
        self.link
            .stations
            .iter()
            .flatten()
            .find(|s| s.mac == mac)
            .map(|s| s.lut)
    }

    /// The address of the station with LUT index `lut`, if it is joined.
    #[must_use]
    pub fn station_mac(&self, lut: u8) -> Option<[u8; 6]> {
        self.link
            .stations
            .iter()
            .flatten()
            .find(|s| s.lut == lut)
            .map(|s| s.mac)
    }

    /// Sends frames other than the special ones on the data channel, as Linux
    /// does (the default), or, when off, everything as `TX_DATA` commands.
    /// The data channel needs the AP opened with [`Wifi::open_ap`].
    pub fn set_data_channel(&mut self, on: bool) {
        self.data_channel = on;
    }

    /// TX credits left in each color.
    #[must_use]
    pub fn credits(&self) -> [u32; 4] {
        self.link.credits
    }

    /// Sends Ethernet `frame` on interface `ctx`: [`Wifi::queue_frame`],
    /// then [`Wifi::flush`].
    ///
    /// # Errors
    ///
    /// As [`Wifi::queue_frame`] and [`Wifi::flush`].
    pub async fn send_frame(&mut self, ctx: u8, frame: &[u8]) -> Result<bool, Error> {
        let queued = self.queue_frame(ctx, frame).await?;
        self.flush(ctx).await?;
        Ok(queued)
    }

    /// Queues Ethernet `frame` for interface `ctx`. ARP, EAPOL and DHCP go
    /// at once as a `TX_DATA` command, waiting for its reply, after the
    /// frames queued before them; other frames wait for [`Wifi::flush`] to
    /// send them on the data channel, each spending a credit, as Linux sends
    /// them (unless [`Wifi::set_data_channel`] turned that off). With no
    /// credit left, they too go as `TX_DATA`, which is slower. The
    /// destination's LUT index comes from the station table, or
    /// [`GROUP_LUT`] for a group address. A full queue is flushed first.
    ///
    /// Returns false, sending nothing, if the destination is not a joined
    /// station.
    ///
    /// # Errors
    ///
    /// [`Error::TooLong`] for a frame above [`MAX_FRAME`], or a transfer
    /// failure.
    pub async fn queue_frame(&mut self, ctx: u8, frame: &[u8]) -> Result<bool, Error> {
        if frame.len() < 14 || frame.len() > MAX_FRAME {
            return Err(Error::TooLong);
        }
        let mut dest = [0u8; 6];
        dest.copy_from_slice(&frame[..6]);
        let group = dest[0] & 1 != 0;
        let lut = if group {
            GROUP_LUT
        } else {
            // Indexes below 6 are the firmware's own (section 11.6.2).
            match self.station_lut(dest) {
                Some(lut) if lut >= 6 => lut,
                _ => return Ok(false),
            }
        };
        // Group frames go at TID 1 (background), as Linux sends them.
        let tid = if group { 1 } else { tid(frame) };
        // Without credit, a command too: in long bulk sends the firmware
        // returns fewer credits than were spent, until none are left
        // (docs/uwe5622-protocol.md section 11.8.4). A command needs none.
        let color = self.link.credits.iter().position(|&c| c > 0);
        let Some(color) = color.filter(|_| self.data_channel && !special(frame)) else {
            // After the data frames ahead of it.
            self.flush(ctx).await?;
            let mut payload = [0u8; 16 + MAX_FRAME];
            payload[..5].copy_from_slice(b"01234");
            descriptor(&mut payload[5..16], 0, ctx, frame.len(), tid, lut, 0);
            payload[16..16 + frame.len()].copy_from_slice(frame);
            let mut reply = [0u8; 16];
            self.exchange(
                ctx,
                command::TX_DATA,
                &payload[..16 + frame.len()],
                &mut reply,
                None,
            )
            .await?;
            return Ok(true);
        };
        // The bus header's len is the exact message length, as Linux sends
        // it; the bus layer pads to a word (docs/uwe5622-protocol.md section
        // 11.8.1).
        let len = 3 + TX_DESCRIPTOR + frame.len();
        if !self.tx.batch.fits(len) || self.tx.unicast_len == TX_FRAMES {
            self.flush(ctx).await?;
        }
        let mut message = [0u8; 3 + TX_DESCRIPTOR + MAX_FRAME];
        #[expect(clippy::cast_possible_truncation, reason = "a color is 0 - 3")]
        descriptor(
            &mut message[3..14],
            2,
            ctx,
            frame.len(),
            tid,
            lut,
            color as u8,
        );
        message[14..len].copy_from_slice(frame);
        if !self.tx.batch.push(CHANNEL_DATA_TX, &message[..len])? {
            return Err(Error::TooLong);
        }
        self.link.credits[color] -= 1;
        self.tx.spent[color] += 1;
        if !group {
            self.tx.unicast[self.tx.unicast_len] = (lut, tid);
            self.tx.unicast_len += 1;
        }
        Ok(true)
    }

    /// Sends the data frames [`Wifi::queue_frame`] gathered, in one
    /// transfer as Linux does under load (docs/uwe5622-protocol.md section
    /// 11.8.6). If the transfer fails, their credits come back, as in
    /// Linux.
    ///
    /// # Errors
    ///
    /// A transfer failure.
    pub async fn flush(&mut self, ctx: u8) -> Result<(), Error> {
        let spent = core::mem::take(&mut self.tx.spent);
        let unicast = core::mem::take(&mut self.tx.unicast_len);
        if let Err(e) = self.tx.batch.send(&mut self.card) {
            for (count, n) in self.link.credits.iter_mut().zip(spent) {
                *count += n;
            }
            return Err(e.into());
        }
        for i in 0..unicast {
            let (lut, tid) = self.tx.unicast[i];
            self.count_sent(ctx, lut, tid).await?;
        }
        Ok(())
    }

    /// Counts a unicast data-channel frame to `lut` and, past 9 to an HT
    /// station, asks once per TID for a transmit Block Ack session, as Linux
    /// does (docs/uwe5622-protocol.md sections 11.8.8 and 11.10). A failed
    /// attempt is not retried.
    async fn count_sent(&mut self, ctx: u8, lut: u8, tid: u8) -> Result<(), Error> {
        let Some(station) = self
            .link
            .stations
            .iter_mut()
            .flatten()
            .find(|s| s.lut == lut)
        else {
            return Ok(());
        };
        station.sent = station.sent.saturating_add(1);
        let bit = 1 << (tid & 7);
        if !station.ht || station.sent <= 9 || station.tx_ba & bit != 0 {
            return Ok(());
        }
        station.tx_ba |= bit;
        let mac = station.mac;
        self.dialog_token = self.dialog_token.wrapping_add(1).max(1);
        // Immediate policy, the TID, a 64-frame buffer; no A-MSDU.
        let parameters: u16 = (1 << 1) | (u16::from(tid & 0xF) << 2) | (64 << 6);
        let mut request = [0u8; 12];
        request[0] = lut;
        request[1..7].copy_from_slice(&mac);
        request[7] = self.dialog_token;
        request[8..10].copy_from_slice(&parameters.to_le_bytes());
        let mut reply = [0u8; 16];
        self.exchange(ctx, command::ADDBA_REQ, &request, &mut reply, None)
            .await?;
        Ok(())
    }

    /// Answers the last ADDBA request (see docs/uwe5622-protocol.md
    /// section 11.10), if one is waiting: accepts or rejects it. It is
    /// recorded even when it arrives while a command waits for its reply.
    /// A host that accepts should reorder frames that arrive with the
    /// `ba_session` flag.
    ///
    /// # Errors
    ///
    /// See [`Wifi::command`].
    pub async fn answer_addba(&mut self, ctx: u8, accept: bool) -> Result<(), Error> {
        let Some((tid, lut)) = self.link.addba.take() else {
            return Ok(());
        };
        let Some(mac) = self.station_mac(lut) else {
            return Ok(());
        };
        let mut answer = [0u8; 9];
        answer[0] = 1;
        answer[1] = tid;
        answer[2..8].copy_from_slice(&mac);
        answer[8] = u8::from(accept);
        let mut reply = [0u8; 16];
        self.exchange(ctx, command::BA, &answer, &mut reply, None)
            .await?;
        Ok(())
    }

    /// `KEY` add: installs CCMP key `key` at `index` on interface `ctx`,
    /// as the pairwise key of station `mac`, or as the group key when
    /// `mac` is `None` (docs/uwe5622-protocol.md section 11.7.1). The
    /// receive counter starts at 0.
    ///
    /// # Errors
    ///
    /// See [`Wifi::command`].
    pub async fn add_key(
        &mut self,
        ctx: u8,
        index: u8,
        mac: Option<[u8; 6]>,
        key: &[u8; 16],
    ) -> Result<(), Error> {
        let mut payload = [0u8; 27 + 16];
        payload[0] = key_op::ADD;
        payload[1] = index;
        payload[2] = u8::from(mac.is_some());
        payload[3..9].copy_from_slice(&mac.unwrap_or([0; 6]));
        payload[25] = CIPHER_CCMP;
        payload[26] = 16;
        payload[27..].copy_from_slice(key);
        let mut reply = [0u8; 16];
        self.exchange(ctx, command::KEY, &payload, &mut reply, None)
            .await?;
        Ok(())
    }

    /// `KEY` set default: makes the key at `index` the one for group
    /// frames.
    ///
    /// # Errors
    ///
    /// See [`Wifi::command`].
    pub async fn set_default_key(&mut self, ctx: u8, index: u8) -> Result<(), Error> {
        let mut reply = [0u8; 16];
        self.exchange(
            ctx,
            command::KEY,
            &[key_op::SET_DEFAULT, index],
            &mut reply,
            None,
        )
        .await?;
        Ok(())
    }

    /// `KEY` delete: removes the key at `index`, the pairwise key of
    /// station `mac` or the group key when `mac` is `None`.
    ///
    /// # Errors
    ///
    /// See [`Wifi::command`].
    pub async fn delete_key(
        &mut self,
        ctx: u8,
        index: u8,
        mac: Option<[u8; 6]>,
    ) -> Result<(), Error> {
        let mut payload = [0u8; 9];
        payload[0] = key_op::DELETE;
        payload[1] = index;
        payload[2] = u8::from(mac.is_some());
        payload[3..9].copy_from_slice(&mac.unwrap_or([0; 6]));
        let mut reply = [0u8; 16];
        self.exchange(ctx, command::KEY, &payload, &mut reply, None)
            .await?;
        Ok(())
    }

    /// `DEL_STATION`: disconnects station `mac` with 802.11 reason code
    /// `reason`; the firmware sends the Deauthentication frame.
    ///
    /// # Errors
    ///
    /// See [`Wifi::command`].
    pub async fn del_station(&mut self, ctx: u8, mac: [u8; 6], reason: u16) -> Result<(), Error> {
        let mut payload = [0u8; 8];
        payload[..6].copy_from_slice(&mac);
        payload[6..].copy_from_slice(&reason.to_le_bytes());
        let mut reply = [0u8; 16];
        self.exchange(ctx, command::DEL_STATION, &payload, &mut reply, None)
            .await?;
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

/// Fills an 11-byte TX descriptor.
fn descriptor(d: &mut [u8], kind: u8, ctx: u8, len: usize, tid: u8, lut: u8, color: u8) {
    d.fill(0);
    d[0] = (ctx << 5) | kind;
    #[expect(clippy::cast_possible_truncation, reason = "11 fits")]
    {
        d[1] = TX_DESCRIPTOR as u8;
    }
    #[expect(clippy::cast_possible_truncation, reason = "at most MAX_FRAME")]
    d[3..5].copy_from_slice(&(len as u16).to_le_bytes());
    d[5] = tid & 0xF;
    d[6] = lut;
    d[7] = color & 0b11;
}

/// The TID for a unicast frame, from the top 3 bits of the IPv4 TOS byte or
/// IPv6 traffic class as Linux maps them (docs/uwe5622-protocol.md section
/// 11.8.2): best effort 0, background 1, video 4, voice 6.
fn tid(frame: &[u8]) -> u8 {
    let class = match u16::from_be_bytes([frame[12], frame[13]]) {
        0x0800 => frame.get(15).copied().unwrap_or(0),
        0x86DD => {
            let a = frame.get(14).copied().unwrap_or(0);
            let b = frame.get(15).copied().unwrap_or(0);
            (a << 4) | (b >> 4)
        }
        _ => 0,
    };
    match class >> 5 {
        1 | 2 => 1,
        4 | 5 => 4,
        6 | 7 => 6,
        _ => 0,
    }
}

/// True for the frames Linux sends as `TX_DATA` commands: ARP, EAPOL and
/// DHCP over IPv4.
fn special(frame: &[u8]) -> bool {
    match u16::from_be_bytes([frame[12], frame[13]]) {
        0x0806 | 0x888E => true,
        0x0800 => {
            let ip = &frame[14..];
            let header = usize::from(ip.first().map_or(0, |b| b & 0xF)) * 4;
            if header < 20 || ip.len() < header + 4 || ip[9] != 17 {
                return false;
            }
            let port = |at: usize| u16::from_be_bytes([ip[header + at], ip[header + at + 1]]);
            matches!(port(0), 67 | 68) || matches!(port(2), 67 | 68)
        }
        _ => false,
    }
}

/// Builds an AP's beacon template for `START_AP`: SSID `ssid` (visible),
/// address `mac`, `channel`, beacon interval 100 TU. On 2.4 GHz (channels
/// 1 - 14) it offers 802.11b and 802.11g rates; on 5 GHz (36 and up) the
/// OFDM rates, with no ERP element. The firmware adds 802.11n and 802.11ac
/// itself: stations join at HT or VHT rates. With an `rsn` element (such as
/// [`wpa2::RSN_ELEMENT`](crate::wpa2::RSN_ELEMENT)) the network is
/// protected: the Privacy bit is set and the element goes in the tail;
/// without one it is open. Returns the template's length in `out`.
///
/// # Panics
///
/// If `ssid` is longer than 32 bytes, `rsn` longer than 64, or `out`
/// shorter than 192 bytes.
pub fn beacon(out: &mut [u8], mac: [u8; 6], ssid: &[u8], channel: u8, rsn: Option<&[u8]>) -> usize {
    assert!(ssid.len() <= 32 && rsn.is_none_or(|r| r.len() <= 64) && out.len() >= 192);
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
    // ESS, short preamble, short slot time, and Privacy with RSN.
    put(&[0; 8]);
    put(&100u16.to_le_bytes());
    let five = channel >= 36;
    let privacy = if rsn.is_some() { 0x0010 } else { 0 };
    // Short preamble only on 2.4 GHz, where 802.11b stations may be.
    let preamble = if five { 0 } else { 0x0020 };
    put(&(0x0401u16 | preamble | privacy).to_le_bytes());
    // SSID, with the hidden-SSID byte (0: visible) counted in its length.
    #[expect(clippy::cast_possible_truncation, reason = "at most 32, checked")]
    put(&[0, ssid.len() as u8 + 1]);
    put(ssid);
    put(&[0]);
    if five {
        // Supported rates: 6, 12 and 24 Mb/s basic; 9, 18, 36, 48, 54.
        put(&[1, 8, 0x8C, 0x12, 0x98, 0x24, 0xB0, 0x48, 0x60, 0x6C]);
    } else {
        // Supported rates: 1, 2, 5.5 and 11 Mb/s basic; 6, 9, 12, 18.
        put(&[1, 8, 0x82, 0x84, 0x8B, 0x96, 0x0C, 0x12, 0x18, 0x24]);
    }
    // DS Parameter Set, TIM (DTIM count 0, period 1), and on 2.4 GHz ERP.
    put(&[3, 1, channel]);
    put(&[5, 4, 0, 1, 0, 0]);
    if !five {
        put(&[42, 1, 0]);
    }
    // RSN, in element ID order.
    if let Some(rsn) = rsn {
        put(rsn);
    }
    if !five {
        // Extended supported rates: 24, 36, 48, 54.
        put(&[50, 4, 0x30, 0x48, 0x60, 0x6C]);
    }
    n
}

/// Waits `us` microseconds, letting other tasks run meanwhile: the poll gap
/// while a command waits for its reply, which takes the firmware tens of
/// milliseconds.
async fn pause(us: u64) {
    let until = timer::now_us() + us;
    core::future::poll_fn(|cx| {
        if timer::now_us() >= until {
            core::task::Poll::Ready(())
        } else {
            cx.waker().wake_by_ref();
            core::task::Poll::Pending
        }
    })
    .await;
}
