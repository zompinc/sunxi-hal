//! The UWE5622's Wi-Fi as an embassy-net device: a WPA2-PSK (or open)
//! access point whose Ethernet frames go to and from the IP stack.
//!
//! The same shape as embassy's `cyw43`: [`new`] returns the network device,
//! which goes to `embassy_net`, and a [`Runner`], which a task must run.
//! The runner boots the chip, starts the access point and then moves
//! frames; the device's link is down until the access point is up, so the
//! stack can be set up at once. The runner also runs the WPA2 4-way
//! handshake for each station, since the chip's firmware has no
//! authenticator.
//!
//! ```ignore
//! static STATE: StaticCell<uwe5622_net::State<16, 16>> = StaticCell::new();
//! let (device, runner) = uwe5622_net::new(STATE.init(State::new()), config);
//! spawner.spawn(wifi(runner).unwrap());
//! // `device` goes to embassy_net, as cyw43's NetDriver does.
//!
//! #[embassy_executor::task]
//! async fn wifi(runner: uwe5622_net::Runner<'static>) -> ! {
//!     runner.run().await
//! }
//! ```
//!
//! [`new_with_bluetooth`] also brings up the chip's Bluetooth controller
//! on the same runner, since both share the one SDIO bus, and returns its
//! HCI byte stream ([`Hci`]) for a bt-hci host such as bt-classic:
//!
//! ```ignore
//! let (device, hci, runner) = uwe5622_net::new_with_bluetooth(state, config, bluetooth);
//! let transport: SerialTransport<NoopRawMutex, _, _> = SerialTransport::new(hci, hci);
//! ```
//!
//! Bring-up takes about 3.5 s (the chip's boot and the WPA2 key), in steps
//! of a few milliseconds, so other tasks keep running meanwhile; USB
//! enumeration, for one, needs answers within milliseconds. The chip is
//! polled over SDIO: while the network is idle the runner looks every
//! millisecond.

use core::cell::RefCell;
use core::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use embassy_futures::select::{Either3, select3};
use embassy_net_driver_channel as ch;
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::pipe::Pipe;
use embassy_time::Timer;

use crate::timer;
use crate::uwe5622::{self, AtError, Boot, BootError, BootStep};
use crate::uwe5622_bt::{self, H4Stream, MAX_H4, h4};
use crate::uwe5622_wifi::{self, Error, MAX_FRAME, Message, Wifi, event, kind};
use crate::wifi_ini::Ini;
use wpa2_ap::{Authenticator, ETHERTYPE_EAPOL, GroupKey, MAX_MESSAGE, PmkJob, RSN_ELEMENT, Step};

/// The device for `embassy_net`.
pub type NetDriver<'a> = ch::Device<'a>;

/// The packet pool's buffer size `embassy_net` must use with this device
/// (its `StaticPool`'s first parameter): a whole Ethernet frame.
pub const RX_BUF_SIZE: usize = MAX_FRAME.next_multiple_of(RX_BUF_ALIGN);
/// The packet pool's buffer alignment (its `StaticPool`'s third parameter).
pub const RX_BUF_ALIGN: usize = 4;

/// Linux's world domain for 2.4 GHz: channels 1 - 13 at 40 MHz, 6 dBi,
/// 20 dBm. The `rules` for [`Config`] when no country is set.
pub const WORLD_2G: [u32; 7] = [2_402_000, 2_482_000, 40_000, 600, 2000, 0, 0];

/// Canada's 5 GHz band 1 (U-NII-1), channels 36 - 48, as Linux's
/// regulatory database gives it: 5150 - 5250 MHz at 80 MHz, 23 dBm,
/// indoors only. With [`WORLD_2G`] and country `*b"CA"`, the `rules` for a
/// 5 GHz access point; the world domain has no 5 GHz channel an access
/// point may start on.
pub const CA_5G_1: [u32; 7] = [5_150_000, 5_250_000, 80_000, 0, 2300, 0, 0];
/// Canada's 5 GHz band 3 (U-NII-3), channels 149 - 165: 5725 - 5850 MHz at
/// 80 MHz, 30 dBm.
pub const CA_5G_3: [u32; 7] = [5_725_000, 5_850_000, 80_000, 0, 3000, 0, 0];

/// How long to wait for an answer before an EAPOL message goes again.
const EAPOL_RETRY_US: u64 = 1_000_000;
/// The longest EAPOL frame kept from a station, with its Ethernet header.
const MAX_EAPOL: usize = 256;
/// An Ethernet header's length.
const ETH_HEADER: usize = 14;
/// 802.11 reason code 15: 4-way handshake timeout.
const REASON_HANDSHAKE: u16 = 15;
/// How many stations can be in a handshake or hold keys at once.
const STATIONS: usize = 8;
/// PBKDF2 rounds between yields: about 20 ms.
const PMK_ROUNDS_PER_STEP: u32 = 64;
/// How long the runner sleeps when nothing happened.
const IDLE_US: u64 = 1_000;

