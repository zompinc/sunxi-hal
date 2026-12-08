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
//! Bring-up takes about 3.5 s (the chip's boot and the WPA2 key), in steps
//! of a few milliseconds, so other tasks keep running meanwhile; USB
//! enumeration, for one, needs answers within milliseconds. The chip is
//! polled over SDIO: while the network is idle the runner looks every
//! millisecond.

use core::cell::RefCell;
use core::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use embassy_futures::select::{Either, select};
use embassy_net_driver_channel as ch;
use embassy_time::Timer;

use crate::timer;
use crate::uwe5622::{self, AtError, Boot, BootError, BootStep};
use crate::uwe5622_wifi::{self, Error, MAX_FRAME, Message, Wifi, event, kind};
use crate::wifi_ini::Ini;
use crate::wpa2::{self, GroupKey, Handshake, PmkJob, Rng, Step};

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

/// How long to wait for an answer before an EAPOL message goes again.
const EAPOL_RETRY_US: u64 = 1_000_000;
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
    /// The 2.4 GHz channel, 1 - 13.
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
}

impl<const N_RX: usize, const N_TX: usize> State<N_RX, N_TX> {
    /// An empty channel.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            ch: ch::State::new(),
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
    (device, Runner { ch, config })
}

/// Drives the chip: see the module documentation.
pub struct Runner<'a> {
    ch: ch::Runner<'a>,
    config: Config<'a>,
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
        let info = wifi.bring_up(&c.ini, c.country, c.rules, |_| {})?;
        let ctx = wifi.open_ap(info.mac, |_| {})?;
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
        let rsn = security.as_ref().map(|_| &wpa2::RSN_ELEMENT[..]);
        let mut template = [0u8; 192];
        let n = uwe5622_wifi::beacon(&mut template, info.mac, c.ssid, c.channel, rsn);
        wifi.start_ap(ctx, &template[..n], |_| {})?;
        if let Some(s) = &security {
            // The group key after START_AP, as hostapd installs it
            // (docs/uwe5622-protocol.md section 11.7.1).
            wifi.add_key(ctx, s.group.index, None, &s.group.key)?;
            wifi.set_default_key(ctx, s.group.index)?;
        }
        self.ch
            .set_hardware_address(ch::driver::HardwareAddress::Ethernet(info.mac));
        self.ch.set_link_state(ch::driver::LinkState::Up);

        // Both of `receive`'s callbacks add to it.
        let events = RefCell::new(Events::default());
        loop {
            let mut busy = false;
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
                |_| {},
            )?;
            count(&POLLS);
            POLL_US.fetch_add(timer::now_us() - poll_start, Ordering::Relaxed);
            if let Some(security) = security.as_mut() {
                security.run(&mut wifi, ctx, info.mac, &events.borrow())?;
            }
            events.borrow_mut().clear();
            wifi.answer_addba(ctx, false)?;

            // Send what the stack has, while the chip has credit for it.
            while wifi.credits().iter().any(|&c| c != 0) {
                let Some(frame) = self.ch.try_tx() else {
                    break;
                };
                busy = true;
                send(&mut wifi, ctx, &frame)?;
            }
            if busy {
                embassy_futures::yield_now().await;
                continue;
            }
            // Idle: wait for the stack to send, or for the next look at the
            // chip.
            let wait = select(self.ch.tx(), Timer::after_micros(IDLE_US)).await;
            if let Either::First(frame) = wait {
                send(&mut wifi, ctx, &frame)?;
            }
        }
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

fn send(wifi: &mut Wifi, ctx: u8, frame: &[u8]) -> Result<(), Error> {
    if wifi.send_frame(ctx, frame)? {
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

/// A station's handshake, and when its next message is due.
struct Pending {
    handshake: Handshake,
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
    fn run(&mut self, wifi: &mut Wifi, ctx: u8, aa: [u8; 6], events: &Events) -> Result<(), Error> {
        let now = timer::now_us();
        let mut out = [0u8; wpa2::MAX_EAPOL];
        for (joined, mac, ies) in events.stations() {
            let slot = self
                .handshakes
                .iter_mut()
                .find(|h| h.as_ref().is_some_and(|p| p.handshake.station() == mac));
            if let Some(slot) = slot {
                let had_keys = slot.as_ref().is_some_and(|p| p.handshake.done());
                *slot = None;
                if had_keys {
                    wifi.delete_key(ctx, 0, Some(mac))?;
                }
            }
            if !joined {
                continue;
            }
            self.rng.mix(&now.to_le_bytes());
            self.rng.mix(&mac);
            let Some(handshake) = Handshake::new(aa, mac, ies, self.rng.generate()) else {
                count(&REJECTED);
                wifi.del_station(ctx, mac, REASON_HANDSHAKE)?;
                continue;
            };
            let Some(free) = self.handshakes.iter_mut().find(|h| h.is_none()) else {
                count(&REJECTED);
                wifi.del_station(ctx, mac, REASON_HANDSHAKE)?;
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
            let step = pending
                .handshake
                .receive(frame, &self.pmk, &self.group, &mut out);
            if matches!(step, Step::Send(_)) {
                pending.due_us = now + EAPOL_RETRY_US;
            }
            let mac = pending.handshake.station();
            self.act(wifi, ctx, mac, step, &out)?;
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
            let step = pending.handshake.resend(&self.group, &mut out);
            self.act(wifi, ctx, mac, step, &out)?;
        }
        Ok(())
    }

    /// Does what a handshake step asks.
    fn act(
        &mut self,
        wifi: &mut Wifi,
        ctx: u8,
        mac: [u8; 6],
        step: Step,
        out: &[u8],
    ) -> Result<(), Error> {
        match step {
            Step::Nothing => {}
            Step::Send(n) => send(wifi, ctx, &out[..n])?,
            Step::Install(tk) => {
                wifi.add_key(ctx, 0, Some(mac), &tk)?;
                count(&HANDSHAKES);
            }
            Step::Fail => {
                count(&REJECTED);
                wifi.del_station(ctx, mac, REASON_HANDSHAKE)?;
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

/// Station joins and leaves, and EAPOL frames, from one round of
/// [`Wifi::receive`], for [`Security::run`] once the round is over.
#[derive(Default)]
struct Events {
    /// Joined (true) or left, the station, its association IEs.
    stations: List<(bool, [u8; 6], [u8; 128], usize), 4>,
    eapol: List<([u8; wpa2::MAX_EAPOL], usize), 4>,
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
        let mut copy = [0u8; 128];
        let n = ies.len().min(copy.len());
        copy[..n].copy_from_slice(&ies[..n]);
        self.stations.push((p[0] == 1, mac, copy, n));
    }

    fn eapol(&mut self, frame: &[u8]) {
        let mut copy = [0u8; wpa2::MAX_EAPOL];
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

    fn clear(&mut self) {
        self.stations.clear();
        self.eapol.clear();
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

    fn clear(&mut self) {
        self.items.iter_mut().for_each(|i| *i = None);
        self.len = 0;
    }
}
