//! Wi-Fi on the UWE5622: commands, replies and events over the chip's
//! packet FIFO, as docs/uwe5622-protocol.md section 11 describes.
//!
//! The Wi-Fi side lives in the same firmware as Bluetooth, so it is up once
//! [`uwe5622::boot`] returns. Commands go out on channel 8, each with a
//! 12-byte header, and wait for a reply on channel 22 matched by ID and the
//! millisecond time the host stamped on it. Events arrive on the same
//! channel at any time.

mod link;
mod protocol;
mod rx;
mod setup;
mod stations;
mod tx;

pub use protocol::{
    GROUP_LUT, HEADER_LEN, MAX_COMMAND, MAX_FRAME, Message, command, event, kind, mode,
};
pub use rx::RxFrame;
pub use setup::{Info, beacon};

use crate::sdio::{self, Sdio};
use crate::{timer, uwe5622};
use link::Link;
use protocol::message;
use rx::Backlog;
use tx::TxQueue;

/// The transmit channel for commands.
const CHANNEL_COMMAND: u8 = 8;
/// The transmit channel for data.
const CHANNEL_DATA_TX: u8 = 10;
/// The receive channels: replies and events, packet log, data.
const CHANNEL_EVENT: u8 = 22;
const CHANNEL_LOG: u8 = 23;
const CHANNEL_DATA: u8 = 24;

/// How long a command waits for its reply.
const REPLY_TIMEOUT_US: u64 = 3_000_000;
/// The receive buffer: 40 blocks. A burst of data can leave more pending
/// than a few blocks hold, and a read cut short of what the chip has
/// pending stalled reception on the board.
const RX_BUF: usize = 40 * uwe5622::BLOCK_SIZE as usize;
/// How often [`Wifi::poll`] reads the FIFO without being asked.
const DRAIN_US: u64 = 100_000;
/// The gap between polls of an idle chip (see the Bluetooth note in
/// docs/uwe5622-protocol.md section 9).
const POLL_GAP_US: u64 = 1_000;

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
            tx: TxQueue::new(),
            backlog: Backlog::new(),
            link: Link::new(),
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

    fn stamp(&mut self) -> u32 {
        // The low 32 bits of the millisecond time, as Linux sends it; kept
        // rising so two commands in one millisecond still differ.
        let now = (timer::now_us() / 1000).to_le_bytes();
        let now = u32::from_le_bytes([now[0], now[1], now[2], now[3]]);
        self.last_stamp = now.max(self.last_stamp.wrapping_add(1));
        self.last_stamp
    }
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