/// The access point to start.
pub struct Config<'a> {
    /// `wcnmodem.bin`, the chip's firmware.
    pub firmware: &'a [u8],
    /// The Wi-Fi calibration, from the `.ini` file ([`crate::wifi_ini::parse`]).
    pub ini: Ini,
    /// The network's name, at most 32 bytes.
    pub ssid: &'a [u8],
    /// The WPA2 passphrase (8 - 63 characters); `None` for an open network.
    pub passphrase: Option<&'a [u8]>,
    /// The channel: 1 - 13 on 2.4 GHz, or on 5 GHz one the `rules` allow
    /// an access point on, such as 36 - 48 or 149 - 165 (not the radar
    /// channels 52 - 144, which need radar detection). On 5 GHz stations
    /// join at 802.11ac rates, and Bluetooth has 2.4 GHz to itself.
    pub channel: u8,
    /// The regulatory country, such as `*b"00"` (world).
    pub country: [u8; 2],
    /// The country's rules, as Linux's regulatory database gives them:
    /// start and end in kHz, bandwidth in kHz, antenna gain in mBi, power
    /// in mBm, flags, DFS CAC time. [`WORLD_2G`] for the world domain.
    pub rules: &'a [[u32; 7]],
    /// Randomness for the WPA2 nonces and group key, such as a hardware
    /// RNG's output. The runner mixes in timings as well.
    pub seed: [u8; 32],
}

/// The channel between the runner and the stack. `N_RX` and `N_TX` frames
/// can wait each way.
pub struct State<const N_RX: usize, const N_TX: usize> {
    ch: ch::State<N_RX, N_TX>,
    bt: BtPipes,
}

impl<const N_RX: usize, const N_TX: usize> State<N_RX, N_TX> {
    /// An empty channel.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            ch: ch::State::new(),
            bt: BtPipes {
                rx: Pipe::new(),
                tx: Pipe::new(),
            },
        }
    }
}

impl<const N_RX: usize, const N_TX: usize> Default for State<N_RX, N_TX> {
    fn default() -> Self {
        Self::new()
    }
}

/// Returns the device for `embassy_net` and the runner that drives the
/// chip. Nothing touches the hardware before [`Runner::run`].
pub fn new<'a, const N_RX: usize, const N_TX: usize>(
    state: &'a mut State<N_RX, N_TX>,
    config: Config<'a>,
) -> (NetDriver<'a>, Runner<'a>) {
    let (ch, device) = ch::new(
        &mut state.ch,
        ch::driver::HardwareAddress::Ethernet([0; 6]),
        MAX_FRAME,
    );
    (
        device,
        Runner {
            ch,
            config,
            bt: None,
        },
    )
}

/// As [`new`], and also brings up the chip's Bluetooth controller: the
/// returned [`Hci`] is its H4 byte stream, for a bt-hci host such as
/// bt-classic (through `bt_hci_serial::SerialTransport`). Wi-Fi and
/// Bluetooth share the chip's one SDIO bus, so the runner serves both.
///
/// The controller is ready once the access point is up and the vendor
/// init is done (about 200 ms more); until then what the host writes
/// waits. If the runner has to boot the chip again, the controller starts
/// over from reset and the host must too: [`stats`]' `bt_resets` counts
/// those.
pub fn new_with_bluetooth<'a, const N_RX: usize, const N_TX: usize>(
    state: &'a mut State<N_RX, N_TX>,
    config: Config<'a>,
    bluetooth: Bluetooth<'a>,
) -> (NetDriver<'a>, Hci<'a>, Runner<'a>) {
    let State { ch: ch_state, bt } = state;
    let (ch, device) = ch::new(
        ch_state,
        ch::driver::HardwareAddress::Ethernet([0; 6]),
        MAX_FRAME,
    );
    let pipes: &'a BtPipes = bt;
    (
        device,
        Hci(pipes),
        Runner {
            ch,
            config,
            bt: Some((bluetooth, pipes)),
        },
    )
}

/// The Bluetooth controller's setup, for [`new_with_bluetooth`]: the
/// vendor init's `.ini` files and the address.
pub struct Bluetooth<'a> {
    /// `bt_configure_pskey.ini`'s text.
    pub pskey_ini: &'a str,
    /// `bt_configure_rf.ini`'s text.
    pub rf_ini: &'a str,
    /// The BD address, least significant byte first, as HCI has it.
    pub bd_addr: [u8; 6],
}

/// Received H4 bytes the host has not read yet: a few ACL packets.
const BT_RX: usize = 4096;
/// H4 bytes the host has written and the runner not sent yet.
const BT_TX: usize = 2048;

type BtPipe<const N: usize> = Pipe<CriticalSectionRawMutex, N>;

struct BtPipes {
    /// Controller to host.
    rx: BtPipe<BT_RX>,
    /// Host to controller.
    tx: BtPipe<BT_TX>,
}

