//! Reads the SPI NOR flash: prints its JEDEC ID and the start of what it
//! holds, then copies all of it to DRAM at `DUMP` at 12 MHz and prints the
//! SHA-256. Reads it again at each of the faster `RATES` and checks each
//! read matches the first. Then checks erase and program on
//! one sector, `SCRATCH`, only if it is blank (all `FF`), and leaves it
//! blank again; the rest of the flash is only read.
//!
//! It logs to the memory console, so it runs on core 1 while FEL goes on
//! answering on core 0, and the copy can be read back over USB:
//!
//! ```text
//! sunxi-run spi-flash.elf --until "SPI DUMP" --read 0x42000000+0x1000000=flash.bin
//! ```

#![no_std]
#![no_main]

use core::fmt::Write;
use embedded_storage::nor_flash::{NorFlash as _, ReadNorFlash};
use sha2::{Digest as _, Sha256};
use sunxi_hal::{
    memlog::MemLog,
    mmu,
    spi::Spi0,
    spi_nor::{self, SpiNor},
    timer, watchdog,
};

sunxi_hal::entry!(main);

/// Where the copy goes: above the program and its stack (firmware/build.rs
/// gives them 16 MiB), with room for a second copy after it.
const DUMP: usize = 0x4200_0000;
/// The bus clock of the first read, which the others are checked against.
const HZ: u32 = 12_000_000;
/// The faster bus clocks to check.
const RATES: [u32; 4] = [24_000_000, 40_000_000, 60_000_000, 100_000_000];
/// The sector the write check uses: blank in the Orange Pi's factory image
/// (between its boot0 and U-Boot).
const SCRATCH: u32 = 0xB_0000;
/// Read in pieces this size, feeding the watchdog between them.
const PIECE: usize = 1 << 20;

fn main() -> ! {
    watchdog::start(8000);
    timer::init();
    mmu::enable();
    let mut log = MemLog::new();
    writeln!(log, "\nsunxi-hal {} spi-flash", env!("FIRMWARE_VERSION")).ok();
    let spi = Spi0::new(HZ);
    writeln!(log, "SPI0 at {} Hz", spi.hz()).ok();
    let mut flash = match SpiNor::new(spi) {
        Ok(flash) => flash,
        Err(e) => halt(&mut log, format_args!("SPI DUMP FAILED: {e:?}")),
    };
    let [maker, kind, size] = flash.jedec_id();
    let capacity = flash.capacity();
    writeln!(
        log,
        "JEDEC ID {maker:02x} {kind:02x} {size:02x}: {} KiB",
        capacity >> 10
    )
    .ok();

    let mut head = [0u8; 48];
    if let Err(e) = flash.read(0, &mut head) {
        halt(&mut log, format_args!("SPI DUMP FAILED: {e:?}"));
    }
    write!(log, "offset 0:").ok();
    for b in &head[..16] {
        write!(log, " {b:02x}").ok();
    }
    // The boot ROM looks for this signature at offset 4.
    let egon = &head[4..12] == b"eGON.BT0";
    writeln!(log, "\neGON.BT0 header at 0: {egon}").ok();

    let t0 = timer::now_us();
    if !copy(&mut flash, &mut log, DUMP, capacity) {
        halt(&mut log, format_args!("SPI DUMP FAILED"));
    }
    writeln!(
        log,
        "read {} KiB in {} ms",
        capacity >> 10,
        (timer::now_us() - t0) / 1000
    )
    .ok();
    for hz in RATES {
        let spi = Spi0::new(hz);
        let rate = spi.hz();
        flash = match SpiNor::new(spi) {
            Ok(flash) => flash,
            Err(e) => halt(&mut log, format_args!("SPI DUMP FAILED at {hz} Hz: {e:?}")),
        };
        let t0 = timer::now_us();
        let read = copy(&mut flash, &mut log, DUMP + capacity, capacity);
        let ms = (timer::now_us() - t0) / 1000;
        let same = read && dram(DUMP, capacity) == dram(DUMP + capacity, capacity);
        writeln!(
            log,
            "at {rate} Hz: read in {ms} ms, {}",
            if same { "matches" } else { "DIFFERS" }
        )
        .ok();
        if !same {
            halt(&mut log, format_args!("SPI DUMP FAILED"));
        }
    }
    // FEL reads DRAM directly, past this core's data cache.
    mmu::clean(DUMP, capacity);
    let digest = Sha256::digest(dram(DUMP, capacity));
    write!(log, "sha256 ").ok();
    for b in digest {
        write!(log, "{b:02x}").ok();
    }
    writeln!(log).ok();
    writeln!(log, "SPI DUMP OK: {capacity:#x} bytes at {DUMP:#x}").ok();
    match write_check(&mut flash) {
        Ok(()) => halt(&mut log, format_args!("SPI WRITE OK at {SCRATCH:#x}")),
        Err(why) => halt(&mut log, format_args!("SPI WRITE FAILED: {why}")),
    }
}

