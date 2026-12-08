//! IP over the UWE5622's Wi-Fi access point: starts the network `sunxi-hal`
//! (WPA2-PSK with passphrase [`PASSPHRASE`], or open if that is `None`),
//! then runs smoltcp on it at 10.0.0.1 with a small DHCP server, so a phone
//! that joins gets an address and can ping the board. For throughput tests,
//! TCP port 5001 takes and discards whatever a client sends, and port 5002
//! sends to a client as fast as it can; the board logs the rates.
//!
//! sunxi-run must put the firmware and the Wi-Fi `.ini` file in DRAM:
//!
//! ```text
//! cargo run --release --bin wifi-ip -- \
//!     --data 0x41000000=artifacts/uwe5622/wcnmodem.bin \
//!     --data 0x41200000=artifacts/uwe5622/wifi_2355b001_1ant.ini
//! ```

#![no_std]
#![no_main]

use core::fmt::Write;
use core::slice;
use smoltcp::iface::{Config, Interface, SocketSet, SocketStorage};
use smoltcp::phy::{self, DeviceCapabilities, Medium};
use smoltcp::socket::{tcp, udp};
use smoltcp::time::Instant;
use smoltcp::wire::{EthernetAddress, IpAddress, IpCidr, Ipv4Address};
use sunxi_hal::uwe5622_wifi::{self, Error, MAX_FRAME, Message, Wifi, event, kind};
use sunxi_hal::wpa2::{self, GroupKey, Handshake, Rng, Step};
use sunxi_hal::{block_on, memlog::MemLog, mmu, timer, uwe5622, watchdog, wifi_ini};

sunxi_hal::entry!(main);

/// Where sunxi-run's `--data` puts each file: its length, then its bytes.
const FIRMWARE: usize = 0x4100_0000;
const WIFI_INI: usize = 0x4120_0000;

const SSID: &[u8] = b"sunxi-hal";
/// The network's WPA2 passphrase; `None` for an open network.
const PASSPHRASE: Option<&[u8]> = Some(b"sunxi-hal-wpa2");
/// How long to wait for an answer before an EAPOL message goes again.
const EAPOL_RETRY_US: u64 = 1_000_000;
/// 802.11 reason code 15: 4-way handshake timeout.
const REASON_HANDSHAKE: u16 = 15;
const CHANNEL: u8 = 6;
/// The board's address; stations get 10.0.0.2 and up.
const AP_IP: Ipv4Address = Ipv4Address::new(10, 0, 0, 1);
/// How many stations get an address.
const LEASES: usize = 8;
const LEASE_SECONDS: u32 = 3600;
/// The throughput test ports: a sink that discards, a source that sends.
const SINK_PORT: u16 = 5001;
const SOURCE_PORT: u16 = 5002;
/// Each test socket's buffer in the direction that carries the data.
const TCP_BUF: usize = 65_535;
/// How often a running test logs its rate.
const RATE_REPORT_US: u64 = 5_000_000;

/// Linux's world domain for 2.4 GHz: channels 1 - 13 at 40 MHz, 6 dBi,
/// 20 dBm.
const WORLD_2G: [u32; 7] = [2_402_000, 2_482_000, 40_000, 600, 2000, 0, 0];

fn main() -> ! {
    mmu::enable();
    watchdog::start(16_000);
    timer::init();
    let mut log = MemLog::new();
    writeln!(log, "\nsunxi-hal {} wifi-ip", env!("FIRMWARE_VERSION")).ok();
    if let Err(e) = run(&mut log) {
        writeln!(log, "WIFI IP FAILED: {e:?}").ok();
    }
    loop {
        watchdog::feed();
    }
}