/// The Bluetooth controller as an H4 byte stream (`embedded-io-async`
/// `Read` and `Write`). Copies are ends of the same stream, so one can
/// read while another writes.
#[derive(Clone, Copy)]
pub struct Hci<'a>(&'a BtPipes);

impl embedded_io_async::ErrorType for Hci<'_> {
    type Error = core::convert::Infallible;
}

impl embedded_io_async::Read for Hci<'_> {
    async fn read(&mut self, buf: &mut [u8]) -> Result<usize, Self::Error> {
        if buf.is_empty() {
            return Ok(0);
        }
        Ok(self.0.rx.read(buf).await)
    }
}

#[expect(
    clippy::unused_async_trait_impl,
    reason = "flush has nothing to wait for; write does"
)]
impl embedded_io_async::Write for Hci<'_> {
    async fn write(&mut self, buf: &[u8]) -> Result<usize, Self::Error> {
        if buf.is_empty() {
            return Ok(0);
        }
        Ok(self.0.tx.write(buf).await)
    }

    async fn flush(&mut self) -> Result<(), Self::Error> {
        Ok(())
    }
}

/// Drives the chip: see the module documentation.
pub struct Runner<'a> {
    ch: ch::Runner<'a>,
    config: Config<'a>,
    bt: Option<(Bluetooth<'a>, &'a BtPipes)>,
}

/// Counters for a program to log.
#[derive(Clone, Copy, Debug, Default)]
pub struct Stats {
    /// Frames passed to the stack.
    pub rx: u32,
    /// Frames received with no buffer free in the stack's pool.
    pub rx_dropped: u32,
    /// Frames sent.
    pub tx: u32,
    /// Frames the chip refused or failed to take.
    pub tx_dropped: u32,
    /// Stations that completed the WPA2 handshake.
    pub handshakes: u32,
    /// Stations turned away: a failed handshake, no WPA2-PSK with CCMP, or
    /// no room.
    pub rejected: u32,
    /// Bring-up failures; the runner tries again after each.
    pub failures: u32,
    /// Looks at the chip, and the microseconds they took in all.
    pub polls: u32,
    /// See `polls`.
    pub poll_us: u64,
    /// HCI packets from the controller passed to the host, and those
    /// dropped because the host had not read the earlier ones.
    pub bt_rx: u32,
    /// See `bt_rx`.
    pub bt_rx_dropped: u32,
    /// HCI packets sent to the controller.
    pub bt_tx: u32,
    /// Times the controller came up: 1, plus one for each time the runner
    /// booted the chip again.
    pub bt_resets: u32,
}

static RX: AtomicU32 = AtomicU32::new(0);
static RX_DROPPED: AtomicU32 = AtomicU32::new(0);
static TX: AtomicU32 = AtomicU32::new(0);
static TX_DROPPED: AtomicU32 = AtomicU32::new(0);
static HANDSHAKES: AtomicU32 = AtomicU32::new(0);
static REJECTED: AtomicU32 = AtomicU32::new(0);
static FAILURES: AtomicU32 = AtomicU32::new(0);
static POLLS: AtomicU32 = AtomicU32::new(0);
static POLL_US: AtomicU64 = AtomicU64::new(0);
static BT_RX_COUNT: AtomicU32 = AtomicU32::new(0);
static BT_RX_DROPPED: AtomicU32 = AtomicU32::new(0);
static BT_TX_COUNT: AtomicU32 = AtomicU32::new(0);
static BT_RESETS: AtomicU32 = AtomicU32::new(0);
/// The chip's MAC address in the low 48 bits, and bit 63 once it is known.
static ADDRESS: AtomicU64 = AtomicU64::new(0);
const ADDRESS_KNOWN: u64 = 1 << 63;

/// The access point's MAC address, once the runner has read it from the
/// chip (before the link goes up); `None` until then.
///
/// embassy-net keeps the address the device had when the interface was
/// added, and the runner only learns it after booting the chip, so set it
/// on the interface once the link is up:
///
/// ```ignore
/// iface.wait_link_up().await;
/// if let Some(mac) = uwe5622_net::hardware_address() {
///     iface.set_hardware_addr(HardwareAddress::Ethernet(EthernetAddress(mac)))?;
/// }
/// ```
#[must_use]
pub fn hardware_address() -> Option<[u8; 6]> {
    let v = ADDRESS.load(Ordering::Acquire);
    if v & ADDRESS_KNOWN == 0 {
        return None;
    }
    let b = v.to_le_bytes();
    Some([b[0], b[1], b[2], b[3], b[4], b[5]])
}

