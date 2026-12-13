//! Writes an image to the SPI NOR flash from offset 0: the file `sunxi-run
//! --data` put at `IMAGE` (its length as a 32-bit word, then its bytes).
//! Sectors that already hold the right bytes are left alone; each written
//! sector is read back. Then the boot log is cleared, so slot A boots
//! (`sunxi_hal::flash_boot`); the rest of the flash past the image is not
//! touched.
//!
//! ```text
//! sunxi-run spi-write.elf --data 0x44000000=flash.img --until "SPI WRITE OK" --fail FAILED
//! ```
//!
//! Back the flash up first (spi-flash).

#![no_std]
#![no_main]

use core::fmt::Write;
use embedded_storage::nor_flash::{NorFlash, ReadNorFlash};
use sunxi_hal::{
    flash_boot::{self, BootLog},
    memlog::MemLog,
    spi_nor::SECTOR,
    timer, watchdog,
};

sunxi_hal::entry!(main);

/// Where `sunxi-run --data` puts the image.
const IMAGE: usize = 0x4400_0000;

fn main() -> ! {
    watchdog::start(8000);
    timer::init();
    let mut log = MemLog::new();
    writeln!(log, "\nsunxi-hal {} spi-write", env!("FIRMWARE_VERSION")).ok();
    let mut flash = match flash_boot::flash() {
        Ok(flash) => flash,
        Err(e) => halt(&mut log, format_args!("SPI WRITE FAILED: {e:?}")),
    };
    let len = dram(IMAGE, 4);
    let len = u32::from_le_bytes([len[0], len[1], len[2], len[3]]) as usize;
    if len == 0 || len > flash.capacity() {
        halt(
            &mut log,
            format_args!("SPI WRITE FAILED: image length {len:#x} (no --data at {IMAGE:#x}?)"),
        );
    }
    let image = dram(IMAGE + 4, len);
    writeln!(log, "image {len:#x} bytes").ok();

    let t0 = timer::now_us();
    let (mut written, mut same) = (0, 0);
    let mut sector = [0u8; SECTOR];
    for (i, want) in image.chunks(SECTOR).enumerate() {
        watchdog::feed();
        // Lossless: the flash is at most 16 MiB.
        #[expect(clippy::cast_possible_truncation, reason = "under 4 GiB")]
        let at = (i * SECTOR) as u32;
        let have = &mut sector[..want.len()];
        if let Err(e) = flash.read(at, have) {
            halt(
                &mut log,
                format_args!("SPI WRITE FAILED: read {at:#x}: {e:?}"),
            );
        }
        if have == want {
            same += 1;
            continue;
        }
        let result = flash
            .erase(at, at + u32::try_from(SECTOR).expect("4 KiB"))
            .and_then(|()| flash.write(at, want))
            .and_then(|()| flash.read(at, have));
        if let Err(e) = result {
            halt(
                &mut log,
                format_args!("SPI WRITE FAILED: at {at:#x}: {e:?}"),
            );
        }
        if have != want {
            halt(
                &mut log,
                format_args!("SPI WRITE FAILED: {at:#x} reads back different"),
            );
        }
        written += 1;
    }
    if let Err(e) = BootLog::open(&mut flash).and_then(|mut boot| boot.reset()) {
        halt(
            &mut log,
            format_args!("SPI WRITE FAILED: clearing the boot log: {e:?}"),
        );
    }
    halt(
        &mut log,
        format_args!(
            "SPI WRITE OK: {written} sectors written, {same} already right, in {} ms",
            (timer::now_us() - t0) / 1000
        ),
    );
}

#[allow(unsafe_code)]
fn dram(at: usize, len: usize) -> &'static [u8] {
    // SAFETY: `sunxi-run --data` wrote the image there before the program
    // started, above the 16 MiB the linker script gives the program; nothing
    // writes to it while this runs. The data cache is off, so the bytes come
    // from DRAM.
    unsafe { core::slice::from_raw_parts(at as *const u8, len) }
}

/// Logs the last line and keeps the watchdog fed, so the console stays
/// readable until the runner resets the board.
fn halt(log: &mut MemLog, last: core::fmt::Arguments) -> ! {
    writeln!(log, "{last}").ok();
    loop {
        watchdog::feed();
    }
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    writeln!(MemLog::steal(), "\nSPI WRITE FAILED: panic: {info}").ok();
    loop {}
}