#[expect(
    clippy::large_stack_arrays,
    reason = "programs run from DRAM with megabytes of stack"
)]
fn run(log: &mut MemLog) -> Result<(), Error> {
    let Some((mut wifi, ctx, mac, mut security)) = start(log)? else {
        return Ok(());
    };
    let events = core::cell::RefCell::new(Events::default());
    let mut queue = RxQueue::new();
    let mut device = Link {
        wifi: &mut wifi,
        ctx,
        queue: &mut queue,
        dropped: 0,
    };
    let now = || Instant::from_micros(i64::try_from(timer::now_us()).unwrap_or(i64::MAX));
    let mut config = Config::new(EthernetAddress(mac).into());
    config.random_seed = timer::ticks();
    let mut iface = Interface::new(config, &mut device, now());
    iface.update_ip_addrs(|addrs| {
        addrs.push(IpCidr::new(IpAddress::Ipv4(AP_IP), 24)).ok();
    });

    let mut rx_meta = [udp::PacketMetadata::EMPTY; 4];
    let mut rx_data = [0u8; 2048];
    let mut tx_meta = [udp::PacketMetadata::EMPTY; 4];
    let mut tx_data = [0u8; 2048];
    let mut dhcp_socket = udp::Socket::new(
        udp::PacketBuffer::new(&mut rx_meta[..], &mut rx_data[..]),
        udp::PacketBuffer::new(&mut tx_meta[..], &mut tx_data[..]),
    );
    dhcp_socket.bind(67).ok();
    let mut sink_rx = [0u8; TCP_BUF];
    let mut sink_tx = [0u8; 256];
    let mut source_rx = [0u8; 256];
    let mut source_tx = [0u8; TCP_BUF];
    let mut storage = [SocketStorage::EMPTY; 3];
    let mut sockets = SocketSet::new(&mut storage[..]);
    let dhcp = sockets.add(dhcp_socket);
    let sink = sockets.add(tcp::Socket::new(
        tcp::SocketBuffer::new(&mut sink_rx[..]),
        tcp::SocketBuffer::new(&mut sink_tx[..]),
    ));
    let source = sockets.add(tcp::Socket::new(
        tcp::SocketBuffer::new(&mut source_rx[..]),
        tcp::SocketBuffer::new(&mut source_tx[..]),
    ));
    let mut sink_rate = Rate::new("sink");
    let mut source_rate = Rate::new("source");

    let mut leases = [None::<[u8; 6]>; LEASES];
    let mut last_beat = timer::now_us();
    let mut received = 0u32;
    let mut rx_full = 0u32;
    let mut stats = LoopStats::default();
    loop {
        watchdog::feed();
        let pass_start = timer::now_us();
        let before = received;
        let Link { wifi, queue, .. } = &mut device;
        wifi.receive(
            |f| {
                received += 1;
                trace("rx", f.frame, f.flags);
                if f.frame.len() >= 14 && f.frame[12..14] == wpa2::ETHERTYPE_EAPOL.to_be_bytes() {
                    events.borrow_mut().eapol(f.frame);
                } else if !queue.push(f.frame) {
                    rx_full += 1;
                }
            },
            |m| {
                events.borrow_mut().note(&m);
                report(&mut MemLog::steal(), m);
            },
            log_packet,
        )?;
        if let Some(security) = security.as_mut() {
            security.run(device.wifi, ctx, mac, &events.borrow(), log)?;
        }
        events.borrow_mut().clear();
        block_on(device.wifi.answer_addba(ctx, false))?;
        if device.wifi.last_status() != 0 {
            writeln!(log, "last command status {}", device.wifi.last_status()).ok();
        }

        let received_us = timer::now_us();
        iface.poll(now(), &mut device, &mut sockets);

        serve_dhcp(sockets.get_mut::<udp::Socket>(dhcp), &mut leases, log);
        serve_sink(sockets.get_mut::<tcp::Socket>(sink), &mut sink_rate, log);
        serve_source(
            sockets.get_mut::<tcp::Socket>(source),
            &mut source_rate,
            log,
        );
        iface.poll(now(), &mut device, &mut sockets);

        let now_us = timer::now_us();
        stats.add(received_us - pass_start, now_us - received_us, now_us, log);
        if now_us - last_beat >= 10_000_000 {
            heartbeat(device.wifi, now_us, received, rx_full, device.dropped, log);
            last_beat = now_us;
        }
        // Rest only when nothing arrived and nothing is being sent.
        if received == before && !source_rate.active {
            timer::delay_us(1_000);
        }
    }
}

