//! Bluetooth on the UWE5622: HCI over the chip's packet FIFO, as
//! docs/uwe5622-protocol.md section 8 describes.
//!
//! The controller lives in the same firmware as Wi-Fi, so it is up once
//! [`uwe5622::boot`] returns. HCI packets go out on channel 3 as H4 (a
//! packet-type byte, then the packet, then padding) and come back on
//! channel 17 as an H4 byte stream. Before standard HCI, the controller
//! needs three vendor commands: [`Bluetooth::vendor_init`].

use crate::bt_ini;
use crate::sdio::{self, Sdio};
use crate::{timer, uwe5622};

/// The transmit channel for HCI.
const CHANNEL_TX: u8 = 3;
/// The receive channel for HCI.
pub(crate) const CHANNEL_RX: u8 = 17;

/// H4 packet types.
pub mod h4 {
    /// An HCI command (host to controller).
    pub const COMMAND: u8 = 0x01;
    /// ACL data.
    pub const ACL: u8 = 0x02;
    /// SCO data.
    pub const SCO: u8 = 0x03;
    /// An HCI event (controller to host).
    pub const EVENT: u8 = 0x04;
}

/// HCI event codes the init code looks for.
pub(crate) mod event {
    pub const COMMAND_COMPLETE: u8 = 0x0E;
    pub const COMMAND_STATUS: u8 = 0x0F;
}

/// The vendor commands of the init, in the order they are sent.
pub(crate) const VENDOR_PSKEY: u16 = 0xFCA0;
pub(crate) const VENDOR_RF: u16 = 0xFCA2;
pub(crate) const VENDOR_ENABLE: u16 = 0xFCA1;
/// The enable command's parameters: mode 0 (dual: BR/EDR and LE), then
/// 1 = enable.
pub(crate) const ENABLE_DUAL: [u8; 3] = [0, 0, 1];

/// How long a command may take to complete.
pub(crate) const COMMAND_TIMEOUT_US: u64 = 5_000_000;
/// The largest H4 packet kept while it arrives: an ACL header and 1021
/// bytes of data, as Linux's tty path allows.
pub(crate) const MAX_H4: usize = 1026;

/// Why a Bluetooth operation failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// An SDIO transfer failed.
    Sdio(sdio::Error),
    /// A packet is too long for the FIFO.
    TooLong,
    /// A command got no Command Complete or Command Status in time.
    Timeout(u16),
    /// A command completed with a non-zero status.
    Status(u16, u8),
    /// A vendor-init `.ini` file is not as expected.
    Ini(bt_ini::Error),
}

impl From<sdio::Error> for Error {
    fn from(e: sdio::Error) -> Self {
        Self::Sdio(e)
    }
}

impl core::fmt::Display for Error {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        core::fmt::Debug::fmt(self, f)
    }
}

impl core::error::Error for Error {}

impl From<bt_ini::Error> for Error {
    fn from(e: bt_ini::Error) -> Self {
        Self::Ini(e)
    }
}

/// Cuts H4 packets out of the receive byte stream. A packet may arrive in
/// pieces, and one FIFO packet may hold several.
pub(crate) struct H4Stream {
    buf: [u8; MAX_H4],
    len: usize,
    /// Bytes dropped because they could not start a packet.
    pub(crate) dropped: usize,
}

impl H4Stream {
    pub(crate) const fn new() -> Self {
        Self {
            buf: [0; MAX_H4],
            len: 0,
            dropped: 0,
        }
    }

    /// Appends `data` and hands each complete packet, type byte first, to
    /// `on_packet`.
    pub(crate) fn feed(&mut self, mut data: &[u8], on_packet: &mut impl FnMut(&[u8])) {
        while !data.is_empty() {
            let take = data.len().min(self.buf.len() - self.len);
            self.buf[self.len..self.len + take].copy_from_slice(&data[..take]);
            self.len += take;
            data = &data[take..];
            self.drain(on_packet);
            if take == 0 {
                // A packet larger than the buffer: give up on it.
                self.dropped += self.len;
                self.len = 0;
            }
        }
    }

    fn drain(&mut self, on_packet: &mut impl FnMut(&[u8])) {
        let mut at = 0;
        while at < self.len {
            let rest = &self.buf[at..self.len];
            let size = match rest[0] {
                h4::EVENT if rest.len() >= 3 => Some(3 + usize::from(rest[2])),
                h4::ACL if rest.len() >= 5 => {
                    Some(5 + usize::from(u16::from_le_bytes([rest[3], rest[4]])))
                }
                h4::SCO if rest.len() >= 4 => Some(4 + usize::from(rest[3])),
                h4::EVENT | h4::ACL | h4::SCO => None,
                _ => {
                    self.dropped += 1;
                    at += 1;
                    continue;
                }
            };
            match size {
                Some(size) if size <= rest.len() => {
                    on_packet(&rest[..size]);
                    at += size;
                }
                // The rest of this packet is still to come.
                _ => break,
            }
        }
        self.buf.copy_within(at..self.len, 0);
        self.len -= at;
    }
}

