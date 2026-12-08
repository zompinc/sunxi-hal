//! The message format: IDs, the header and the descriptors' sizes
//! (docs/uwe5622-protocol.md sections 11.2 and 11.8).

use super::{CHANNEL_DATA, CHANNEL_EVENT, CHANNEL_LOG};
use crate::uwe5622;

/// Bytes in the header of every command, reply and event.
pub const HEADER_LEN: usize = 12;
/// The longest command message, header included.
pub const MAX_COMMAND: usize = 1596;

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
pub(super) mod key_op {
    pub const SET_DEFAULT: u8 = 2;
    pub const ADD: u8 = 3;
    pub const DELETE: u8 = 4;
}

/// The `KEY` cipher value for CCMP, which Linux sends in AP mode too.
pub(super) const CIPHER_CCMP: u8 = 4;

/// Interface modes for [`Wifi::open`](super::Wifi::open).
pub mod mode {
    /// Station.
    pub const STATION: u8 = 1;
    /// Access point.
    pub const AP: u8 = 2;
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

/// The LUT index of group (broadcast and multicast) frames from an AP.
pub const GROUP_LUT: u8 = 4;
/// Bytes in the RX descriptor in front of each received frame.
pub(super) const RX_DESCRIPTOR: usize = 28;
/// Bytes in the TX descriptor.
pub(super) const TX_DESCRIPTOR: usize = 11;
/// The longest Ethernet frame, without the FCS.
pub const MAX_FRAME: usize = 1514;

/// The message in a packet on one of the Wi-Fi receive channels.
pub(super) fn message(packet: uwe5622::Packet<'_>) -> Option<Message<'_>> {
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