/// The AP, its ctx and MAC, and its WPA2 state if it has a passphrase.
type Started = (Wifi, u8, [u8; 6], Option<Security>);

/// Boots the chip and starts the AP, or `None` if the firmware did not
/// boot.
fn start(log: &mut MemLog) -> Result<Option<Started>, Error> {
    let mut rng = Rng::new(&timer::ticks().to_le_bytes());
    let card = match uwe5622::boot(data(FIRMWARE), watchdog::feed) {
        Ok(card) => card,
        Err(e) => {
            writeln!(log, "WIFI IP FAILED: boot {e:?}").ok();
            return Ok(None);
        }
    };
    let mut wifi = Wifi::new(card);
    let mut buf = [0u8; 2 * uwe5622::BLOCK_SIZE as usize];
    let mut text = [0u8; 128];
    if let Err(e) = uwe5622::at(wifi.card(), "at+armlog=0", &mut buf, &mut text, |_| {}) {
        writeln!(log, "at+armlog=0: {e:?}").ok();
    }
    let ini = wifi_ini::parse(core::str::from_utf8(data(WIFI_INI)).unwrap_or(""));
    let info = block_on(wifi.bring_up(&ini, *b"00", &[WORLD_2G], |_| {}))?;
    let ctx = block_on(wifi.open_ap(info.mac, |_| {}))?;
    // The boot's length varies with the SDIO transfers: mix it in.
    rng.mix(&info.mac);
    rng.mix(&timer::ticks().to_le_bytes());
    let security = PASSPHRASE.map(|passphrase| {
        let started = timer::now_us();
        let pmk = wpa2::pmk(passphrase, SSID, watchdog::feed);
        writeln!(log, "PSK in {} ms", (timer::now_us() - started) / 1000).ok();
        let mut key = [0u8; 16];
        key.copy_from_slice(&rng.generate()[..16]);
        Security {
            pmk,
            group: GroupKey { index: 1, key },
            rng,
            handshakes: [const { None }; STATIONS],
        }
    });
    let rsn = security.as_ref().map(|_| &wpa2::RSN_ELEMENT[..]);
    let mut template = [0u8; 192];
    let n = uwe5622_wifi::beacon(&mut template, info.mac, SSID, CHANNEL, rsn);
    block_on(wifi.start_ap(ctx, &template[..n], |_| {}))?;
    if let Some(s) = &security {
        // The group key after START_AP, as hostapd installs it
        // (docs/uwe5622-protocol.md section 11.7.1).
        block_on(wifi.add_key(ctx, s.group.index, None, &s.group.key))?;
        block_on(wifi.set_default_key(ctx, s.group.index))?;
    }
    let m = info.mac;
    writeln!(
        log,
        "WIFI AP READY: {} network sunxi-hal on channel {CHANNEL}, {AP_IP} at {:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}",
        if security.is_some() { "WPA2" } else { "open" },
        m[0], m[1], m[2], m[3], m[4], m[5]
    )
    .ok();
    Ok(Some((wifi, ctx, info.mac, security)))
}

/// How many stations can be in a handshake or hold keys at once.
const STATIONS: usize = 8;

/// A station's handshake, and when its next message is due.
struct Pending {
    handshake: Handshake,
    due_us: u64,
}

