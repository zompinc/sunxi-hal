//! Brings up the UWE5622's Bluetooth controller and looks around: boot the
//! firmware, run the vendor init from the two `.ini` files, HCI Reset, read
//! the version and address, then inquire for 5 s and list the devices
//! that answer (docs/uwe5622-protocol.md section 8).
//!
//! sunxi-run must put the firmware and both `.ini` files in DRAM:
//!
//! ```text
//! cargo run --release --bin bt-probe -- \
//!     --data 0x41000000=artifacts/uwe5622/wcnmodem.bin \
//!     --data 0x41200000=artifacts/uwe5622/bt_configure_pskey.ini \
//!     --data 0x41210000=artifacts/uwe5622/bt_configure_rf.ini
//! ```

#![no_std]
#![no_main]

use core::fmt::Write;
use core::slice;
use sunxi_hal::{
    memlog::MemLog,
    sha256, timer, uwe5622,
    uwe5622_bt::{Bluetooth, Error, h4},
    watchdog,
};

sunxi_hal::entry!(main);

/// Where sunxi-run's `--data` puts each file: its length, then its bytes.
const FIRMWARE: usize = 0x4100_0000;
const PSKEY_INI: usize = 0x4120_0000;
const RF_INI: usize = 0x4121_0000;
/// The SoC's 16-byte chip ID, in the SID eFuse block.
const CHIP_ID: usize = 0x0300_6200;

const HCI_RESET: u16 = 0x0C03;
const WRITE_INQUIRY_MODE: u16 = 0x0C45;
const READ_LOCAL_VERSION: u16 = 0x1001;
const READ_BD_ADDR: u16 = 0x1009;
const INQUIRY: u16 = 0x0401;

const EVENT_INQUIRY_COMPLETE: u8 = 0x01;
const EVENT_INQUIRY_RESULT_RSSI: u8 = 0x22;
const EVENT_EXTENDED_INQUIRY_RESULT: u8 = 0x2F;

fn main() -> ! {
    watchdog::start(16_000);
    timer::init();
    let mut log = MemLog::new();
    writeln!(log, "\nsunxi-hal {} bt-probe", env!("FIRMWARE_VERSION")).ok();
    match run(&mut log) {
        Ok(()) => writeln!(log, "BT PROBE DONE").ok(),
        Err(e) => writeln!(log, "BT PROBE FAILED: {e:?}").ok(),
    };
    loop {
        watchdog::feed();
    }
}

fn run(log: &mut MemLog) -> Result<(), Error> {
    let card = match uwe5622::boot(data(FIRMWARE), watchdog::feed) {
        Ok(card) => card,
        Err(e) => {
            writeln!(log, "boot failed: {e:?}").ok();
            return Ok(());
        }
    };
    writeln!(log, "firmware ready").ok();
    let mut bt = Bluetooth::new(card);
    let mut buf = [0u8; 2 * uwe5622::BLOCK_SIZE as usize];
    let mut text = [0u8; 128];
    if let Err(e) = uwe5622::at(bt.card(), "at+armlog=0", &mut buf, &mut text, |_| {}) {
        writeln!(log, "at+armlog=0: {e:?}").ok();
    }

    let bd_addr = bd_addr(log);
    let pskey = core::str::from_utf8(data(PSKEY_INI)).unwrap_or("");
    let rf = core::str::from_utf8(data(RF_INI)).unwrap_or("");
    let start = timer::now_us();
    bt.vendor_init(pskey, rf, bd_addr, |p| other(log, p))?;
    let ms = (timer::now_us() - start) / 1000;
    writeln!(log, "vendor init done in {ms} ms").ok();

    let mut reply = [0u8; 258];
    let r = bt.command(HCI_RESET, &[], &mut reply, |p| other(log, p))?;
    writeln!(log, "HCI Reset: {r:02x?}").ok();
    let r = bt.command(READ_LOCAL_VERSION, &[], &mut reply, |p| other(log, p))?;
    // Status, HCI version, revision (2), LMP version, manufacturer (2),
    // LMP subversion (2).
    if let [.., hci, r0, r1, lmp, m0, m1, s0, s1] = *r {
        writeln!(
            log,
            "version: HCI {hci}, revision {:#06x}, LMP {lmp}, manufacturer {:#06x}, subversion {:#06x}",
            u16::from_le_bytes([r0, r1]),
            u16::from_le_bytes([m0, m1]),
            u16::from_le_bytes([s0, s1])
        )
        .ok();
    }
    let r = bt.command(READ_BD_ADDR, &[], &mut reply, |p| other(log, p))?;
    let mut read = [0u8; 6];
    read.copy_from_slice(&r[r.len() - 6..]);
    write!(log, "BD_ADDR: ").ok();
    print_addr(log, read);
    writeln!(
        log,
        "{}",
        if read == bd_addr {
            " (as set)"
        } else {
            " (NOT as set)"
        }
    )
    .ok();

    // Extended inquiry results carry the device name.
    bt.command(WRITE_INQUIRY_MODE, &[2], &mut reply, |p| other(log, p))?;
    // General inquiry access code 0x9E8B33, 4 x 1.28 s, no result limit.
    bt.command(INQUIRY, &[0x33, 0x8B, 0x9E, 4, 0], &mut reply, |p| {
        other(log, p);
    })?;
    writeln!(log, "inquiring for 5 s").ok();
    let start = timer::now_us();
    let mut done = false;
    while !done && timer::now_us() - start < 8_000_000 {
        bt.poll(|p| match p {
            [h4::EVENT, EVENT_INQUIRY_COMPLETE, ..] => done = true,
            _ => other(log, p),
        })?;
        timer::delay_us(5_000);
        watchdog::feed();
    }
    writeln!(
        log,
        "inquiry {}",
        if done { "complete" } else { "did not complete" }
    )
    .ok();
    if bt.dropped() != 0 {
        writeln!(log, "{} receive bytes dropped", bt.dropped()).ok();
    }
    Ok(())
}

