//! Receiving: data frames, and what arrives while a command waits.

use super::protocol::{Message, RX_DESCRIPTOR, kind, message};
use super::{CHANNEL_DATA, Error, Wifi};
use crate::uwe5622;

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
pub(super) struct Backlog {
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
    pub(super) fn push(&mut self, p: uwe5622::Packet<'_>) {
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

impl Backlog {
    pub(super) const fn new() -> Self {
        Self {
            bytes: [[0; BACKLOG_BYTES]; BACKLOG],
            lens: [0; BACKLOG],
            channels: [0; BACKLOG],
            count: 0,
            lost: 0,
        }
    }
}

impl Wifi {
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
}