/// The WPA2 side of the AP.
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
    fn run(
        &mut self,
        wifi: &mut Wifi,
        ctx: u8,
        aa: [u8; 6],
        events: &Events,
        log: &mut MemLog,
    ) -> Result<(), Error> {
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
                    block_on(wifi.delete_key(ctx, 0, Some(mac)))?;
                }
            }
            if !joined {
                continue;
            }
            self.rng.mix(&now.to_le_bytes());
            self.rng.mix(&mac);
            let Some(handshake) = Handshake::new(aa, mac, ies, self.rng.generate()) else {
                writeln!(log, "station {} offers no WPA2-PSK with CCMP", Mac(mac)).ok();
                block_on(wifi.del_station(ctx, mac, REASON_HANDSHAKE))?;
                continue;
            };
            let Some(free) = self.handshakes.iter_mut().find(|h| h.is_none()) else {
                writeln!(log, "station {}: too many stations", Mac(mac)).ok();
                block_on(wifi.del_station(ctx, mac, REASON_HANDSHAKE))?;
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
            self.act(wifi, ctx, mac, step, &out, log)?;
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
            self.act(wifi, ctx, mac, step, &out, log)?;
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
        log: &mut MemLog,
    ) -> Result<(), Error> {
        match step {
            Step::Nothing => {}
            Step::Send(n) => {
                if !block_on(wifi.send_frame(ctx, &out[..n]))? {
                    writeln!(log, "station {}: EAPOL not sent", Mac(mac)).ok();
                }
            }
            Step::Install(tk) => {
                block_on(wifi.add_key(ctx, 0, Some(mac), &tk))?;
                writeln!(log, "station {} has its WPA2 keys", Mac(mac)).ok();
            }
            Step::Fail => {
                writeln!(log, "station {}: WPA2 handshake failed", Mac(mac)).ok();
                block_on(wifi.del_station(ctx, mac, REASON_HANDSHAKE))?;
                self.handshakes.iter_mut().for_each(|h| {
                    if h.as_ref().is_some_and(|p| p.handshake.station() == mac) {
                        *h = None;
                    }
                });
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
    stations: heapless_list::List<(bool, [u8; 6], [u8; 128], usize), 4>,
    eapol: heapless_list::List<([u8; wpa2::MAX_EAPOL], usize), 4>,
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
        if !self.stations.push((p[0] == 1, mac, copy, n)) {
            writeln!(MemLog::steal(), "station event dropped").ok();
        }
    }

    fn eapol(&mut self, frame: &[u8]) {
        let mut copy = [0u8; wpa2::MAX_EAPOL];
        let n = frame.len().min(copy.len());
        copy[..n].copy_from_slice(&frame[..n]);
        if !self.eapol.push((copy, n)) {
            writeln!(MemLog::steal(), "EAPOL frame dropped").ok();
        }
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

/// A short fixed-capacity list, so this program needs no allocator.
mod heapless_list {
    pub struct List<T, const N: usize> {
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
        pub fn push(&mut self, item: T) -> bool {
            if self.len == N {
                return false;
            }
            self.items[self.len] = Some(item);
            self.len += 1;
            true
        }

        pub fn iter(&self) -> impl Iterator<Item = &T> {
            self.items[..self.len].iter().flatten()
        }

        pub fn clear(&mut self) {
            self.items.iter_mut().for_each(|i| *i = None);
            self.len = 0;
        }
    }
}

/// A MAC address as `aa:bb:cc:dd:ee:ff`.
struct Mac([u8; 6]);

impl core::fmt::Display for Mac {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let m = self.0;
        write!(
            f,
            "{:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}",
            m[0], m[1], m[2], m[3], m[4], m[5]
        )
    }
}

/// Logs a packet on a channel that is not Wi-Fi's: firmware assert text,
/// mostly, as the ARM log is off.
fn log_packet(p: uwe5622::Packet<'_>) {
    let text = core::str::from_utf8(p.payload).unwrap_or("(not text)");
    writeln!(
        MemLog::steal(),
        "channel {} packet, {} bytes: {}",
        p.channel,
        p.payload.len(),
        text.trim_end_matches('\0')
    )
    .ok();
}

/// Answers the DHCP requests waiting on `socket`.
fn serve_dhcp(
    socket: &mut udp::Socket<'_>,
    leases: &mut [Option<[u8; 6]>; LEASES],
    log: &mut MemLog,
) {
    let mut request = [0u8; 576];
    while let Ok((len, _)) = socket.recv_slice(&mut request) {
        let mut answer = [0u8; 300];
        if let Some((n, kind, ip)) = dhcp_answer(&request[..len], leases, &mut answer) {
            writeln!(log, "DHCP {kind} {ip}").ok();
            socket
                .send_slice(&answer[..n], (Ipv4Address::BROADCAST, 68))
                .ok();
        }
    }
}

/// Takes and discards what a client sends on [`SINK_PORT`].
fn serve_sink(socket: &mut tcp::Socket<'_>, rate: &mut Rate, log: &mut MemLog) {
    if !socket.is_open() {
        socket.listen(SINK_PORT).ok();
    }
    while let Ok(n) = socket.recv(|data| (data.len(), data.len())) {
        if n == 0 {
            break;
        }
        rate.add(n, log);
    }
    if socket.state() == tcp::State::CloseWait {
        socket.close();
        rate.end(log);
    }
}

/// Sends to a client on [`SOURCE_PORT`] as fast as it can, until the
/// client closes.
fn serve_source(socket: &mut tcp::Socket<'_>, rate: &mut Rate, log: &mut MemLog) {
    if !socket.is_open() {
        socket.listen(SOURCE_PORT).ok();
    }
    if socket.state() == tcp::State::CloseWait {
        socket.abort();
        rate.end(log);
        return;
    }
    if socket.may_send()
        && let Ok(n) = socket.send(|space| {
            space.fill(0x55);
            (space.len(), space.len())
        })
        && n > 0
    {
        rate.add(n, log);
    }
}

/// Logs that the program runs, with its frame counts and credits.
fn heartbeat(
    wifi: &Wifi,
    now_us: u64,
    received: u32,
    rx_full: u32,
    not_sent: u32,
    log: &mut MemLog,
) {
    let c = wifi.credits();
    writeln!(
        log,
        "alive {} s, {received} frames received, {rx_full} lost to a full queue, credits {c:?}, {not_sent} frames not sent",
        now_us / 1_000_000,
    )
    .ok();
}

/// How long the main loop's passes take, logged every
/// [`RATE_REPORT_US`] while frames flow.
#[derive(Default)]
struct LoopStats {
    passes: u32,
    receive_max_us: u64,
    poll_max_us: u64,
    total_us: u64,
    since_us: u64,
}

impl LoopStats {
    /// Counts a pass that spent `receive_us` reading the chip and
    /// `poll_us` in smoltcp and the sockets.
    fn add(&mut self, receive_us: u64, poll_us: u64, now_us: u64, log: &mut MemLog) {
        self.passes += 1;
        self.receive_max_us = self.receive_max_us.max(receive_us);
        self.poll_max_us = self.poll_max_us.max(poll_us);
        self.total_us += receive_us + poll_us;
        if now_us - self.since_us < RATE_REPORT_US {
            return;
        }
        if self.total_us > self.passes.into() {
            writeln!(
                log,
                "loop: {} passes, busy {} ms, longest receive {} us, longest poll {} us",
                self.passes,
                self.total_us / 1000,
                self.receive_max_us,
                self.poll_max_us
            )
            .ok();
        }
        *self = Self {
            since_us: now_us,
            ..Self::default()
        };
    }
}

/// Bytes moved by one throughput test, and its rate.
struct Rate {
    name: &'static str,
    active: bool,
    bytes: u64,
    start_us: u64,
    report_us: u64,
    report_bytes: u64,
}

impl Rate {
    fn new(name: &'static str) -> Self {
        Self {
            name,
            active: false,
            bytes: 0,
            start_us: 0,
            report_us: 0,
            report_bytes: 0,
        }
    }

    /// Counts `n` bytes; every [`RATE_REPORT_US`] logs the rate since the
    /// last report.
    fn add(&mut self, n: usize, log: &mut MemLog) {
        let now = timer::now_us();
        if !self.active {
            *self = Self {
                active: true,
                start_us: now,
                report_us: now,
                ..Self::new(self.name)
            };
        }
        self.bytes += n as u64;
        if now - self.report_us >= RATE_REPORT_US {
            writeln!(
                log,
                "{}: {} over the last {} s",
                self.name,
                Mbps(self.bytes - self.report_bytes, now - self.report_us),
                (now - self.report_us) / 1_000_000
            )
            .ok();
            self.report_us = now;
            self.report_bytes = self.bytes;
        }
    }

    /// Logs the whole test's total and rate.
    fn end(&mut self, log: &mut MemLog) {
        if !self.active {
            return;
        }
        let us = timer::now_us() - self.start_us;
        writeln!(
            log,
            "{} done: {} bytes in {} ms, {}",
            self.name,
            self.bytes,
            us / 1000,
            Mbps(self.bytes, us)
        )
        .ok();
        self.active = false;
    }
}

/// `bytes` over `us` microseconds, shown in Mbit/s with one decimal.
struct Mbps(u64, u64);

impl core::fmt::Display for Mbps {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        // Bits per millisecond are kbit/s.
        let kbps = self.0 * 8 * 1000 / self.1.max(1);
        write!(f, "{}.{} Mbit/s", kbps / 1000, kbps % 1000 / 100)
    }
}

/// How many received frames wait for smoltcp: a FIFO read brings up to
/// about 13, and the chip may have several reads pending.
const RX_QUEUE: usize = 64;

/// Received frames waiting for smoltcp.
struct RxQueue {
    frames: [[u8; MAX_FRAME]; RX_QUEUE],
    lens: [usize; RX_QUEUE],
    head: usize,
    count: usize,
}

impl RxQueue {
    #[expect(
        clippy::large_stack_arrays,
        reason = "programs run from DRAM with megabytes of stack"
    )]
    fn new() -> Self {
        Self {
            frames: [[0; MAX_FRAME]; RX_QUEUE],
            lens: [0; RX_QUEUE],
            head: 0,
            count: 0,
        }
    }

    fn push(&mut self, frame: &[u8]) -> bool {
        if self.count == self.frames.len() || frame.len() > MAX_FRAME {
            return false;
        }
        let at = (self.head + self.count) % self.frames.len();
        self.frames[at][..frame.len()].copy_from_slice(frame);
        self.lens[at] = frame.len();
        self.count += 1;
        true
    }

    fn pop(&mut self, out: &mut [u8; MAX_FRAME]) -> Option<usize> {
        if self.count == 0 {
            return None;
        }
        let len = self.lens[self.head];
        out[..len].copy_from_slice(&self.frames[self.head][..len]);
        self.head = (self.head + 1) % self.frames.len();
        self.count -= 1;
        Some(len)
    }
}

