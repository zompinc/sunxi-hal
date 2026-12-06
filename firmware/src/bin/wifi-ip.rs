//! IP over the UWE5622's Wi-Fi access point: starts the open network
//! `sunxi-hal` as `wifi-ap` does, then runs smoltcp on it at 10.0.0.1 with
//! a small DHCP server, so a phone that joins gets an address and can ping
//! the board.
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
use smoltcp::socket::udp;
use smoltcp::time::Instant;
use smoltcp::wire::{EthernetAddress, IpAddress, IpCidr, Ipv4Address};
use sunxi_hal::uwe5622_wifi::{self, Error, MAX_FRAME, Message, Wifi, event, kind};
use sunxi_hal::{memlog::MemLog, timer, uwe5622, watchdog, wifi_ini};

sunxi_hal::entry!(main);

/// Where sunxi-run's `--data` puts each file: its length, then its bytes.
const FIRMWARE: usize = 0x4100_0000;
const WIFI_INI: usize = 0x4120_0000;

const SSID: &[u8] = b"sunxi-hal";
const CHANNEL: u8 = 6;
/// The board's address; stations get 10.0.0.2 and up.
const AP_IP: Ipv4Address = Ipv4Address::new(10, 0, 0, 1);
/// How many stations get an address.
const LEASES: usize = 8;
const LEASE_SECONDS: u32 = 3600;

/// Linux's world domain for 2.4 GHz: channels 1 - 13 at 40 MHz, 6 dBi,
/// 20 dBm.
const WORLD_2G: [u32; 7] = [2_402_000, 2_482_000, 40_000, 600, 2000, 0, 0];

fn main() -> ! {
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

fn run(log: &mut MemLog) -> Result<(), Error> {
    let Some((mut wifi, ctx, mac)) = start(log)? else {
        return Ok(());
    };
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
    let mut storage = [SocketStorage::EMPTY; 1];
    let mut sockets = SocketSet::new(&mut storage[..]);
    let dhcp = sockets.add(dhcp_socket);

    let mut leases = [None::<[u8; 6]>; LEASES];
    let mut last_beat = timer::now_us();
    let mut received = 0u32;
    loop {
        watchdog::feed();
        let Link { wifi, queue, .. } = &mut device;
        wifi.receive(
            |f| {
                received += 1;
                trace("rx", f.frame, f.flags);
                if !queue.push(f.frame) {
                    writeln!(MemLog::steal(), "RX queue full, frame dropped").ok();
                }
            },
            |m| {
                report(&mut MemLog::steal(), m);
            },
            |p| {
                // Firmware assert text, mostly; the ARM log is off.
                let text = core::str::from_utf8(p.payload).unwrap_or("(not text)");
                writeln!(
                    MemLog::steal(),
                    "channel {} packet, {} bytes: {}",
                    p.channel,
                    p.payload.len(),
                    text.trim_end_matches('\0')
                )
                .ok();
            },
        )?;
        device.wifi.answer_addba(ctx, false)?;
        if device.wifi.last_status() != 0 {
            writeln!(log, "last command status {}", device.wifi.last_status()).ok();
        }

        iface.poll(now(), &mut device, &mut sockets);

        let socket = sockets.get_mut::<udp::Socket>(dhcp);
        let mut request = [0u8; 576];
        while let Ok((len, _)) = socket.recv_slice(&mut request) {
            let mut answer = [0u8; 300];
            if let Some((n, kind, ip)) = dhcp_answer(&request[..len], &mut leases, &mut answer) {
                writeln!(log, "DHCP {kind} {ip}").ok();
                socket
                    .send_slice(&answer[..n], (Ipv4Address::BROADCAST, 68))
                    .ok();
            }
        }
        iface.poll(now(), &mut device, &mut sockets);

        let now_us = timer::now_us();
        if now_us - last_beat >= 30_000_000 {
            let c = device.wifi.credits();
            writeln!(
                log,
                "alive {} s, {received} frames received, credits {c:?}, {} frames dropped",
                now_us / 1_000_000,
                device.dropped
            )
            .ok();
            last_beat = now_us;
        }
        timer::delay_us(1_000);
    }
}

/// Boots the chip and starts the AP; returns it with the AP's ctx and MAC,
/// or `None` if the firmware did not boot.
fn start(log: &mut MemLog) -> Result<Option<(Wifi, u8, [u8; 6])>, Error> {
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
    let info = wifi.bring_up(&ini, *b"00", &[WORLD_2G], |_| {})?;
    let ctx = wifi.open_ap(info.mac, |_| {})?;
    let mut template = [0u8; 128];
    let n = uwe5622_wifi::beacon(&mut template, info.mac, SSID, CHANNEL);
    wifi.start_ap(ctx, &template[..n], |_| {})?;
    let m = info.mac;
    writeln!(
        log,
        "WIFI AP READY: open network sunxi-hal on channel {CHANNEL}, {AP_IP} at {:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}",
        m[0], m[1], m[2], m[3], m[4], m[5]
    )
    .ok();
    Ok(Some((wifi, ctx, info.mac)))
}

/// Received frames waiting for smoltcp.
struct RxQueue {
    frames: [[u8; MAX_FRAME]; 8],
    lens: [usize; 8],
    head: usize,
    count: usize,
}

impl RxQueue {
    fn new() -> Self {
        Self {
            frames: [[0; MAX_FRAME]; 8],
            lens: [0; 8],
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
        match self.wifi.send_frame(self.ctx, &frame[..len]) {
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
        (kind::RX_DATA, _) => {
            writeln!(
                log,
                "data message, {} bytes, {} packed: {:02x?}",
                m.bytes.len(),
                m.bytes.get(8).copied().unwrap_or(0),
                &m.bytes[..m.bytes.len().min(32)]
            )
            .ok();
        }
        // Wi-Fi Display statistics every second, and the packet log.
        (kind::EVENT, 0xF9) | (5, _) => {}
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