/// The BD address Linux gives this board: SHA-256 of the SoC chip ID,
/// digest bytes 6 to 11 as the printed address. Returned least
/// significant byte first, as HCI wants it.
#[allow(unsafe_code)]
fn bd_addr(log: &mut MemLog) -> [u8; 6] {
    let mut id = [0u8; 16];
    for (i, word) in id.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        // SAFETY: reads the SID block's chip ID words, which are read-only
        // device registers.
        let value = unsafe { core::ptr::read_volatile((CHIP_ID + 4 * i) as *const u32) };
        *word = value.to_le_bytes();
    }
    writeln!(log, "chip ID {id:02x?}").ok();
    let digest = sha256::digest_short(&id);
    let mut addr = [0u8; 6];
    for (i, byte) in addr.iter_mut().enumerate() {
        *byte = digest[11 - i];
    }
    write!(log, "BD address from chip ID: ").ok();
    print_addr(log, addr);
    writeln!(log).ok();
    addr
}

/// Prints an address given least significant byte first, in the usual
/// most-significant-first form.
fn print_addr(log: &mut MemLog, addr: [u8; 6]) {
    for (i, byte) in addr.iter().rev().enumerate() {
        write!(log, "{}{byte:02X}", if i == 0 { "" } else { ":" }).ok();
    }
}

/// Logs an HCI packet nobody was waiting for: inquiry results in a
/// readable form, anything else as bytes.
fn other(log: &mut MemLog, p: &[u8]) {
    match p {
        [h4::EVENT, EVENT_EXTENDED_INQUIRY_RESULT, _, _, rest @ ..] if rest.len() >= 14 => {
            let mut addr = [0u8; 6];
            addr.copy_from_slice(&rest[..6]);
            write!(log, "  found ").ok();
            print_addr(log, addr);
            write!(log, " RSSI {}", rest[13].cast_signed()).ok();
            if let Some(name) = eir_name(&rest[14..]) {
                write!(log, " \"").ok();
                for &b in name {
                    log.write_char(if b.is_ascii_graphic() || b == b' ' {
                        char::from(b)
                    } else {
                        '?'
                    })
                    .ok();
                }
                write!(log, "\"").ok();
            }
            writeln!(log).ok();
        }
        [h4::EVENT, EVENT_INQUIRY_RESULT_RSSI, _, n, rest @ ..] => {
            for i in 0..usize::from(*n) {
                if let Some(entry) = rest.get(14 * i..14 * i + 6) {
                    let mut addr = [0u8; 6];
                    addr.copy_from_slice(entry);
                    write!(log, "  found ").ok();
                    print_addr(log, addr);
                    writeln!(log).ok();
                }
            }
        }
        _ => {
            writeln!(log, "  packet {:02x?}", &p[..p.len().min(32)]).ok();
        }
    }
}

/// The local name in extended inquiry response data, if any.
fn eir_name(mut eir: &[u8]) -> Option<&[u8]> {
    while let [len, kind, rest @ ..] = eir {
        let len = usize::from(*len);
        if len == 0 || len - 1 > rest.len() {
            break;
        }
        // Complete or shortened local name.
        if *kind == 0x09 || *kind == 0x08 {
            return Some(&rest[..len - 1]);
        }
        eir = &rest[len - 1..];
    }
    None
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