/// The access point as smoltcp's network device.
struct Link<'a> {
    wifi: &'a mut Wifi,
    ctx: u8,
    queue: &'a mut RxQueue,
    /// Frames smoltcp sent that could not go out.
    dropped: u32,
}

struct Rx {
    frame: [u8; MAX_FRAME],
    len: usize,
}

struct Tx<'a> {
    wifi: &'a mut Wifi,
    ctx: u8,
    dropped: &'a mut u32,
}

impl phy::Device for Link<'_> {
    type RxToken<'b>
        = Rx
    where
        Self: 'b;
    type TxToken<'b>
        = Tx<'b>
    where
        Self: 'b;

    fn receive(&mut self, _: Instant) -> Option<(Rx, Tx<'_>)> {
        let mut frame = [0u8; MAX_FRAME];
        let len = self.queue.pop(&mut frame)?;
        Some((
            Rx { frame, len },
            Tx {
                wifi: self.wifi,
                ctx: self.ctx,
                dropped: &mut self.dropped,
            },
        ))
    }

    fn transmit(&mut self, _: Instant) -> Option<Tx<'_>> {
        // With no credit left the chip takes no data frame. Saying so keeps
        // the frame in smoltcp for a later pass; taking it would drop it,
        // and TCP would wait a full retransmission timeout to resend it.
        if self.wifi.credits().iter().all(|&c| c == 0) {
            return None;
        }
        Some(Tx {
            wifi: self.wifi,
            ctx: self.ctx,
            dropped: &mut self.dropped,
        })
    }

    fn capabilities(&self) -> DeviceCapabilities {
        let mut caps = DeviceCapabilities::default();
        caps.medium = Medium::Ethernet;
        caps.max_transmission_unit = MAX_FRAME;
        caps
    }
}

