//! Boots the UWE5622's firmware and asks it for its version (see
//! docs/uwe5622-protocol.md): load `wcnmodem.bin`, run the handshake to
//! ready, then send `at+spatgetcp2info` and `at+armlog=0` and print the
//! replies.
//!
//! sunxi-run must put the firmware in DRAM:
//!
//! ```text
//! cargo run --release --bin uwe-boot -- --data 0x41000000=artifacts/uwe5622/wcnmodem.bin
//! ```

#![no_std]
#![no_main]

use core::fmt::Write;
use core::slice;
use sunxi_hal::{memlog::MemLog, timer, uwe5622, watchdog};

sunxi_hal::entry!(main);

/// Where sunxi-run's `--data` puts the firmware: its length, then its bytes.
const FIRMWARE: usize = 0x4100_0000;

fn main() -> ! {
    watchdog::start(16_000);
    timer::init();
    let mut log = MemLog::new();
    writeln!(log, "\nsunxi-hal {} uwe-boot", env!("FIRMWARE_VERSION")).ok();

    let start = timer::now_us();
    match uwe5622::boot(firmware(), watchdog::feed) {
        Ok(mut card) => {
            let ms = (timer::now_us() - start) / 1000;
            writeln!(log, "firmware ready after {ms} ms").ok();
            let mut buf = [0u8; 6 * uwe5622::BLOCK_SIZE as usize];
            let mut reply = [0u8; 128];
            let mut log_packets = 0;
            for command in ["at+spatgetcp2info", "at+armlog=0"] {
                match uwe5622::at(&mut card, command, &mut buf, &mut reply, |_| {
                    log_packets += 1;
                }) {
                    Ok(text) => {
                        let text = core::str::from_utf8(text).unwrap_or("(not UTF-8)");
                        writeln!(log, "{command}: {text}").ok();
                    }
                    Err(e) => {
                        writeln!(log, "{command}: {e:?}").ok();
                    }
                }
                watchdog::feed();
            }
            writeln!(log, "{log_packets} other packets meanwhile").ok();
            writeln!(log, "UWE BOOT DONE").ok();
        }
        Err(e) => {
            writeln!(log, "UWE BOOT FAILED: {e:?}").ok();
        }
    }
    loop {
        watchdog::feed();
    }
}

/// The firmware sunxi-run put in DRAM.
#[allow(unsafe_code)]
fn firmware() -> &'static [u8] {
    // SAFETY: sunxi-run's `--data` wrote the length and then that many
    // bytes at FIRMWARE, in DRAM that U-Boot's SPL set up; nothing writes
    // there while this program runs.
    unsafe {
        let len = core::ptr::read_volatile(FIRMWARE as *const u32) as usize;
        slice::from_raw_parts((FIRMWARE + 4) as *const u8, len)
    }
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    writeln!(MemLog::steal(), "\npanic: {info}").ok();
    loop {}
}