/// The Bluetooth controller of a booted UWE5622.
pub struct Bluetooth {
    card: Sdio,
    rx: H4Stream,
    fifo: [u8; 6 * uwe5622::BLOCK_SIZE as usize],
}

impl Bluetooth {
    /// Takes the card [`uwe5622::boot`] returned.
    #[must_use]
    pub fn new(card: Sdio) -> Self {
        Self {
            card,
            rx: H4Stream::new(),
            fifo: [0; 6 * uwe5622::BLOCK_SIZE as usize],
        }
    }

    /// The card, for AT commands and other channels.
    pub fn card(&mut self) -> &mut Sdio {
        &mut self.card
    }

    /// Receive bytes dropped so far because they could not start an H4
    /// packet.
    #[must_use]
    pub fn dropped(&self) -> usize {
        self.rx.dropped
    }

    /// Sends an H4 packet of type `kind` (see [`h4`]): `packet` is the HCI
    /// packet without the type byte.
    ///
    /// # Errors
    ///
    /// If the transfer fails, or [`Error::TooLong`].
    pub fn send(&mut self, kind: u8, packet: &[u8]) -> Result<(), Error> {
        send_h4(&mut self.card, kind, packet)
    }

    /// Hands each HCI packet the controller has sent (type byte first) to
    /// `on_packet`. Packets on other channels are dropped.
    ///
    /// # Errors
    ///
    /// If a transfer fails.
    pub fn poll(&mut self, mut on_packet: impl FnMut(&[u8])) -> Result<(), Error> {
        let Self { card, rx, fifo } = self;
        uwe5622::poll(card, fifo, |packet| {
            if packet.channel == CHANNEL_RX {
                rx.feed(packet.payload, &mut on_packet);
            }
        })?;
        Ok(())
    }

    /// Hands each channel 17 payload, as the chip sent it, to `on_bytes`:
    /// raw H4 bytes, which may hold several HCI packets or part of one.
    ///
    /// # Errors
    ///
    /// If a transfer fails.
    pub fn poll_raw(&mut self, mut on_bytes: impl FnMut(&[u8])) -> Result<(), Error> {
        let Self { card, fifo, .. } = self;
        uwe5622::poll(card, fifo, |packet| {
            if packet.channel == CHANNEL_RX {
                on_bytes(packet.payload);
            }
        })?;
        Ok(())
    }

    /// Sends command `opcode` with `params` and waits up to 5 s for its
    /// Command Complete or Command Status, which it copies into `reply`
    /// (whole H4 packet) and returns. Other packets meanwhile go to
    /// `on_other`.
    ///
    /// # Errors
    ///
    /// [`Error::Timeout`] if no reply came, [`Error::Status`] if it has a
    /// non-zero status, or a transfer failure.
    pub fn command<'r>(
        &mut self,
        opcode: u16,
        params: &[u8],
        reply: &'r mut [u8; 258],
        mut on_other: impl FnMut(&[u8]),
    ) -> Result<&'r [u8], Error> {
        let mut packet = [0u8; 3 + 255];
        let [lo, hi] = opcode.to_le_bytes();
        let len = u8::try_from(params.len()).map_err(|_| Error::TooLong)?;
        packet[..3].copy_from_slice(&[lo, hi, len]);
        packet[3..3 + params.len()].copy_from_slice(params);
        self.send(h4::COMMAND, &packet[..3 + params.len()])?;

        let start = timer::now_us();
        let mut got = None;
        while timer::now_us() - start < COMMAND_TIMEOUT_US {
            self.poll(|p| match command_status(p, opcode) {
                Some(status) if got.is_none() => {
                    reply[..p.len()].copy_from_slice(p);
                    got = Some((p.len(), status));
                }
                _ => on_other(p),
            })?;
            if let Some((len, status)) = got {
                if status != 0 {
                    return Err(Error::Status(opcode, status));
                }
                return Ok(&reply[..len]);
            }
            timer::delay_us(1_000);
        }
        Err(Error::Timeout(opcode))
    }

    /// Configures and enables the controller: PSKEY from
    /// `bt_configure_pskey.ini`'s text with address `bd_addr` (least
    /// significant byte first), RF from `bt_configure_rf.ini`'s, then
    /// enable for BR/EDR and LE. Standard HCI works afterwards.
    ///
    /// # Errors
    ///
    /// If a file does not parse, or a command fails.
    pub fn vendor_init(
        &mut self,
        pskey_ini: &str,
        rf_ini: &str,
        bd_addr: [u8; 6],
        mut on_other: impl FnMut(&[u8]),
    ) -> Result<(), Error> {
        let pskey = bt_ini::pskey(pskey_ini, bd_addr)?;
        let rf = bt_ini::rf(rf_ini)?;
        let mut reply = [0u8; 258];
        self.command(VENDOR_PSKEY, &pskey, &mut reply, &mut on_other)?;
        self.command(VENDOR_RF, &rf, &mut reply, &mut on_other)?;
        self.command(VENDOR_ENABLE, &ENABLE_DUAL, &mut reply, &mut on_other)?;
        Ok(())
    }
}