impl phy::RxToken for Rx {
    fn consume<R, F: FnOnce(&[u8]) -> R>(self, f: F) -> R {
        f(&self.frame[..self.len])
    }
}

impl phy::TxToken for Tx<'_> {
    fn consume<R, F: FnOnce(&mut [u8]) -> R>(self, len: usize, f: F) -> R {
        let mut frame = [0u8; MAX_FRAME];
        let len = len.min(MAX_FRAME);
        let result = f(&mut frame[..len]);
        let c = self.wifi.credits();
        trace("tx", &frame[..len], c[0]);
        match block_on(self.wifi.send_frame(self.ctx, &frame[..len])) {
            Ok(true) => {}
            Ok(false) => *self.dropped += 1,
            Err(e) => {
                *self.dropped += 1;
                writeln!(MemLog::steal(), "send failed: {e:?}").ok();
            }
        }
        result
    }
}

/// Log every IPv4 and ARP frame sent and received.
const TRACE: bool = false;

/// Logs an IPv4 or ARP frame's protocol and addresses, with `extra`
/// (flags for received frames, color 0 credits for sent ones).
fn trace(dir: &str, frame: &[u8], extra: u32) {
    if !TRACE || frame.len() < 34 {
        return;
    }
    let log = &mut MemLog::steal();
    match u16::from_be_bytes([frame[12], frame[13]]) {
        0x0806 => {
            writeln!(log, "{dir} ARP op {} ({extra:#x})", frame[21]).ok();
        }
        0x0800 => {
            let ip = &frame[14..];
            writeln!(
                log,
                "{dir} IPv4 proto {} {}.{}.{}.{} -> {}.{}.{}.{}, {} bytes ({extra:#x})",
                ip[9],
                ip[12],
                ip[13],
                ip[14],
                ip[15],
                ip[16],
                ip[17],
                ip[18],
                ip[19],
                frame.len()
            )
            .ok();
        }
        _ => {}
    }
}

