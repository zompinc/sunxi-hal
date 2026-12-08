//! Checks the Crypto Engine's TRNG: prints a few seeds and how long one
//! takes, then draws 64 KiB
//! and checks that it looks like noise (no repeated 32-byte block, about
//! half the bits set, every byte value present) and how fast it came.
//! Runs once with the data cache off and once with it on.

#![no_std]
#![no_main]
#![allow(unsafe_code)]

use core::fmt::Write;
use sunxi_hal::{memlog::MemLog, mmu, rng::Trng, timer, watchdog};

sunxi_hal::entry!(main);

/// Bytes drawn for the statistics.
const TOTAL: usize = 64 << 10;
/// Bytes per call; also the block the repeat check compares.
const BLOCK: usize = 32;
/// Blocks per pass.
const BLOCKS_N: usize = TOTAL / BLOCK;
/// Each pass's blocks, in static storage rather than on the stack.
static mut BLOCKS: [[u8; BLOCK]; BLOCKS_N] = [[0; BLOCK]; BLOCKS_N];

fn main() -> ! {
    watchdog::start(8000);
    timer::init();
    let mut log = MemLog::new();
    writeln!(log, "\nsunxi-hal {} rng-check", env!("FIRMWARE_VERSION")).ok();
    let mut trng = Trng::new();
    let off = pass(&mut log, &mut trng, "cache off");
    mmu::enable();
    let on = pass(&mut log, &mut trng, "cache on");
    writeln!(log, "{}", if off && on { "RNG OK" } else { "RNG FAILED" }).ok();
    loop {
        watchdog::feed();
    }
}

fn pass(log: &mut MemLog, trng: &mut Trng, name: &str) -> bool {
    writeln!(log, "{name}:").ok();
    for _ in 0..3 {
        let start = timer::now_us();
        let seed = trng.seed();
        let us = timer::now_us() - start;
        match seed {
            Ok(seed) => {
                write!(log, "  {us:>4} us ").ok();
                for b in seed {
                    write!(log, "{b:02x}").ok();
                }
                writeln!(log).ok();
            }
            Err(e) => {
                writeln!(log, "  error {e:?}").ok();
                return false;
            }
        }
    }
    // SAFETY: only this function uses BLOCKS, and it runs on one core and
    // is not reentered.
    let blocks = unsafe { (&raw mut BLOCKS).as_mut_unchecked() };
    let mut ones = 0u64;
    let mut seen = [false; 256];
    let start = timer::now_us();
    for (i, block) in blocks.iter_mut().enumerate() {
        if let Err(e) = trng.fill_bytes(block) {
            writeln!(log, "  error {e:?} after {} bytes", i * BLOCK).ok();
            return false;
        }
        for &b in block.iter() {
            ones += u64::from(b.count_ones());
            seen[usize::from(b)] = true;
        }
        if i % 256 == 0 {
            watchdog::feed();
        }
    }
    let us = (timer::now_us() - start).max(1);
    let mut repeats = 0;
    for (i, a) in blocks.iter().enumerate() {
        watchdog::feed();
        for b in &blocks[i + 1..] {
            if a == b {
                repeats += 1;
            }
        }
    }
    let bits = TOTAL as u64 * 8;
    // Per mille of bits set: noise gives 500, and 3 standard deviations at
    // 512 Kibit are 2.
    let permille = ones * 1000 / bits;
    let missing = seen.iter().filter(|&&s| !s).count();
    writeln!(
        log,
        "  {} KiB in {} ms ({} KiB/s): {permille}/1000 bits set, {missing} byte values missing, {repeats} repeated blocks",
        TOTAL >> 10,
        us / 1000,
        TOTAL as u64 * 1_000_000 / us / 1024
    )
    .ok();
    (498..=502).contains(&permille) && missing == 0 && repeats == 0
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    writeln!(MemLog::steal(), "PANIC: {info}").ok();
    loop {
        watchdog::feed();
    }
}
