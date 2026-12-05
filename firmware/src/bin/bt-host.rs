//! bt-classic on the UWE5622: boots the firmware, runs the Bluetooth vendor
//! init, then hands the controller to bt-classic's host. The board comes up
//! discoverable and connectable as `sunxi-hal`, pairs (Just Works), serves
//! the Android Auto (RFCOMM 8) and HSP headset (RFCOMM 6) records and
//! echoes RFCOMM data, like bt-classic's `discoverable` example. Link keys
//! live in RAM.
//!
//! sunxi-run must put the firmware and both `.ini` files in DRAM:
//!
//! ```text
//! cargo run --release --bin bt-host -- \
//!     --data 0x41000000=artifacts/uwe5622/wcnmodem.bin \
//!     --data 0x41200000=artifacts/uwe5622/bt_configure_pskey.ini \
//!     --data 0x41210000=artifacts/uwe5622/bt_configure_rf.ini
//! ```

#![no_std]
#![no_main]

use bt_classic::gap::{self, ClassOfDevice, ControllerInfo, audio_video, major, service};
use bt_classic::host::{self, Handler, Requests, RfcommTx, Stack};
use bt_classic::l2cap::ChannelEvent;
use bt_classic::rfcomm::Dlc;
use bt_classic::rfcomm_service_record;
use bt_classic::sdp::{Attribute, DataElement, ServiceRecord, attribute, uuid};
use bt_classic::security::{MemoryKeyStore, Notice, SecurityConfig};
use bt_classic::trace::{Direction, Sink, Traced};
use bt_classic::transport::SplitAcl;
use bt_hci::controller::ExternalController;
use bt_hci_serial::SerialTransport;
use core::cell::RefCell;
use core::fmt::Write;
use core::slice;
use embassy_futures::select::{Either, select};
use embassy_sync::blocking_mutex::raw::NoopRawMutex;
use sunxi_hal::{
    memlog::MemLog,
    sha256, timer, uwe5622,
    uwe5622_bt::{Bluetooth, H4End, H4Port},
    watchdog,
};

sunxi_hal::entry!(main);

/// Where sunxi-run's `--data` puts each file: its length, then its bytes.
const FIRMWARE: usize = 0x4100_0000;
const PSKEY_INI: usize = 0x4120_0000;
const RF_INI: usize = 0x4121_0000;
/// The SoC's 16-byte chip ID, in the SID eFuse block.
const CHIP_ID: usize = 0x0300_6200;

/// Wireless Android Auto's RFCOMM service.
const ANDROID_AUTO: u128 = 0x4de1_7a00_52cb_11e6_bdf4_0800_200c_9a66;

static AA_WIRELESS: ServiceRecord<'static> = rfcomm_service_record!(
    handle: 0x0001_0001,
    classes: [DataElement::Uuid128(ANDROID_AUTO)],
    channel: 8,
    name: "AA Wireless",
);

static HSP_HS: ServiceRecord<'static> = rfcomm_service_record!(
    handle: 0x0001_0002,
    classes: [DataElement::Uuid16(uuid::HEADSET), DataElement::Uuid16(uuid::GENERIC_AUDIO)],
    channel: 6,
    name: "Headset",
    profiles: [DataElement::Sequence(&[DataElement::Uuid16(uuid::HEADSET), DataElement::U16(0x0102)])],
    extra: [Attribute { id: attribute::REMOTE_AUDIO_VOLUME_CONTROL, value: DataElement::Bool(false) }],
);