/// DHCP message types.
const DISCOVER: u8 = 1;
const OFFER: u8 = 2;
const REQUEST: u8 = 3;
const ACK: u8 = 5;

/// Answers a DHCP DISCOVER with an OFFER and a REQUEST with an ACK, giving
/// each client hardware address its own address from 10.0.0.2. Returns the
/// answer's length, its type and the address.
fn dhcp_answer(
    request: &[u8],
    leases: &mut [Option<[u8; 6]>; LEASES],
    out: &mut [u8; 300],
) -> Option<(usize, &'static str, Ipv4Address)> {
    // op 1 (request), Ethernet, 6-byte addresses, and the magic cookie.
    if request.len() < 240 || request[0] != 1 || request[236..240] != [99, 130, 83, 99] {
        return None;
    }
    let mut kind = 0;
    let mut options = &request[240..];
    while let [code, rest @ ..] = options {
        match *code {
            0 => options = rest,
            255 => break,
            _ => {
                let [len, value @ ..] = rest else { break };
                let len = usize::from(*len);
                if *code == 53 && len >= 1 {
                    kind = *value.first()?;
                }
                options = value.get(len..)?;
            }
        }
    }
    let (answer, name) = match kind {
        DISCOVER => (OFFER, "OFFER"),
        REQUEST => (ACK, "ACK"),
        _ => return None,
    };
    let mut mac = [0u8; 6];
    mac.copy_from_slice(&request[28..34]);
    let slot = if let Some(i) = leases.iter().position(|l| *l == Some(mac)) {
        i
    } else {
        let i = leases.iter().position(Option::is_none)?;
        leases[i] = Some(mac);
        i
    };
    #[expect(clippy::cast_possible_truncation, reason = "at most LEASES")]
    let ip = Ipv4Address::new(10, 0, 0, 2 + slot as u8);

    out.fill(0);
    // op 2 (reply), htype, hlen, hops; xid, secs, flags from the request.
    out[0] = 2;
    out[1..4].copy_from_slice(&request[1..4]);
    out[4..12].copy_from_slice(&request[4..12]);
    out[16..20].copy_from_slice(&ip.octets());
    out[20..24].copy_from_slice(&AP_IP.octets());
    out[28..44].copy_from_slice(&request[28..44]);
    out[236..240].copy_from_slice(&[99, 130, 83, 99]);
    let mut n = 240;
    let mut option = |code: u8, value: &[u8]| {
        out[n] = code;
        #[expect(clippy::cast_possible_truncation, reason = "short options")]
        {
            out[n + 1] = value.len() as u8;
        }
        out[n + 2..n + 2 + value.len()].copy_from_slice(value);
        n += 2 + value.len();
    };
    option(53, &[answer]);
    option(54, &AP_IP.octets());
    option(51, &LEASE_SECONDS.to_be_bytes());
    option(1, &[255, 255, 255, 0]);
    option(3, &AP_IP.octets());
    option(6, &AP_IP.octets());
    out[n] = 255;
    Some((n + 1, name, ip))
}