/// Sends an H4 packet of type `kind` on the Bluetooth channel: `packet`
/// is the HCI packet without the type byte.
pub(crate) fn send_h4(card: &mut Sdio, kind: u8, packet: &[u8]) -> Result<(), Error> {
    let mut payload = [0u8; uwe5622::MAX_PAYLOAD];
    let n = 1 + packet.len();
    // Commands and ACL get 1 to 4 zero bytes, as Linux sends them.
    let len = match kind {
        h4::COMMAND | h4::ACL => n + 4 - n % 4,
        _ => n,
    };
    if len > payload.len() {
        return Err(Error::TooLong);
    }
    payload[0] = kind;
    payload[1..n].copy_from_slice(packet);
    uwe5622::send(card, CHANNEL_TX, &payload[..len])?;
    Ok(())
}

/// Whether H4 packet `p` (type byte first) answers command `opcode`: its
/// status if it is that command's Command Complete or Command Status.
pub(crate) fn command_status(p: &[u8], opcode: u16) -> Option<u8> {
    match p {
        // 04 0E len ncmd opcode(2) status ...
        [h4::EVENT, event::COMMAND_COMPLETE, _, _, a, b, rest @ ..]
            if u16::from_le_bytes([*a, *b]) == opcode =>
        {
            Some(rest.first().copied().unwrap_or(0))
        }
        // 04 0F len status ncmd opcode(2)
        [h4::EVENT, event::COMMAND_STATUS, _, status, _, a, b, ..]
            if u16::from_le_bytes([*a, *b]) == opcode =>
        {
            Some(*status)
        }
        _ => None,
    }
}

/// The length of the H4 packet that starts `p`, once its header is there;
/// 1 for a byte that is not an H4 type.
#[cfg(feature = "embedded-io")]
pub(crate) fn h4_len(p: &[u8]) -> Option<usize> {
    match *p.first()? {
        h4::COMMAND | h4::SCO => p.get(3).map(|&len| 4 + usize::from(len)),
        h4::ACL => p
            .get(3..5)
            .map(|n| 5 + usize::from(u16::from_le_bytes([n[0], n[1]]))),
        _ => Some(1),
    }
}

/// The controller as an H4 byte stream, for host stacks built on bt-hci
/// (such as bt-classic): what is written is cut into H4 packets and sent
/// on channel 3, and what channel 17 brings is read back byte for byte.
/// Run the vendor init on the [`Bluetooth`] first, then put the port in a
/// `RefCell` and read and write it through [`H4End`]s.
#[cfg(feature = "embedded-io")]
pub struct H4Port {
    bt: Bluetooth,
    tx: [u8; MAX_H4],
    tx_len: usize,
    rx: [u8; RX_QUEUE],
    rx_start: usize,
    rx_end: usize,
}

/// Bytes of received H4 data kept until the host reads them: more than one
/// FIFO read can bring.
#[cfg(feature = "embedded-io")]
const POLL_GAP_US: u64 = 1000;

#[cfg(feature = "embedded-io")]
const RX_QUEUE: usize = 8 * uwe5622::BLOCK_SIZE as usize;

#[cfg(feature = "embedded-io")]
impl H4Port {
    /// Wraps a controller that has had its vendor init.
    #[must_use]
    pub fn new(bt: Bluetooth) -> Self {
        Self {
            bt,
            tx: [0; MAX_H4],
            tx_len: 0,
            rx: [0; RX_QUEUE],
            rx_start: 0,
            rx_end: 0,
        }
    }

    /// The length of the H4 packet whose start is buffered, once its header
    /// is complete.
    fn tx_packet_len(&self) -> Option<usize> {
        h4_len(&self.tx[..self.tx_len])
    }