/// The counters so far.
#[must_use]
pub fn stats() -> Stats {
    Stats {
        rx: RX.load(Ordering::Relaxed),
        rx_dropped: RX_DROPPED.load(Ordering::Relaxed),
        tx: TX.load(Ordering::Relaxed),
        tx_dropped: TX_DROPPED.load(Ordering::Relaxed),
        handshakes: HANDSHAKES.load(Ordering::Relaxed),
        rejected: REJECTED.load(Ordering::Relaxed),
        failures: FAILURES.load(Ordering::Relaxed),
        polls: POLLS.load(Ordering::Relaxed),
        poll_us: POLL_US.load(Ordering::Relaxed),
        bt_rx: BT_RX_COUNT.load(Ordering::Relaxed),
        bt_rx_dropped: BT_RX_DROPPED.load(Ordering::Relaxed),
        bt_tx: BT_TX_COUNT.load(Ordering::Relaxed),
        bt_resets: BT_RESETS.load(Ordering::Relaxed),
    }
}

fn count(counter: &AtomicU32) {
    counter.fetch_add(1, Ordering::Relaxed);
}

/// Why bring-up failed.
#[derive(Clone, Copy, Debug)]
#[expect(dead_code, reason = "read only through Debug, for the log")]
enum Failure {
    Boot(BootError),
    At(AtError),
    Wifi(Error),
    Bluetooth(uwe5622_bt::Error),
}

impl From<uwe5622_bt::Error> for Failure {
    fn from(e: uwe5622_bt::Error) -> Self {
        Self::Bluetooth(e)
    }
}

impl From<AtError> for Failure {
    fn from(e: AtError) -> Self {
        Self::At(e)
    }
}

impl From<BootError> for Failure {
    fn from(e: BootError) -> Self {
        Self::Boot(e)
    }
}

impl From<Error> for Failure {
    fn from(e: Error) -> Self {
        Self::Wifi(e)
    }
}

impl Runner<'_> {
    /// Brings the access point up and serves it. If the chip fails, it
    /// boots it again.
    pub async fn run(mut self) -> ! {
        // The key depends only on the configuration: derive it once.
        let pmk = match self.config.passphrase {
            Some(passphrase) => Some(derive_pmk(passphrase, self.config.ssid).await),
            None => None,
        };
        loop {
            // The driver's buffers make this future about 50 KiB; it lives
            // in the task's static storage, so that costs no stack.
            #[expect(clippy::large_futures, reason = "static task storage")]
            let result = self.serve(pmk.as_ref()).await;
            self.ch.set_link_state(ch::driver::LinkState::Down);
            if let Err(e) = result {
                count(&FAILURES);
                warn(format_args!("uwe5622_net: {e:?}; starting again"));
            }
            Timer::after_millis(100).await;
        }
    }

    /// Boots the chip, starts the access point and moves frames until
    /// something fails.
    async fn serve(&mut self, pmk: Option<&[u8; 32]>) -> Result<(), Failure> {
        let mut card = boot(self.config.firmware).await?;
        // Until told otherwise the firmware sends its binary log, 1424
        // bytes every 17 ms, which the runner would only read and drop
        // (docs/uwe5622-protocol.md section 9). A few milliseconds.
        let mut buf = [0u8; 2 * uwe5622::BLOCK_SIZE as usize];
        let mut text = [0u8; 16];
        uwe5622::at(&mut card, "at+armlog=0", &mut buf, &mut text, |_| {})?;
        let mut wifi = Wifi::new(card);
        let c = &self.config;
        let info = wifi.bring_up(&c.ini, c.country, c.rules, |_| {}).await?;
        let ctx = wifi.open_ap(info.mac, |_| {}).await?;
        let mut rng = Rng::new(&c.seed);
        // The boot's length varies with the SDIO transfers: mix it in.
        rng.mix(&info.mac);
        rng.mix(&timer::ticks().to_le_bytes());
        let mut security = pmk.map(|pmk| {
            let mut key = [0u8; 16];
            key.copy_from_slice(&rng.generate()[..16]);
            Security {
                pmk: *pmk,
                group: GroupKey { index: 1, key },
                rng,
                handshakes: [const { None }; STATIONS],
            }
        });
        let rsn = security.as_ref().map(|_| &RSN_ELEMENT[..]);
        let mut template = [0u8; 192];
        let n = uwe5622_wifi::beacon(&mut template, info.mac, c.ssid, c.channel, rsn);
        wifi.start_ap(ctx, &template[..n], |_| {}).await?;
        if let Some(s) = &security {
            // The group key after START_AP, as hostapd installs it
            // (docs/uwe5622-protocol.md section 11.7.1).
            wifi.add_key(ctx, s.group.index, None, &s.group.key).await?;
            wifi.set_default_key(ctx, s.group.index).await?;
        }
        self.ch
            .set_hardware_address(ch::driver::HardwareAddress::Ethernet(info.mac));
        let mut b = [0u8; 8];
        b[..6].copy_from_slice(&info.mac);
        ADDRESS.store(u64::from_le_bytes(b) | ADDRESS_KNOWN, Ordering::Release);
        self.ch.set_link_state(ch::driver::LinkState::Up);
        let mut bt = match &self.bt {
            Some((setup, pipes)) => Some(BtLink::new(setup, pipes)?),
            None => None,
        };

        // Both of `receive`'s callbacks add to it.
        let events = RefCell::new(Events::default());
        loop {
            let mut busy = false;
            let mut bt_busy = false;
            let ch = &mut self.ch;
            let poll_start = timer::now_us();
            wifi.receive(
                |f| {
                    busy = true;
                    if f.eapol() {
                        events.borrow_mut().eapol(f.frame);
                    } else {
                        deliver(ch, f.frame);
                    }
                },
                |m| events.borrow_mut().note(&m),
                |p| {
                    if let Some(bt) = bt.as_mut()
                        && p.channel == uwe5622_bt::CHANNEL_RX
                    {
                        bt_busy = true;
                        bt.receive(p.payload);
                    }
                },
            )?;
            busy |= bt_busy;
            if let Some(bt) = bt.as_mut() {
                busy |= bt.run(wifi.card())?;
            }
            count(&POLLS);
            POLL_US.fetch_add(timer::now_us() - poll_start, Ordering::Relaxed);
            // Out of the cell: `run` waits for command replies.
            let noted = events.take();
            if let Some(security) = security.as_mut() {
                security.run(&mut wifi, ctx, info.mac, &noted).await?;
            }
            wifi.answer_addba(ctx, false).await?;

            // Send what the stack has, while the chip has credit for it,
            // in as few transfers as it fits.
            while wifi.credits().iter().any(|&c| c != 0) {
                let Some(frame) = self.ch.try_tx() else {
                    break;
                };
                busy = true;
                queue(&mut wifi, ctx, &frame).await?;
            }
            wifi.flush(ctx).await?;
            if busy {
                embassy_futures::yield_now().await;
                continue;
            }
            idle(&mut self.ch, &mut wifi, ctx, bt.as_mut()).await?;
        }
    }
}

