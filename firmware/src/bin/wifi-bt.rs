//! Wi-Fi and Bluetooth together, as the Android Auto dongle runs them: the
//! wifi-net access point (WPA2 network `sunxi-hal`, passphrase
//! `sunxi-hal-wpa2`, embassy-net at 10.0.0.1 with DHCP and the TCP
//! throughput ports 5001 and 5002) and, on the same `uwe5622_net` runner,
//! a bt-classic host: discoverable and connectable as `sunxi-hal`, pairing
//! with Just Works, with the Android Auto (RFCOMM 8) record. RFCOMM data is
//! counted, not answered, so a link the phone opens stays idle.
//!
//! sunxi-run must put the firmware and the three `.ini` files in DRAM:
//!
//! ```text
//! cargo run --release --bin wifi-bt -- \
//!     --data 0x41000000=artifacts/uwe5622/wcnmodem.bin \
//!     --data 0x41200000=artifacts/uwe5622/wifi_2355b001_1ant.ini \
//!     --data 0x41210000=artifacts/uwe5622/bt_configure_pskey.ini \
//!     --data 0x41220000=artifacts/uwe5622/bt_configure_rf.ini
//! ```

#![no_std]
#![no_main]

use core::fmt::Write;
use core::slice;
use core::sync::atomic::{AtomicU32, Ordering};

use bt_classic::gap::{self, ClassOfDevice, ControllerInfo, audio_video, major, service};
use bt_classic::host::{self, Handler, Requests, RfcommTx, Stack};
use bt_classic::l2cap::ChannelEvent;
use bt_classic::rfcomm::Dlc;
use bt_classic::rfcomm_service_record;
use bt_classic::sdp::{DataElement, ServiceRecord};
use bt_classic::security::{MemoryKeyStore, Notice, SecurityConfig};
use bt_classic::trace::{Direction, Sink, Traced};
use bt_classic::transport::SplitAcl;
use bt_hci::controller::ExternalController;
use bt_hci_serial::SerialTransport;
use embassy_executor::Spawner;
use embassy_net::iface::dhcpv4_server::DhcpServerConfig;
use embassy_net::tcp::{TcpListener, TcpSocket};
use embassy_net::wire::{EthernetAddress, HardwareAddress, IpCidr, Ipv4Addr};
use embassy_net::{Stack as NetStack, StackStorage, StaticPool};
use embassy_sync::blocking_mutex::raw::NoopRawMutex;
use embassy_time::{Duration, Instant, Timer};
use static_cell::{ConstStaticCell, StaticCell};
use sunxi_hal::uwe5622_net::{self, Bluetooth, Config, Hci, RX_BUF_ALIGN, RX_BUF_SIZE, WORLD_2G};
use sunxi_hal::{embassy, sha256, timer, uart::Uart0, watchdog, wifi_ini};

sunxi_hal::entry!(main);

/// Where sunxi-run's `--data` puts each file: its length, then its bytes.
const FIRMWARE: usize = 0x4100_0000;
const WIFI_INI: usize = 0x4120_0000;
const PSKEY_INI: usize = 0x4121_0000;
const RF_INI: usize = 0x4122_0000;
/// The SoC's 16-byte chip ID, in the SID eFuse block.
const CHIP_ID: usize = 0x0300_6200;

const SSID: &[u8] = b"sunxi-hal";
const PASSPHRASE: &[u8] = b"sunxi-hal-wpa2";
const CHANNEL: u8 = 6;
const ADDRESS: Ipv4Addr = Ipv4Addr::new(10, 0, 0, 1);
const LEASES: (Ipv4Addr, Ipv4Addr) = (Ipv4Addr::new(10, 0, 0, 2), Ipv4Addr::new(10, 0, 0, 9));
const QUEUE: usize = 64;
const PACKET_BUFFERS: usize = 2 * QUEUE;
const SINK_PORT: u16 = 5001;
const SOURCE_PORT: u16 = 5002;
const TCP_BUF: usize = 65_535;
const RATE_REPORT: Duration = Duration::from_secs(5);

/// Wireless Android Auto's RFCOMM service.
const ANDROID_AUTO: u128 = 0x4de1_7a00_52cb_11e6_bdf4_0800_200c_9a66;

