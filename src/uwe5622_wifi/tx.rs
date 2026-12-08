//! Sending data frames: batched on the data channel against the firmware's
//! credits, or as `TX_DATA` commands (docs/uwe5622-protocol.md section 11.8).

use super::protocol::{GROUP_LUT, MAX_FRAME, TX_DESCRIPTOR, command};
use super::{CHANNEL_DATA_TX, Error, Wifi};
use crate::uwe5622;

/// The most data frames [`Wifi::flush`] sends in one transfer. Linux
/// sends up to 100, as credit allows (docs/uwe5622-protocol.md section
/// 11.8.6); the firmware grants 64 at a time.
const TX_FRAMES: usize = 32;
/// Bytes for [`TX_FRAMES`] full-size data messages as bus packets, with
/// end-of-frame, in whole blocks.
const TX_BUF: usize = (TX_FRAMES * (4 + (3 + TX_DESCRIPTOR + MAX_FRAME).next_multiple_of(4)) + 4)
    .next_multiple_of(uwe5622::BLOCK_SIZE as usize);

/// Data frames gathered for one transfer on the data channel.
pub(super) struct TxQueue {
    batch: uwe5622::TxBatch<TX_BUF>,
    /// Each unicast frame's LUT index and TID, counted once it is sent.
    unicast: [(u8, u8); TX_FRAMES],
    unicast_len: usize,
    /// The credits the batch spent, per color, given back if it fails.
    spent: [u32; 4],
}

impl TxQueue {
    pub(super) const fn new() -> Self {
        Self {
            batch: uwe5622::TxBatch::new(),
            unicast: [(0, 0); TX_FRAMES],
            unicast_len: 0,
            spent: [0; 4],
        }
    }
}

impl Wifi {
    /// Sends frames other than the special ones on the data channel, as Linux
    /// does (the default), or, when off, everything as `TX_DATA` commands.
    /// The data channel needs the AP opened with [`Wifi::open_ap`].
    pub fn set_data_channel(&mut self, on: bool) {
        self.data_channel = on;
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
