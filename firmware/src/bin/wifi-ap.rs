//! An open Wi-Fi access point on the UWE5622: boots the firmware, brings
//! Wi-Fi up as docs/uwe5622-protocol.md section 11.13 lays out, starts an
//! AP called `sunxi-hal` on channel 6 and logs what the firmware reports,
//! such as stations joining. It passes no data yet.
//!
//! sunxi-run must put the firmware and the Wi-Fi `.ini` file in DRAM:
//!
//! ```text
//! cargo run --release --bin wifi-ap -- \
//!     --data 0x41000000=artifacts/uwe5622/wcnmodem.bin \
//!     --data 0x41200000=artifacts/uwe5622/wifi_2355b001_1ant.ini
//! ```

#![no_std]
#![no_main]

use core::fmt::Write;
use core::slice;
use sunxi_hal::uwe5622_wifi::{self, Error, Message, Wifi, event, kind};
use sunxi_hal::{block_on, memlog::MemLog, timer, uwe5622, watchdog, wifi_ini};

sunxi_hal::entry!(main);

/// Where sunxi-run's `--data` puts each file: its length, then its bytes.
const FIRMWARE: usize = 0x4100_0000;
const WIFI_INI: usize = 0x4120_0000;

const SSID: &[u8] = b"sunxi-hal";
const CHANNEL: u8 = 6;

/// Linux's world domain for 2.4 GHz: channels 1 - 13 at 40 MHz, 6 dBi,
/// 20 dBm.
const WORLD_2G: [u32; 7] = [2_402_000, 2_482_000, 40_000, 600, 2000, 0, 0];

fn main() -> ! {
    watchdog::start(16_000);
    timer::init();
    let mut log = MemLog::new();
    writeln!(log, "\nsunxi-hal {} wifi-ap", env!("FIRMWARE_VERSION")).ok();
    if let Err(e) = run(&mut log) {
        writeln!(log, "WIFI AP FAILED: {e:?}").ok();
    }
    loop {
        watchdog::feed();
    }
}

fn run(log: &mut MemLog) -> Result<(), Error> {
    let card = match uwe5622::boot(data(FIRMWARE), watchdog::feed) {
        Ok(card) => card,
        Err(e) => {
            writeln!(log, "WIFI AP FAILED: boot {e:?}").ok();
            return Ok(());
        }
    };
    let mut wifi = Wifi::new(card);
    let mut buf = [0u8; 2 * uwe5622::BLOCK_SIZE as usize];
    let mut text = [0u8; 128];
    if let Err(e) = uwe5622::at(wifi.card(), "at+armlog=0", &mut buf, &mut text, |_| {}) {
        writeln!(log, "at+armlog=0: {e:?}").ok();
    }

    let mut other = |m: Message<'_>| report(&mut MemLog::steal(), m);

    let (main, theirs) = block_on(wifi.sync_version(&mut other))?;
    let known = theirs.iter().filter(|&&v| v != 0).count();
    writeln!(
        log,
        "SYNC_VERSION: firmware main version {main}, {known} IDs known"
    )
    .ok();
    for id in [3, 9, 14, 17, 25, 68, 72, 76, 0xA0, 0xB3, 0xF5] {
        if theirs[id] != 1 {
            writeln!(log, "  firmware has version {} of ID {id:#x}", theirs[id]).ok();
        }
    }

    let ini = wifi_ini::parse(core::str::from_utf8(data(WIFI_INI)).unwrap_or(""));
    block_on(wifi.download_ini(&ini, &mut other))?;
    writeln!(
        log,
        "DOWNLOAD_INI: sections of {}, {} and {} bytes sent, last status {}",
        ini.section1.len(),
        ini.section2.len(),
        ini.section3().len(),
        wifi.last_status()
    )
    .ok();

    let info = block_on(wifi.get_info(&mut other))?;
    let m = info.mac;
    writeln!(
        log,
        "GET_INFO: chip {:#x} rev {:#x}, firmware {:#x}, std {:#x}, capa {:#x} (AP SME {}), \
         max {} stations, credits {}, HT {:#06x}, MAC {:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}",
        info.chip_model,
        info.chip_version,
        info.fw_version,
        info.fw_std,
        info.fw_capa,
        info.ap_sme(),
        info.max_ap_assoc_sta,
        if info.credit_capa == 0 {
            "needed"
        } else {
            "not needed"
        },
        info.ht_cap_info,
        m[0],
        m[1],
        m[2],
        m[3],
        m[4],
        m[5]
    )
    .ok();

    if info.fw_std & 1 != 0 {
        block_on(wifi.set_regdom(*b"00", &[WORLD_2G], &mut other))?;
        writeln!(
            log,
            "SET_REGDOM: world, 2.4 GHz, status {}",
            wifi.last_status()
        )
        .ok();
    } else {
        writeln!(log, "SET_REGDOM skipped: no 802.11d").ok();
    }

    let ctx = block_on(wifi.open_ap(info.mac, &mut other))?;
    writeln!(
        log,
        "OPEN: AP interface, ctx {ctx}, status {}",
        wifi.last_status()
    )
    .ok();

    let mut template = [0u8; 192];
    let n = uwe5622_wifi::beacon(&mut template, info.mac, SSID, CHANNEL, None);
    block_on(wifi.start_ap(ctx, &template[..n], &mut other))?;
    writeln!(
        log,
        "WIFI AP READY: open network sunxi-hal on channel {CHANNEL}, status {}",
        wifi.last_status()
    )
    .ok();
    serve(&mut wifi, log)
}