/// Waits for the stack or the Bluetooth host to send, or for the next look
/// at the chip.
async fn idle(
    ch: &mut ch::Runner<'_>,
    wifi: &mut Wifi,
    ctx: u8,
    mut bt: Option<&mut BtLink<'_>>,
) -> Result<(), Failure> {
    let mut bytes = [0u8; 64];
    let pipes = bt.as_ref().filter(|bt| bt.ready()).map(|bt| bt.pipes);
    let host = async {
        match pipes {
            Some(pipes) => pipes.tx.read(&mut bytes).await,
            None => core::future::pending().await,
        }
    };
    match select3(ch.tx(), host, Timer::after_micros(IDLE_US)).await {
        Either3::First(frame) => send(wifi, ctx, &frame).await?,
        Either3::Second(n) => {
            if let Some(bt) = bt.as_mut() {
                bt.write(wifi.card(), &bytes[..n])?;
            }
        }
        Either3::Third(()) => {}
    }
    Ok(())
}

/// The Bluetooth side of the runner: the vendor init, then HCI packets
/// between the chip and the host's pipes.
struct BtLink<'a> {
    pipes: &'a BtPipes,
    /// The vendor init's commands; `step` is the next to complete, and
    /// `INIT_STEPS` once the controller is ready.
    pskey: [u8; crate::bt_ini::PSKEY_LEN],
    rf: [u8; crate::bt_ini::RF_LEN],
    step: usize,
    /// When the current init command went out.
    sent_us: Option<u64>,
    /// A failed init command: its opcode and status.
    failed: Option<(u16, u8)>,
    stream: H4Stream,
    /// The host's packet being gathered.
    out: [u8; MAX_H4],
    out_len: usize,
}

const INIT_STEPS: usize = 3;

impl<'a> BtLink<'a> {
    fn new(setup: &Bluetooth<'_>, pipes: &'a BtPipes) -> Result<Self, uwe5622_bt::Error> {
        // After a reboot of the chip, what the host wrote for the
        // controller that is gone means nothing to this one. The first
        // time, it is the host's first command, waiting for the init.
        if BT_RESETS.load(Ordering::Relaxed) > 0 {
            pipes.rx.clear();
            pipes.tx.clear();
        }
        Ok(Self {
            pipes,
            pskey: crate::bt_ini::pskey(setup.pskey_ini, setup.bd_addr)?,
            rf: crate::bt_ini::rf(setup.rf_ini)?,
            step: 0,
            sent_us: None,
            failed: None,
            stream: H4Stream::new(),
            out: [0; MAX_H4],
            out_len: 0,
        })
    }

    fn ready(&self) -> bool {
        self.step == INIT_STEPS
    }

    fn command(&self) -> (u16, &[u8]) {
        match self.step {
            0 => (uwe5622_bt::VENDOR_PSKEY, &self.pskey),
            1 => (uwe5622_bt::VENDOR_RF, &self.rf),
            _ => (uwe5622_bt::VENDOR_ENABLE, &uwe5622_bt::ENABLE_DUAL),
        }
    }