static AA_WIRELESS: ServiceRecord<'static> = rfcomm_service_record!(
    handle: 0x0001_0001,
    classes: [DataElement::Uuid128(ANDROID_AUTO)],
    channel: 8,
    name: "AA Wireless",
);
static RECORDS: [ServiceRecord<'static>; 1] = [AA_WIRELESS];

static STATE: StaticCell<uwe5622_net::State<QUEUE, QUEUE>> = StaticCell::new();
static STORAGE: StaticCell<StackStorage> = StaticCell::new();
static POOL: ConstStaticCell<StaticPool<RX_BUF_SIZE, PACKET_BUFFERS, RX_BUF_ALIGN>> =
    ConstStaticCell::new(StaticPool::new());
static DEVICE: StaticCell<uwe5622_net::NetDriver<'static>> = StaticCell::new();

/// RFCOMM bytes received, for the console.
static RFCOMM_RX: AtomicU32 = AtomicU32::new(0);
/// Open RFCOMM channels.
static RFCOMM_OPEN: AtomicU32 = AtomicU32::new(0);

fn main() -> ! {
    let mut uart = Uart0::new(115_200);
    writeln!(uart, "\nsunxi-hal {} wifi-bt", env!("FIRMWARE_VERSION")).ok();
    watchdog::start(16_000);
    embassy::run(|spawner| {
        spawner.spawn(console().unwrap());
        spawner.spawn(start(spawner).unwrap());
    })
}

/// Feeds the watchdog, answers sunxi-run's reset request and logs the
/// counters every 10 s.
#[embassy_executor::task]
async fn console() {
    let mut uart = Uart0::steal();
    let mut ticks = 0u32;
    let mut last = (timer::now_us(), embassy::idle_stats().1);
    loop {
        uart.poll_reset_request();
        watchdog::feed();
        Timer::after_millis(20).await;
        ticks += 1;
        if ticks.is_multiple_of(500) {
            let s = uwe5622_net::stats();
            let now = (timer::now_us(), embassy::idle_stats().1);
            let idle = (now.1 - last.1) * 100 / (now.0 - last.0).max(1);
            last = now;
            writeln!(
                uart,
                "wifi rx {} ({}) tx {} ({}) failures {} | bt rx {} ({}) tx {} resets {} | rfcomm open {} rx {} | idle {}%",
                s.rx,
                s.rx_dropped,
                s.tx,
                s.tx_dropped,
                s.failures,
                s.bt_rx,
                s.bt_rx_dropped,
                s.bt_tx,
                s.bt_resets,
                RFCOMM_OPEN.load(Ordering::Relaxed),
                RFCOMM_RX.load(Ordering::Relaxed),
                idle
            )
            .ok();
        }
    }
}

#[embassy_executor::task]
async fn start(spawner: Spawner) {
    let mut uart = Uart0::steal();
    let ini = wifi_ini::parse(core::str::from_utf8(data(WIFI_INI)).unwrap_or(""));
    let mut seed = [0u8; 32];
    seed[..8].copy_from_slice(&timer::ticks().to_le_bytes());
    let config = Config {
        firmware: data(FIRMWARE),
        ini,
        ssid: SSID,
        passphrase: Some(PASSPHRASE),
        channel: CHANNEL,
        country: *b"00",
        rules: &[WORLD_2G],
        seed,
    };
    let bluetooth = Bluetooth {
        pskey_ini: core::str::from_utf8(data(PSKEY_INI)).unwrap_or(""),
        rf_ini: core::str::from_utf8(data(RF_INI)).unwrap_or(""),
        bd_addr: bd_addr(),
    };
    let (device, hci, runner) =
        uwe5622_net::new_with_bluetooth(STATE.init(uwe5622_net::State::new()), config, bluetooth);
    spawner.spawn(wifi(runner).unwrap());
    spawner.spawn(bt(hci).unwrap());

    let (stack, net_runner) = NetStack::new(
        STORAGE.init(StackStorage::new()),
        POOL.take(),
        timer::ticks(),
    );
    let iface = stack
        .add_iface_borrowed(DEVICE.init(device))
        .expect("add the Wi-Fi interface");
    iface
        .add_ip_addr(IpCidr::new(ADDRESS.into(), 24))
        .expect("set the address");
    let mut dhcp = DhcpServerConfig::new(LEASES.0, LEASES.1);
    dhcp.lease_duration = Duration::from_secs(3600);
    iface
        .set_dhcpv4_server(Some(dhcp))
        .expect("start the DHCP server");
    spawner.spawn(net(net_runner).unwrap());
    spawner.spawn(sink(stack).unwrap());
    spawner.spawn(source(stack).unwrap());

    let started = timer::now_us();
    iface.wait_link_up().await;
    // embassy-net kept the address from before the runner knew it.
    if let Some(mac) = uwe5622_net::hardware_address() {
        iface
            .set_hardware_addr(HardwareAddress::Ethernet(EthernetAddress(mac)))
            .expect("an Ethernet address");
    }
    writeln!(
        uart,
        "WIFI AP READY: WPA2 network sunxi-hal on channel {CHANNEL}, {ADDRESS} at {} after {} ms",
        iface.hardware_addr(),
        (timer::now_us() - started) / 1000
    )
    .ok();
}

#[embassy_executor::task]
async fn wifi(runner: uwe5622_net::Runner<'static>) -> ! {
    #[expect(clippy::large_futures, reason = "static task storage")]
    runner.run().await
}

#[embassy_executor::task]
async fn net(mut runner: embassy_net::Runner<'static>) -> ! {
    runner.run().await
}

/// The bt-classic host on the runner's HCI stream.
#[embassy_executor::task]
async fn bt(hci: Hci<'static>) {
    writeln!(Uart0::steal(), "bt: host starting").ok();
    let transport: SerialTransport<NoopRawMutex, _, _> = SerialTransport::new(
        Traced::<_, _, 32>::new(hci, Direction::ControllerToHost, &HciLog),
        Traced::<_, _, 32>::new(hci, Direction::HostToController, &HciLog),
    );
    // A BR/EDR ACL packet is up to 1021 bytes plus headers.
    let split: SplitAcl<_, 1028> = SplitAcl::new(transport);
    let controller: ExternalController<_, 4> = ExternalController::new(split);
    let config = gap::Config {
        name: "sunxi-hal",
        class_of_device: ClassOfDevice::new(
            service::AUDIO,
            major::AUDIO_VIDEO,
            audio_video::WEARABLE_HEADSET,
        ),
        uuid16: &[],
        uuid128: &[ANDROID_AUTO],
        discoverable: true,
        connectable: true,
        secure_connections: true,
    };
    let mut stack = Stack::new(
        SecurityConfig::default(),
        &RECORDS,
        MemoryKeyStore::<4>::new(),
    );
    stack.rfcomm.register(8);
    let mut handler = Log(Uart0::steal());
    let requests = Requests::new();
    let error = host::run(&controller, &mut stack, &config, &mut handler, &requests).await;
    writeln!(Uart0::steal(), "BT HOST FAILED: {error:?}").ok();
}

/// Logs the first HCI packets' first bytes: `>` to the controller, `<`
/// from it.
struct HciLog;

static HCI_LOGGED: AtomicU32 = AtomicU32::new(0);

impl Sink for HciLog {
    fn packet(&self, direction: Direction, packet: &[u8], original_len: usize) {
        if HCI_LOGGED.fetch_add(1, Ordering::Relaxed) >= 60 {
            return;
        }
        let arrow = match direction {
            Direction::HostToController => '>',
            Direction::ControllerToHost => '<',
        };
        let shown = &packet[..packet.len().min(16)];
        writeln!(Uart0::steal(), "{arrow} {original_len:4} {shown:02x?}").ok();
    }
}

/// Logs the host's progress and counts RFCOMM data.
struct Log(Uart0);

impl Handler for Log {
    fn ready(&mut self, info: &ControllerInfo) {
        let a = info.bd_addr.raw();
        writeln!(
            self.0,
            "BT HOST READY at {:02X}:{:02X}:{:02X}:{:02X}:{:02X}:{:02X}, ACL buffers {} x {} bytes",
            a[5],
            a[4],
            a[3],
            a[2],
            a[1],
            a[0],
            info.total_num_acl_data_packets,
            info.acl_data_packet_length
        )
        .ok();
    }

    fn channel(&mut self, event: ChannelEvent) {
        writeln!(self.0, "L2CAP {event:?}").ok();
    }

    fn notice(&mut self, notice: Notice) {
        writeln!(self.0, "{notice:?}").ok();
    }

    fn rfcomm_opened(&mut self, dlc: Dlc, _tx: &mut RfcommTx<'_>) {
        RFCOMM_OPEN.fetch_add(1, Ordering::Relaxed);
        writeln!(self.0, "RFCOMM channel {} opened", dlc.channel()).ok();
    }

    fn rfcomm_data(&mut self, dlc: Dlc, data: &[u8], _tx: &mut RfcommTx<'_>) {
        RFCOMM_RX.fetch_add(
            u32::try_from(data.len()).unwrap_or(u32::MAX),
            Ordering::Relaxed,
        );
        writeln!(
            self.0,
            "RFCOMM channel {}: {} byte(s)",
            dlc.channel(),
            data.len()
        )
        .ok();
    }

    fn rfcomm_closed(&mut self, dlc: Dlc) {
        RFCOMM_OPEN.fetch_sub(1, Ordering::Relaxed);
        writeln!(self.0, "RFCOMM channel {} closed", dlc.channel()).ok();
    }
}

/// Takes and discards what a client sends, logging the rate.
#[embassy_executor::task]
async fn sink(stack: NetStack<'static>) {
    static RX: ConstStaticCell<[u8; TCP_BUF]> = ConstStaticCell::new([0; TCP_BUF]);
    static TX: ConstStaticCell<[u8; 256]> = ConstStaticCell::new([0; 256]);
    let (rx, tx) = (RX.take(), TX.take());
    let mut listener = TcpListener::new(stack).expect("a TCP listener");
    listener.listen(SINK_PORT).expect("listen on the sink port");
    let mut buf = [0u8; 4096];
    loop {
        let Ok(token) = listener.accept().await else {
            continue;
        };
        let Ok(mut socket) = TcpSocket::new(stack, &mut rx[..], &mut tx[..]) else {
            continue;
        };
        if socket.accept(token).await.is_err() {
            continue;
        }
        let mut rate = Rate::new("sink");
        while let Ok(n) = socket.read(&mut buf).await {
            if n == 0 {
                break;
            }
            rate.add(n);
        }
        rate.end();
    }
}

/// Sends to a client as fast as it takes it, logging the rate.
#[embassy_executor::task]
async fn source(stack: NetStack<'static>) {
    static RX: ConstStaticCell<[u8; 256]> = ConstStaticCell::new([0; 256]);
    static TX: ConstStaticCell<[u8; TCP_BUF]> = ConstStaticCell::new([0; TCP_BUF]);
    let (rx, tx) = (RX.take(), TX.take());
    let mut listener = TcpListener::new(stack).expect("a TCP listener");
    listener
        .listen(SOURCE_PORT)
        .expect("listen on the source port");
    let buf = [0x55u8; 4096];
    loop {
        let Ok(token) = listener.accept().await else {
            continue;
        };
        let Ok(mut socket) = TcpSocket::new(stack, &mut rx[..], &mut tx[..]) else {
            continue;
        };
        if socket.accept(token).await.is_err() {
            continue;
        }
        let mut rate = Rate::new("source");
        while let Ok(n) = socket.write(&buf).await {
            if n == 0 {
                break;
            }
            rate.add(n);
        }
        socket.abort();
        rate.end();
    }
}

/// A transfer's rate, logged every few seconds and at the end.
struct Rate {
    name: &'static str,
    start: Instant,
    last: Instant,
    bytes: u64,
    last_bytes: u64,
}

impl Rate {
    fn new(name: &'static str) -> Self {
        let now = Instant::now();
        writeln!(Uart0::steal(), "{name}: connected").ok();
        Self {
            name,
            start: now,
            last: now,
            bytes: 0,
            last_bytes: 0,
        }
    }

    fn add(&mut self, n: usize) {
        self.bytes += n as u64;
        let now = Instant::now();
        if now - self.last >= RATE_REPORT {
            let mbit = mbit(self.bytes - self.last_bytes, now - self.last);
            writeln!(Uart0::steal(), "{}: {mbit}", self.name).ok();
            self.last = now;
            self.last_bytes = self.bytes;
        }
    }

    fn end(&self) {
        let mbit = mbit(self.bytes, Instant::now() - self.start);
        writeln!(
            Uart0::steal(),
            "{}: done, {} bytes, {mbit}",
            self.name,
            self.bytes
        )
        .ok();
    }
}

/// `bytes` over `time` as "N.NN Mbit/s".
fn mbit(bytes: u64, time: Duration) -> Mbit {
    Mbit(bytes * 8 * 100 / time.as_micros().max(1))
}

/// Hundredths of a Mbit/s.
struct Mbit(u64);

impl core::fmt::Display for Mbit {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "{}.{:02} Mbit/s", self.0 / 100, self.0 % 100)
    }
}

/// The BD address Linux gives this board: SHA-256 of the SoC chip ID,
/// digest bytes 6 to 11 as the printed address. Returned least
/// significant byte first, as HCI wants it.
#[allow(unsafe_code)]
fn bd_addr() -> [u8; 6] {
    let mut id = [0u8; 16];
    for (i, word) in id.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        // SAFETY: reads the SID block's chip ID words, which are read-only
        // device registers.
        let value = unsafe { core::ptr::read_volatile((CHIP_ID + 4 * i) as *const u32) };
        *word = value.to_le_bytes();
    }
    let digest = sha256::digest_short(&id);
    let mut addr = [0u8; 6];
    for (i, byte) in addr.iter_mut().enumerate() {
        *byte = digest[11 - i];
    }
    addr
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
    let mut uart = Uart0::steal();
    writeln!(uart, "PANIC: {info}").ok();
    loop {
        uart.poll_reset_request();
    }
}