/// Logs what the firmware reports until a transfer fails.
fn serve(wifi: &mut Wifi, log: &mut MemLog) -> Result<(), Error> {
    let mut last_beat = timer::now_us();
    let mut other_packets = 0u32;
    loop {
        watchdog::feed();
        wifi.poll(|m| report(&mut MemLog::steal(), m), |_| other_packets += 1)?;
        let now = timer::now_us();
        if now - last_beat >= 30_000_000 {
            writeln!(
                log,
                "alive {} s, {other_packets} non-Wi-Fi packets",
                now / 1_000_000
            )
            .ok();
            last_beat = now;
        }
        timer::delay_us(1_000);
    }
}

/// Logs a message that is not a command's reply.
fn report(log: &mut MemLog, m: Message<'_>) {
    let p = m.payload();
    match (m.kind, m.id) {
        // A station that left has no IE length or IEs.
        (kind::EVENT, event::NEW_STATION) if p.len() >= 7 => {
            let action = if p[0] == 1 { "joined" } else { "left" };
            writeln!(
                log,
                "station {:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x} {action}",
                p[1], p[2], p[3], p[4], p[5], p[6]
            )
            .ok();
        }
        (kind::EVENT, event::STA_LUT_INDEX) if p.len() >= 11 => {
            writeln!(
                log,
                "station table: ctx {} action {} index {} for {:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}, HT {} VHT {}",
                p[0], p[1], p[2], p[3], p[4], p[5], p[6], p[7], p[8], p[9], p[10]
            )
            .ok();
        }
        (kind::EVENT, event::SDIO_FLOWCON) if p.len() >= 4 => {
            writeln!(log, "credits +{} +{} +{} +{}", p[0], p[1], p[2], p[3]).ok();
        }
        // Wi-Fi Display statistics, every second.
        (kind::EVENT, 0xF9) => {}
        (kind::EVENT, id) => {
            writeln!(
                log,
                "event {id:#04x}, {} bytes: {:02x?}",
                p.len(),
                &p[..p.len().min(16)]
            )
            .ok();
        }
        // The firmware's packet log, only for debugging.
        (5, _) => {}
        (kind::RX_DATA, _) => {
            writeln!(
                log,
                "data on channel {}, {} bytes",
                m.channel,
                m.bytes.len()
            )
            .ok();
        }
        (k, id) => {
            writeln!(
                log,
                "channel {} type {k} id {id:#04x}, {} bytes",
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