    /// Takes a channel 17 payload: during the init, the answers to its
    /// commands; then whole HCI packets for the host.
    fn receive(&mut self, payload: &[u8]) {
        let Self {
            pipes,
            step,
            sent_us,
            failed,
            stream,
            ..
        } = self;
        let opcode = match *step {
            0 => uwe5622_bt::VENDOR_PSKEY,
            1 => uwe5622_bt::VENDOR_RF,
            _ => uwe5622_bt::VENDOR_ENABLE,
        };
        stream.feed(payload, &mut |packet| {
            if *step < INIT_STEPS {
                match uwe5622_bt::command_status(packet, opcode) {
                    Some(0) => {
                        *step += 1;
                        *sent_us = None;
                    }
                    Some(status) => *failed = Some((opcode, status)),
                    None => {}
                }
                return;
            }
            // Whole packets or none, so the host's stream stays in step.
            if pipes.rx.free_capacity() >= packet.len() && pipes.rx.try_write(packet).is_ok() {
                count(&BT_RX_COUNT);
            } else {
                count(&BT_RX_DROPPED);
            }
        });
    }

    /// Sends the next init command when it is due, or the host's packets
    /// once the controller is ready. Whether it did anything.
    fn run(&mut self, card: &mut crate::sdio::Sdio) -> Result<bool, uwe5622_bt::Error> {
        if let Some((opcode, status)) = self.failed {
            return Err(uwe5622_bt::Error::Status(opcode, status));
        }
        if self.ready() {
            let mut bytes = [0u8; 256];
            let mut any = false;
            while let Ok(n) = self.pipes.tx.try_read(&mut bytes) {
                self.write(card, &bytes[..n])?;
                any = true;
            }
            return Ok(any);
        }
        let now = timer::now_us();
        match self.sent_us {
            Some(at) if now - at > uwe5622_bt::COMMAND_TIMEOUT_US => {
                Err(uwe5622_bt::Error::Timeout(self.command().0))
            }
            Some(_) => Ok(false),
            None => {
                let (opcode, params) = self.command();
                let mut packet = [0u8; 3 + 255];
                let [lo, hi] = opcode.to_le_bytes();
                let len = u8::try_from(params.len()).map_err(|_| uwe5622_bt::Error::TooLong)?;
                packet[..3].copy_from_slice(&[lo, hi, len]);
                packet[3..3 + params.len()].copy_from_slice(params);
                uwe5622_bt::send_h4(card, h4::COMMAND, &packet[..3 + params.len()])?;
                self.sent_us = Some(now);
                if self.step == INIT_STEPS - 1 {
                    // Counted when the enable goes out: from here on the
                    // host talks to a fresh controller.
                    count(&BT_RESETS);
                }
                Ok(true)
            }
        }
    }

    /// Gathers what the host wrote into H4 packets and sends each once it
    /// is whole.
    fn write(
        &mut self,
        card: &mut crate::sdio::Sdio,
        mut bytes: &[u8],
    ) -> Result<(), uwe5622_bt::Error> {
        while !bytes.is_empty() {
            let want = uwe5622_bt::h4_len(&self.out[..self.out_len])
                .unwrap_or(self.out_len + 1)
                .min(MAX_H4);
            let take = (want - self.out_len).min(bytes.len());
            self.out[self.out_len..self.out_len + take].copy_from_slice(&bytes[..take]);
            self.out_len += take;
            bytes = &bytes[take..];
            let Some(len) = uwe5622_bt::h4_len(&self.out[..self.out_len]) else {
                continue;
            };
            if self.out_len < len.min(MAX_H4) {
                continue;
            }
            let kind = self.out[0];
            self.out_len = 0;
            match kind {
                h4::COMMAND | h4::ACL | h4::SCO if len <= MAX_H4 => {
                    uwe5622_bt::send_h4(card, kind, &self.out[1..len])?;
                    count(&BT_TX_COUNT);
                }
                // Too long for the controller, or not an H4 type: drop it
                // rather than send junk.
                _ => {}
            }
        }
        Ok(())
    }
}

/// Boots the chip in steps, sleeping where it waits.
async fn boot(firmware: &[u8]) -> Result<crate::sdio::Sdio, BootError> {
    let mut boot = Boot::new(firmware);
    loop {
        match boot.step()? {
            BootStep::Ready(card) => return Ok(card),
            BootStep::Wait(us) => Timer::after_micros(u64::from(us)).await,
            BootStep::Next => embassy_futures::yield_now().await,
        }
    }
}

/// Derives the WPA2 key, yielding between steps.
async fn derive_pmk(passphrase: &[u8], ssid: &[u8]) -> [u8; 32] {
    let mut job = PmkJob::new(passphrase, ssid);
    loop {
        if let Some(pmk) = job.step(PMK_ROUNDS_PER_STEP) {
            return pmk;
        }
        embassy_futures::yield_now().await;
    }
}

