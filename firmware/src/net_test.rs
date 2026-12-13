//! The Wi-Fi access point the wifi-net and wifi-bt programs test: the WPA2
//! network `sunxi-hal` (passphrase `sunxi-hal-wpa2`) on 5 GHz channel 36,
//! embassy-net at 10.0.0.1 with its DHCP server, and two TCP throughput
//! ports: 5001 takes and discards whatever a client sends, and 5002 sends
//! to a client as fast as it can. Both log their rates on the console.

use core::fmt::Write;

use embassy_executor::Spawner;
use embassy_net::iface::dhcpv4_server::DhcpServerConfig;
use embassy_net::tcp::{TcpListener, TcpSocket};
use embassy_net::wire::{EthernetAddress, HardwareAddress, IpCidr, Ipv4Addr};
use embassy_net::{Stack, StackStorage, StaticPool};
use embassy_time::{Duration, Instant, Timer};
use static_cell::{ConstStaticCell, StaticCell};
use sunxi_hal::uwe5622_net::{
    self, CA_5G_1, Config, NetDriver, RX_BUF_ALIGN, RX_BUF_SIZE, Runner, WORLD_2G,
};
use sunxi_hal::{embassy, flash_boot, sunxi_run, timer, uart::Uart0, watchdog, wifi_ini};

/// Says which flash slot the program started from, if it did. boot-select
/// loaded the files to where `sunxi-run --data` would put them.
pub fn report_slot(uart: &mut Uart0) {
    if let Some(slot) = flash_boot::running_slot() {
        writeln!(uart, "started from flash slot {slot}").ok();
    }
}

/// Where sunxi-run's `--data` puts each file: its length, then its bytes.
const FIRMWARE: usize = 0x4100_0000;
const WIFI_INI: usize = 0x4120_0000;

const SSID: &[u8] = b"sunxi-hal";
const PASSPHRASE: &[u8] = b"sunxi-hal-wpa2";
/// 5 GHz, as the dongle runs: Canada's band 1 (see `CA_5G_1`).
const CHANNEL: u8 = 36;
const COUNTRY: [u8; 2] = *b"CA";
/// The board's address; stations get 10.0.0.2 - 10.0.0.9.
const ADDRESS: Ipv4Addr = Ipv4Addr::new(10, 0, 0, 1);
const LEASES: (Ipv4Addr, Ipv4Addr) = (Ipv4Addr::new(10, 0, 0, 2), Ipv4Addr::new(10, 0, 0, 9));
/// Frames that can wait each way between the driver and the stack: a 64
/// KiB TCP window of segments, as the app has on the Pi.
const QUEUE: usize = 64;
/// Packet buffers; more than the queue, so a full queue leaves some to
/// answer with.
const PACKET_BUFFERS: usize = 2 * QUEUE;
/// The throughput test ports.
const SINK_PORT: u16 = 5001;
const SOURCE_PORT: u16 = 5002;
/// Each test socket's buffer in the direction that carries the data.
const TCP_BUF: usize = 65_535;
/// How often a running test logs its rate.
const RATE_REPORT: Duration = Duration::from_secs(5);

/// The driver's state, sized for the test.
pub type State = uwe5622_net::State<QUEUE, QUEUE>;

static STATE: StaticCell<State> = StaticCell::new();
static STORAGE: StaticCell<StackStorage> = StaticCell::new();
static POOL: ConstStaticCell<StaticPool<RX_BUF_SIZE, PACKET_BUFFERS, RX_BUF_ALIGN>> =
    ConstStaticCell::new(StaticPool::new());
static DEVICE: StaticCell<NetDriver<'static>> = StaticCell::new();

/// The driver's state. Call once.
///
/// # Panics
///
/// On a second call.
pub fn state() -> &'static mut State {
    STATE.init(State::new())
}

/// The access point's configuration, with the firmware and Wi-Fi `.ini`
/// file sunxi-run put in DRAM.
#[allow(unsafe_code)]
#[must_use]
pub fn config() -> Config<'static> {
    // SAFETY: sunxi-run's `--data` put the file there; nothing writes to it.
    let ini =
        wifi_ini::parse(core::str::from_utf8(unsafe { sunxi_run::data(WIFI_INI) }).unwrap_or(""));
    let mut seed = [0u8; 32];
    seed[..8].copy_from_slice(&timer::ticks().to_le_bytes());
    Config {
        // SAFETY: sunxi-run's `--data` put the file there; nothing writes to it.
        firmware: unsafe { sunxi_run::data(FIRMWARE) },
        ini,
        ssid: SSID,
        passphrase: Some(PASSPHRASE),
        channel: CHANNEL,
        country: COUNTRY,
        rules: &[WORLD_2G, CA_5G_1],
        seed,
    }
}

/// Runs the driver's `runner` and embassy-net on `device` with the DHCP
/// server and the throughput ports, and logs once the access point is up.
///
/// # Panics
///
/// If a task can't be spawned or embassy-net refuses the interface: both
/// happen only on a second call.
pub async fn serve(spawner: Spawner, device: NetDriver<'static>, runner: Runner<'static>) {
    let mut uart = Uart0::steal();
    spawner.spawn(wifi(runner).unwrap());

    let (stack, net_runner) = Stack::new(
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
    // The access point works: an update that got this far stays.
    match flash_boot::confirm() {
        Ok(true) => {
            writeln!(
                uart,
                "confirmed slot {}",
                flash_boot::running_slot().expect("from a slot")
            )
            .ok();
        }
        Ok(false) => {}
        Err(e) => {
            writeln!(uart, "confirming the slot FAILED: {e:?}").ok();
        }
    }
}

/// Feeds the watchdog and answers sunxi-run's reset request, and every 10
/// s calls `report` with how idle the core was (percent) since the last
/// report. Run it all through bring-up: if bring-up blocked the executor,
/// the watchdog would reset the board.
pub async fn console(mut report: impl FnMut(&mut Uart0, u64)) -> ! {
    let mut uart = Uart0::steal();
    let mut ticks = 0u32;
    let mut last = (timer::now_us(), embassy::idle_stats().1);
    loop {
        uart.poll_reset_request();
        watchdog::feed();
        Timer::after_millis(20).await;
        ticks += 1;
        if ticks.is_multiple_of(500) {
            let now = (timer::now_us(), embassy::idle_stats().1);
            let idle = (now.1 - last.1) * 100 / (now.0 - last.0).max(1);
            last = now;
            report(&mut uart, idle);
        }
    }
}

#[embassy_executor::task]
async fn wifi(runner: Runner<'static>) -> ! {
    // In the task's static storage, not on a stack.
    #[expect(clippy::large_futures, reason = "static task storage")]
    runner.run().await
}

#[embassy_executor::task]
async fn net(mut runner: embassy_net::Runner<'static>) -> ! {
    runner.run().await
}

/// Takes and discards what a client sends, logging the rate.
#[embassy_executor::task]
async fn sink(stack: Stack<'static>) {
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
async fn source(stack: Stack<'static>) {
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