/// Programs a pattern into the blank sector `SCRATCH` in two writes, the
/// first ending mid-page so the second crosses page boundaries, reads it
/// back, and erases it again.
fn write_check(flash: &mut SpiNor) -> Result<(), &'static str> {
    let mut sector = [0u8; spi_nor::SECTOR];
    flash.read(SCRATCH, &mut sector).map_err(|_| "read")?;
    if sector.iter().any(|&b| b != 0xFF) {
        return Err("the scratch sector is not blank; leaving it alone");
    }
    let mut pattern = [0u8; spi_nor::SECTOR];
    for (i, b) in pattern.iter_mut().enumerate() {
        // Not a multiple of the page size, so no two pages match.
        #[expect(clippy::cast_possible_truncation, reason = "wraps on purpose")]
        let v = (i * 7 + i / 251) as u8;
        *b = v;
    }
    let (first, second) = pattern.split_at(200);
    flash.write(SCRATCH, first).map_err(|_| "program")?;
    flash.write(SCRATCH + 200, second).map_err(|_| "program")?;
    flash.read(SCRATCH, &mut sector).map_err(|_| "read")?;
    let written = sector == pattern;
    // The way async code erases: start it, then poll between other work.
    flash.start_erase(SCRATCH).map_err(|_| "erase")?;
    let t0 = timer::now_us();
    while flash.is_busy().map_err(|_| "status")? {
        if timer::now_us() - t0 > 2_000_000 {
            return Err("the erase did not finish in 2 s");
        }
    }
    flash.read(SCRATCH, &mut sector).map_err(|_| "read")?;
    let blank = sector.iter().all(|&b| b == 0xFF);
    match (written, blank) {
        (true, true) => Ok(()),
        (false, _) => Err("what was read back differs from what was programmed"),
        (true, false) => Err("the sector is not blank after the erase"),
    }
}

/// Reads the whole flash to `at`; returns whether every read succeeded.
fn copy(flash: &mut SpiNor, log: &mut MemLog, at: usize, capacity: usize) -> bool {
    for offset in (0..capacity).step_by(PIECE) {
        let piece = &mut dram_mut(at, capacity)[offset..offset + PIECE];
        // Lossless: the flash is at most 16 MiB.
        #[expect(clippy::cast_possible_truncation, reason = "under 4 GiB")]
        if let Err(e) = flash.read(offset as u32, piece) {
            writeln!(log, "read at {offset:#x}: {e:?}").ok();
            return false;
        }
        watchdog::feed();
    }
    true
}

/// The DRAM above the program, as bytes.
fn dram(at: usize, len: usize) -> &'static [u8] {
    dram_mut(at, len)
}

#[allow(unsafe_code)]
fn dram_mut(at: usize, len: usize) -> &'static mut [u8] {
    // SAFETY: `at..at + len` lies in DRAM that nothing else in this program
    // uses (above the 16 MiB the linker script gives it, and below 1 GiB),
    // and the program is single-threaded.
    unsafe { core::slice::from_raw_parts_mut(at as *mut u8, len) }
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
    writeln!(MemLog::steal(), "\nSPI DUMP FAILED: panic: {info}").ok();
    loop {}
}