/// Hands a received frame to the stack, or drops it if the pool is empty.
fn deliver(ch: &mut ch::Runner<'_>, frame: &[u8]) {
    let Some(mut buf) = ch.try_rx_buf() else {
        count(&RX_DROPPED);
        return;
    };
    if buf.capacity() < frame.len() {
        count(&RX_DROPPED);
        return;
    }
    buf.reserve(0);
    buf.set_len(frame.len());
    buf.copy_from_slice(frame);
    if ch.try_rx(buf).is_ok() {
        count(&RX);
    } else {
        count(&RX_DROPPED);
    }
}

async fn send(wifi: &mut Wifi, ctx: u8, frame: &[u8]) -> Result<(), Error> {
    queue(wifi, ctx, frame).await?;
    wifi.flush(ctx).await
}

/// Queues `frame` for the next [`Wifi::flush`], counting it as sent or
/// dropped.
async fn queue(wifi: &mut Wifi, ctx: u8, frame: &[u8]) -> Result<(), Error> {
    if wifi.queue_frame(ctx, frame).await? {
        count(&TX);
    } else {
        count(&TX_DROPPED);
    }
    Ok(())
}

#[cfg(feature = "log")]
fn warn(args: core::fmt::Arguments<'_>) {
    log::warn!("{args}");
}
#[cfg(not(feature = "log"))]
fn warn(_: core::fmt::Arguments<'_>) {}

/// Random numbers for nonces and the group key: IEEE 802.11's suggested
/// counter (section 12.7.5), a PRF of a secret and a count.
///
/// The secret starts from [`Config::seed`] (from [`crate::rng::Trng`] for
/// real randomness), and timer readings around events whose timing varies
/// (the firmware boot, stations joining) and the MAC address are mixed in.
struct Rng {
    key: [u8; 32],
    count: u64,
}

impl Rng {
    /// A generator seeded with `seed`.
    fn new(seed: &[u8]) -> Self {
        let mut rng = Self {
            key: [0; 32],
            count: 0,
        };
        rng.mix(seed);
        rng
    }

    /// Mixes `data` into the secret.
    fn mix(&mut self, data: &[u8]) {
        let old = self.key;
        wpa2_ap::prf(&old, b"Mix", &[data], &mut self.key);
    }

    /// 32 bytes, different on every call.
    fn generate(&mut self) -> [u8; 32] {
        let mut out = [0u8; 32];
        wpa2_ap::prf(
            &self.key,
            b"Init Counter",
            &[&self.count.to_le_bytes()],
            &mut out,
        );
        self.count += 1;
        out
    }
}

/// A station's handshake, and when its next message is due.
struct Pending {
    handshake: Authenticator,
    due_us: u64,
}

/// The WPA2 side of the access point.
struct Security {
    pmk: [u8; 32],
    group: GroupKey,
    rng: Rng,
    handshakes: [Option<Pending>; STATIONS],
}

impl Security {
    /// Starts a handshake for each station that joined, ends those of
    /// stations that left, answers EAPOL frames and sends messages again
    /// when they are due.
    async fn run(
        &mut self,
        wifi: &mut Wifi,
        ctx: u8,
        aa: [u8; 6],
        events: &Events,
    ) -> Result<(), Error> {
        let now = timer::now_us();
        let mut out = [0u8; ETH_HEADER + MAX_MESSAGE];
        for (joined, mac, ies) in events.stations() {
            let slot = self
                .handshakes
                .iter_mut()
                .find(|h| h.as_ref().is_some_and(|p| p.handshake.station() == mac));
            if let Some(slot) = slot {
                let had_keys = slot.as_ref().is_some_and(|p| p.handshake.done());
                *slot = None;
                if had_keys {
                    wifi.delete_key(ctx, 0, Some(mac)).await?;
                }
            }
            if !joined {
                continue;
            }
            self.rng.mix(&now.to_le_bytes());
            self.rng.mix(&mac);
            let Ok(handshake) = Authenticator::new(aa, mac, ies, self.rng.generate()) else {
                count(&REJECTED);
                wifi.del_station(ctx, mac, REASON_HANDSHAKE).await?;
                continue;
            };
            let Some(free) = self.handshakes.iter_mut().find(|h| h.is_none()) else {
                count(&REJECTED);
                wifi.del_station(ctx, mac, REASON_HANDSHAKE).await?;
                continue;
            };
            *free = Some(Pending {
                handshake,
                due_us: now,
            });
        }
        for frame in events.eapol_frames() {
            let Some(pending) = self
                .handshakes
                .iter_mut()
                .flatten()
                .find(|p| frame[6..12] == p.handshake.station())
            else {
                continue;
            };
            // A frame the handshake drops (malformed, unexpected, wrong
            // MIC) changes nothing: the next message goes out when due.
            let Ok(step) = pending.handshake.receive(
                &frame[ETH_HEADER..],
                &self.pmk,
                &self.group,
                &mut out[ETH_HEADER..],
            ) else {
                continue;
            };
            if matches!(step, Step::Send(_)) {
                pending.due_us = now + EAPOL_RETRY_US;
            }
            let mac = pending.handshake.station();
            self.act(wifi, ctx, aa, mac, step, &mut out).await?;
        }
        for i in 0..STATIONS {
            let Some(pending) = self.handshakes[i].as_mut() else {
                continue;
            };
            let mac = pending.handshake.station();
            // Message 1 waits for the station's LUT index: without it the
            // frame cannot be sent (docs/uwe5622-protocol.md 11.6.2).
            if pending.handshake.done() || now < pending.due_us || wifi.station_lut(mac).is_none() {
                continue;
            }
            pending.due_us = now + EAPOL_RETRY_US;
            let Some(step) = pending
                .handshake
                .transmit(&self.group, &mut out[ETH_HEADER..])
            else {
                continue;
            };
            self.act(wifi, ctx, aa, mac, step, &mut out).await?;
        }
        Ok(())
    }

    /// Does what a handshake step asks. A message to send is in `out`
    /// after room for its Ethernet header, which this fills in.
    async fn act(
        &mut self,
        wifi: &mut Wifi,
        ctx: u8,
        aa: [u8; 6],
        mac: [u8; 6],
        step: Step,
        out: &mut [u8],
    ) -> Result<(), Error> {
        match step {
            Step::Send(n) => {
                out[..6].copy_from_slice(&mac);
                out[6..12].copy_from_slice(&aa);
                out[12..ETH_HEADER].copy_from_slice(&ETHERTYPE_EAPOL.to_be_bytes());
                send(wifi, ctx, &out[..ETH_HEADER + n]).await?;
            }
            Step::Install(tk) => {
                wifi.add_key(ctx, 0, Some(mac), &tk).await?;
                count(&HANDSHAKES);
            }
            Step::Fail(_) => {
                count(&REJECTED);
                wifi.del_station(ctx, mac, REASON_HANDSHAKE).await?;
                for h in &mut self.handshakes {
                    if h.as_ref().is_some_and(|p| p.handshake.station() == mac) {
                        *h = None;
                    }
                }
            }
        }
        Ok(())
    }
}

/// The most of a station's association IEs kept. The handshake needs the
/// RSN element wherever it is: a T90 Android tablet sends 230 bytes of
/// IEs, with the RSN element after byte 128.
const MAX_IES: usize = 512;

/// Station joins and leaves, and EAPOL frames, from one round of
/// [`Wifi::receive`], for [`Security::run`] once the round is over.
#[derive(Default)]
struct Events {
    /// Joined (true) or left, the station, its association IEs.
    stations: List<(bool, [u8; 6], [u8; MAX_IES], usize), 4>,
    eapol: List<([u8; MAX_EAPOL], usize), 4>,
}

impl Events {
    fn note(&mut self, m: &Message<'_>) {
        let p = m.payload();
        if m.kind != kind::EVENT || m.id != event::NEW_STATION || p.len() < 9 {
            return;
        }
        let mut mac = [0u8; 6];
        mac.copy_from_slice(&p[1..7]);
        let len = usize::from(u16::from_le_bytes([p[7], p[8]]));
        let ies = &p[9..p.len().min(9 + len)];
        let mut copy = [0u8; MAX_IES];
        let n = ies.len().min(copy.len());
        copy[..n].copy_from_slice(&ies[..n]);
        self.stations.push((p[0] == 1, mac, copy, n));
    }

    fn eapol(&mut self, frame: &[u8]) {
        let mut copy = [0u8; MAX_EAPOL];
        let n = frame.len().min(copy.len());
        copy[..n].copy_from_slice(&frame[..n]);
        self.eapol.push((copy, n));
    }

    fn stations(&self) -> impl Iterator<Item = (bool, [u8; 6], &[u8])> {
        self.stations
            .iter()
            .map(|(joined, mac, ies, n)| (*joined, *mac, &ies[..*n]))
    }

    fn eapol_frames(&self) -> impl Iterator<Item = &[u8]> {
        self.eapol.iter().map(|(frame, n)| &frame[..*n])
    }
}

/// A short fixed-capacity list, so the crate needs no allocator. A push
/// to a full list is dropped: a station's join is then missed, and an
/// EAPOL frame comes again when the other side retries.
struct List<T, const N: usize> {
    items: [Option<T>; N],
    len: usize,
}

impl<T, const N: usize> Default for List<T, N> {
    fn default() -> Self {
        Self {
            items: [const { None }; N],
            len: 0,
        }
    }
}

impl<T, const N: usize> List<T, N> {
    fn push(&mut self, item: T) {
        if self.len < N {
            self.items[self.len] = Some(item);
            self.len += 1;
        }
    }

    fn iter(&self) -> impl Iterator<Item = &T> {
        self.items[..self.len].iter().flatten()
    }
}