/// Logs station events.
fn report(log: &mut MemLog, m: Message<'_>) {
    let p = m.payload();
    match (m.kind, m.id) {
        (kind::EVENT, event::NEW_STATION) if p.len() >= 7 => {
            let action = if p[0] == 1 { "joined" } else { "left" };
            writeln!(
                log,
                "station {:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x} {action}",
                p[1], p[2], p[3], p[4], p[5], p[6]
            )
            .ok();
        }
        (kind::EVENT, event::BA) => {
            writeln!(log, "Block Ack event {:02x?}", &p[..p.len().min(8)]).ok();
        }
        (kind::EVENT, event::HANG_RECOVERY) => {
            writeln!(log, "firmware asks for hang recovery").ok();
        }
        // Several frames packed in one message are normal under load.
        (kind::RX_DATA, _) if TRACE => {
            writeln!(
                log,
                "data message, {} bytes, {} packed: {:02x?}",
                m.bytes.len(),
                m.bytes.get(8).copied().unwrap_or(0),
                &m.bytes[..m.bytes.len().min(32)]
            )
            .ok();
        }
        // Credits (several a second under load), Wi-Fi Display statistics
        // every second, the packet log, and packed data messages.
        (kind::EVENT, event::SDIO_FLOWCON | 0xF9) | (5 | kind::RX_DATA, _) => {}
        (k, id) => {
            writeln!(
                log,
                "message on channel {} type {k} id {id:#04x}, {} bytes",
                m.channel,
                m.bytes.len()
            )
            .ok();
        }
    }
}

/// A file sunxi-run put in DRAM at `addr`.
#[allow(unsafe_code)]
fn data(addr: usize) -> &'static [u8] {
    // SAFETY: sunxi-run's `--data` wrote the length and then that many
    // bytes at `addr`, in DRAM that U-Boot's SPL set up; nothing writes
    // there while this program runs.
    unsafe {
        let len = core::ptr::read_volatile(addr as *const u32) as usize;
        slice::from_raw_parts((addr + 4) as *const u8, len)
    }
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    writeln!(MemLog::steal(), "\npanic: {info}").ok();
    loop {}
}
