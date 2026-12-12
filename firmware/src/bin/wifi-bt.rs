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
use embassy_sync::blocking_mutex::raw::NoopRawMutex;
use sunxi_hal::uwe5622_net::{self, Bluetooth, Hci};
use sunxi_hal::{embassy, sid, sunxi_run, uart::Uart0, watchdog};
use sunxi_hal_firmware::net_test;

sunxi_hal::entry!(main);

/// Where sunxi-run's `--data` puts the Bluetooth `.ini` files.
const PSKEY_INI: usize = 0x4121_0000;
const RF_INI: usize = 0x4122_0000;

/// Wireless Android Auto's RFCOMM service.
const ANDROID_AUTO: u128 = 0x4de1_7a00_52cb_11e6_bdf4_0800_200c_9a66;

static AA_WIRELESS: ServiceRecord<'static> = rfcomm_service_record!(
    handle: 0x0001_0001,
    classes: [DataElement::Uuid128(ANDROID_AUTO)],
    channel: 8,
    name: "AA Wireless",
);
static RECORDS: [ServiceRecord<'static>; 1] = [AA_WIRELESS];

/// RFCOMM bytes received, for the console.
static RFCOMM_RX: AtomicU32 = AtomicU32::new(0);
/// Open RFCOMM channels.
static RFCOMM_OPEN: AtomicU32 = AtomicU32::new(0);

fn main() -> ! {
    let mut uart = Uart0::new(115_200);
    writeln!(
        uart,
        "
sunxi-hal {} wifi-bt",
        env!("FIRMWARE_VERSION")
    )
    .ok();
    net_test::load_flash_files(&mut uart);
    watchdog::start(16_000);
    embassy::run(|spawner| {
        spawner.spawn(console().unwrap());
        spawner.spawn(start(spawner).unwrap());
    })
}

/// Logs the Wi-Fi, Bluetooth and RFCOMM counters and how idle the core
/// was.
#[embassy_executor::task]
async fn console() -> ! {
    net_test::console(|uart, idle| {
        let s = uwe5622_net::stats();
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
    })
    .await
}

#[allow(unsafe_code)]
#[embassy_executor::task]
async fn start(spawner: Spawner) {
    let bluetooth = Bluetooth {
        // SAFETY: sunxi-run's `--data` put the file there; nothing writes to it.
        pskey_ini: core::str::from_utf8(unsafe { sunxi_run::data(PSKEY_INI) }).unwrap_or(""),
        // SAFETY: sunxi-run's `--data` put the file there; nothing writes to it.
        rf_ini: core::str::from_utf8(unsafe { sunxi_run::data(RF_INI) }).unwrap_or(""),
        bd_addr: sid::bd_addr(),
    };
    let (device, hci, runner) =
        uwe5622_net::new_with_bluetooth(net_test::state(), net_test::config(), bluetooth);
    spawner.spawn(bt(hci).unwrap());
    net_test::serve(spawner, device, runner).await;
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

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    let mut uart = Uart0::steal();
    writeln!(uart, "PANIC: {info}").ok();
    loop {
        uart.poll_reset_request();
    }
}