    /// Moves what the chip has sent into the receive queue.
    fn fill(&mut self) -> Result<(), Error> {
        let Self {
            bt,
            rx,
            rx_start,
            rx_end,
            ..
        } = self;
        if *rx_start == *rx_end {
            *rx_start = 0;
            *rx_end = 0;
        }
        let mut overflow = 0;
        bt.poll_raw(|bytes| {
            let room = rx.len() - *rx_end;
            let n = bytes.len().min(room);
            rx[*rx_end..*rx_end + n].copy_from_slice(&bytes[..n]);
            *rx_end += n;
            overflow += bytes.len() - n;
        })?;
        self.bt.rx.dropped += overflow;
        Ok(())
    }
}

#[cfg(feature = "embedded-io")]
impl embedded_io::Error for Error {
    fn kind(&self) -> embedded_io::ErrorKind {
        embedded_io::ErrorKind::Other
    }
}

#[cfg(feature = "embedded-io")]
impl H4Port {
    /// Copies received bytes into `buf`; 0 if the chip has sent nothing.
    fn read_now(&mut self, buf: &mut [u8]) -> Result<usize, Error> {
        if self.rx_start == self.rx_end {
            self.fill()?;
        }
        let n = buf.len().min(self.rx_end - self.rx_start);
        buf[..n].copy_from_slice(&self.rx[self.rx_start..self.rx_start + n]);
        self.rx_start += n;
        Ok(n)
    }

    /// Buffers `buf` and sends each H4 packet once it is complete.
    fn write_now(&mut self, buf: &[u8]) -> Result<usize, Error> {
        let mut used = 0;
        while used < buf.len() {
            let want = self.tx_packet_len().unwrap_or(self.tx_len + 1).min(MAX_H4);
            let take = (want - self.tx_len).min(buf.len() - used);
            self.tx[self.tx_len..self.tx_len + take].copy_from_slice(&buf[used..used + take]);
            self.tx_len += take;
            used += take;
            if let Some(len) = self.tx_packet_len()
                && self.tx_len >= len.min(MAX_H4)
            {
                let kind = self.tx[0];
                let result = match kind {
                    h4::COMMAND | h4::ACL | h4::SCO if len <= MAX_H4 => {
                        self.bt.send(kind, &self.tx[1..len])
                    }
                    h4::COMMAND | h4::ACL | h4::SCO => Err(Error::TooLong),
                    // Not an H4 type: drop the byte rather than send junk.
                    _ => Ok(()),
                };
                self.tx_len = 0;
                result?;
            }
        }
        Ok(used)
    }
}

/// One end of a shared [`H4Port`]. bt-hci's `SerialTransport` wants a
/// reader and a writer it can use at the same time; both ends borrow the
/// port only inside a call, never across an `.await`, so they can share it.
#[cfg(feature = "embedded-io")]
#[derive(Clone, Copy)]
pub struct H4End<'a>(pub &'a core::cell::RefCell<H4Port>);

#[cfg(feature = "embedded-io")]
impl embedded_io::ErrorType for H4End<'_> {
    type Error = Error;
}

#[cfg(feature = "embedded-io")]
impl embedded_io_async::Read for H4End<'_> {
    async fn read(&mut self, buf: &mut [u8]) -> Result<usize, Error> {
        if buf.is_empty() {
            return Ok(0);
        }
        loop {
            let n = self.0.borrow_mut().read_now(buf)?;
            if n > 0 {
                return Ok(n);
            }
            // Back-to-back polls of the interrupt register can lose
            // packets (see docs/uwe5622-protocol.md section 9).
            crate::timer::delay_us(POLL_GAP_US);
            YieldNow(false).await;
        }
    }
}

#[cfg(feature = "embedded-io")]
#[expect(
    clippy::unused_async_trait_impl,
    reason = "SDIO writes block; the trait is async for other transports"
)]
impl embedded_io_async::Write for H4End<'_> {
    async fn write(&mut self, buf: &[u8]) -> Result<usize, Error> {
        self.0.borrow_mut().write_now(buf)
    }

    async fn flush(&mut self) -> Result<(), Error> {
        Ok(())
    }
}

/// A future that is pending once, so a polling executor runs the other
/// tasks before this one tries again.
#[cfg(feature = "embedded-io")]
struct YieldNow(bool);

#[cfg(feature = "embedded-io")]
impl core::future::Future for YieldNow {
    type Output = ();

    fn poll(
        mut self: core::pin::Pin<&mut Self>,
        cx: &mut core::task::Context<'_>,
    ) -> core::task::Poll<()> {
        if self.0 {
            core::task::Poll::Ready(())
        } else {
            self.0 = true;
            cx.waker().wake_by_ref();
            core::task::Poll::Pending
        }
    }
}