static RECORDS: [ServiceRecord<'static>; 2] = [AA_WIRELESS, HSP_HS];

fn main() -> ! {
    watchdog::start(16_000);
    timer::init();
    let mut log = MemLog::new();
    writeln!(log, "\nsunxi-hal {} bt-host", env!("FIRMWARE_VERSION")).ok();
    run(&mut log);
    loop {
        watchdog::feed();
    }
}

fn run(log: &mut MemLog) {
    let card = match uwe5622::boot(data(FIRMWARE), watchdog::feed) {
        Ok(card) => card,
        Err(e) => {
            writeln!(log, "BT HOST FAILED: boot {e:?}").ok();
            return;
        }
    };
    let mut bt = Bluetooth::new(card);
    let mut buf = [0u8; 2 * uwe5622::BLOCK_SIZE as usize];
    let mut text = [0u8; 128];
    if let Err(e) = uwe5622::at(bt.card(), "at+armlog=0", &mut buf, &mut text, |_| {}) {
        writeln!(log, "at+armlog=0: {e:?}").ok();
    }
    let pskey = core::str::from_utf8(data(PSKEY_INI)).unwrap_or("");
    let rf = core::str::from_utf8(data(RF_INI)).unwrap_or("");
    if let Err(e) = bt.vendor_init(pskey, rf, bd_addr(), |_| {}) {
        writeln!(log, "BT HOST FAILED: vendor init {e:?}").ok();
        return;
    }
    writeln!(log, "vendor init done").ok();

    let port = RefCell::new(H4Port::new(bt));
    let transport: SerialTransport<NoopRawMutex, _, _> = SerialTransport::new(
        Traced::<_, _, 32>::new(H4End(&port), Direction::ControllerToHost, &HciLog),
        Traced::<_, _, 32>::new(H4End(&port), Direction::HostToController, &HciLog),
    );
    // A BR/EDR ACL packet is up to 1021 bytes plus headers.
    let split: SplitAcl<_, 1028> = SplitAcl::new(transport);
    let hci: ExternalController<_, 4> = ExternalController::new(split);

    let config = gap::Config {
        name: "sunxi-hal",
        class_of_device: ClassOfDevice::new(
            service::AUDIO,
            major::AUDIO_VIDEO,
            audio_video::WEARABLE_HEADSET,
        ),
        uuid16: &[uuid::HEADSET],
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
    stack.rfcomm.register(6);

    let mut handler = Echo(MemLog::steal());
    let requests = Requests::new();
    let host = host::run(&hci, &mut stack, &config, &mut handler, &requests);
    // Every read that finds nothing yields, so this runs between them.
    let feeder = async {
        loop {
            watchdog::feed();
            embassy_futures::yield_now().await;
        }
    };
    let Either::First(error) = embassy_futures::block_on(select(host, feeder));
    writeln!(log, "BT HOST FAILED: {error:?}").ok();
}

/// Logs each HCI packet's first bytes: `>` to the controller, `<` from it.
struct HciLog;

impl Sink for HciLog {
    fn packet(&self, direction: Direction, packet: &[u8], original_len: usize) {
        let arrow = match direction {
            Direction::HostToController => '>',
            Direction::ControllerToHost => '<',
        };
        let shown = &packet[..packet.len().min(24)];
        writeln!(MemLog::steal(), "{arrow} {original_len:4} {shown:02x?}").ok();
    }
}

/// Logs progress and echoes RFCOMM data.
struct Echo(MemLog);

impl Handler for Echo {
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
        writeln!(self.0, "RFCOMM channel {} opened", dlc.channel()).ok();
    }

    fn rfcomm_data(&mut self, dlc: Dlc, data: &[u8], tx: &mut RfcommTx<'_>) {
        writeln!(
            self.0,
            "RFCOMM channel {}: {} byte(s)",
            dlc.channel(),
            data.len()
        )
        .ok();
        if let Err(e) = tx.send(dlc, data) {
            writeln!(self.0, "echo dropped: {e:?}").ok();
        }
    }

    fn rfcomm_closed(&mut self, dlc: Dlc) {
        writeln!(self.0, "RFCOMM channel {} closed", dlc.channel()).ok();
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
    writeln!(MemLog::steal(), "\npanic: {info}").ok();
    loop {}
}
