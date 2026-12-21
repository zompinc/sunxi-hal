//! Checks the SD card slot through the `sd-card` crate: identifies the
//! card, reads its first 4 MiB and times it, then rewrites 1 MiB near the
//! end of the card with the bytes it already holds and reads it back, so
//! the write path runs without changing the card.
//!
//! It logs to the memory console, so it runs on core 1 while FEL goes on
//! answering on core 0:
//!
//! ```text
//! sunxi-run sd-card.elf --until "SD CARD"
//! ```

#![no_std]
#![no_main]

use core::fmt::Write;
use sunxi_hal::mmc::{
    Mmc,
    sd_card::{BLOCK_SIZE, Block, Card},
};
use sunxi_hal::{memlog::MemLog, mmu, timer, watchdog};

sunxi_hal::entry!(main);

/// Where the reads go: above the program and its stack (firmware/build.rs
/// gives them 16 MiB).
const BUF: usize = 0x4200_0000;
/// Blocks in each read or write: 64 KiB.
const PIECE: usize = 128;
/// Bytes the read test reads, from block 0.
const READ_BYTES: usize = 4 << 20;
/// Bytes the rewrite test rewrites, ending this far before the card's end.
const REWRITE_BYTES: usize = 1 << 20;

fn main() -> ! {
    watchdog::start(8000);
    timer::init();
    mmu::enable();
    let mut log = MemLog::new();
    writeln!(log, "\nsunxi-hal {} sd-card", env!("FIRMWARE_VERSION")).ok();

    let t0 = timer::now_us();
    let mut card = match Card::new(Mmc::card_slot()) {
        Ok(card) => card,
        Err(e) => halt(&mut log, format_args!("SD CARD FAILED: {e:?}")),
    };
    let blocks = card.blocks();
    writeln!(
        log,
        "card: {} MiB, {} Hz{}, ready in {} ms",
        (blocks * BLOCK_SIZE as u64) >> 20,
        card.clock_hz(),
        if card.high_speed() {
            " (high speed)"
        } else {
            ""
        },
        (timer::now_us() - t0) / 1000
    )
    .ok();

    let buf = dram(BUF, READ_BYTES / BLOCK_SIZE);
    let t0 = timer::now_us();
    for (i, piece) in buf.chunks_mut(PIECE).enumerate() {
        watchdog::feed();
        if let Err(e) = card.read((i * PIECE) as u64, piece) {
            halt(&mut log, format_args!("SD CARD FAILED reading: {e:?}"));
        }
    }
    let us = timer::now_us() - t0;
    writeln!(
        log,
        "read {} KiB in {} ms ({} KiB/s); block 0 ends {:02x} {:02x}",
        READ_BYTES >> 10,
        us / 1000,
        READ_BYTES as u64 * 1_000_000 / 1024 / us.max(1),
        buf[0][510],
        buf[0][511]
    )
    .ok();

    let count = REWRITE_BYTES / BLOCK_SIZE;
    let start = blocks - 2048 - count as u64;
    let (old, again) = dram(BUF, 2 * count).split_at_mut(count);
    if let Err(e) = rewrite(&mut card, &mut log, start, old, again) {
        halt(&mut log, format_args!("SD CARD FAILED rewriting: {e}"));
    }
    halt(&mut log, format_args!("SD CARD OK"))
}

/// Reads `old.len()` blocks from `start`, writes them back unchanged,
/// timing it, and checks a second read matches.
fn rewrite(
    card: &mut Card<Mmc>,
    log: &mut MemLog,
    start: u64,
    old: &mut [Block],
    again: &mut [Block],
) -> Result<(), &'static str> {
    for (i, piece) in old.chunks_mut(PIECE).enumerate() {
        watchdog::feed();
        card.read(start + (i * PIECE) as u64, piece)
            .map_err(|_| "the first read")?;
    }
    let t0 = timer::now_us();
    for (i, piece) in old.chunks(PIECE).enumerate() {
        watchdog::feed();
        card.write(start + (i * PIECE) as u64, piece)
            .map_err(|_| "the write")?;
    }
    let us = timer::now_us() - t0;
    for (i, piece) in again.chunks_mut(PIECE).enumerate() {
        watchdog::feed();
        card.read(start + (i * PIECE) as u64, piece)
            .map_err(|_| "the second read")?;
    }
    if old != again {
        return Err("the second read differs");
    }
    let bytes = old.len() * BLOCK_SIZE;
    writeln!(
        log,
        "rewrote {} KiB at block {start} in {} ms ({} KiB/s); reads back the same",
        bytes >> 10,
        us / 1000,
        bytes as u64 * 1_000_000 / 1024 / us.max(1)
    )
    .ok();
    Ok(())
}

/// `count` blocks of DRAM at `at`.
#[allow(unsafe_code)]
fn dram(at: usize, count: usize) -> &'static mut [Block] {
    // SAFETY: DRAM above the program and its stack, which nothing else
    // uses; each call's range is used only until the next call.
    unsafe { core::slice::from_raw_parts_mut(at as *mut Block, count) }
}

fn halt(log: &mut MemLog, last: core::fmt::Arguments) -> ! {
    writeln!(log, "{last}").ok();
    loop {
        watchdog::feed();
    }
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    writeln!(MemLog::steal(), "\nSD CARD FAILED: panic: {info}").ok();
    loop {}
}
