//! Checks the MMU and data cache: times a pattern test over DRAM with the
//! cache off, turns it on with `mmu::enable`, and times it again. Output
//! after the switch also shows that the memory console still reaches FEL.

#![no_std]
#![no_main]

use core::fmt::Write;
use core::ptr;
use sunxi_hal::{memlog::MemLog, mmu, timer, watchdog};

sunxi_hal::entry!(main);

/// Above the program and its stack (firmware/build.rs gives them 16 MiB).
const FREE: usize = 0x4100_0000;
/// How much DRAM each pass covers: far more than the 1 MiB L2 cache, so the
/// read-back comes from memory.
const TEST_BYTES: usize = 16 << 20;

fn main() -> ! {
    watchdog::start(8000);
    timer::init();
    let mut log = MemLog::new();
    writeln!(log, "\nsunxi-hal {} cache-check", env!("FIRMWARE_VERSION")).ok();
    let before = pass(&mut log, "cache off");
    mmu::enable();
    writeln!(log, "MMU on: {}", mmu::enabled()).ok();
    let after = pass(&mut log, "cache on");
    let sum = small_work();
    writeln!(log, "{sum:#x}").ok();
    let ok = before == 0 && after == 0 && mmu::enabled();
    writeln!(log, "{}", if ok { "CACHE OK" } else { "CACHE FAILED" }).ok();
    loop {
        watchdog::feed();
    }
}

/// Writes and reads back the pattern, logging the time each half took.
fn pass(log: &mut MemLog, name: &str) -> usize {
    let t0 = timer::now_us();
    for addr in (FREE..FREE + TEST_BYTES).step_by(8) {
        write(addr, pattern(addr));
        if addr % (1 << 20) == 0 {
            watchdog::feed();
        }
    }
    let t1 = timer::now_us();
    let mut errors = 0;
    for addr in (FREE..FREE + TEST_BYTES).step_by(8) {
        if read(addr) != pattern(addr) {
            errors += 1;
        }
        if addr % (1 << 20) == 0 {
            watchdog::feed();
        }
    }
    let t2 = timer::now_us();
    writeln!(
        log,
        "{name}: {} MiB written in {} ms, read in {} ms, {errors} errors",
        TEST_BYTES >> 20,
        (t1 - t0) / 1000,
        (t2 - t1) / 1000
    )
    .ok();
    errors
}

/// Sums a 16 KiB table many times: data that fits in the cache, like a
/// network stack's buffers.
fn small_work() -> u64 {
    let mut table = [0u64; 2048];
    for (i, v) in table.iter_mut().enumerate() {
        *v = pattern(i);
    }
    let t0 = timer::now_us();
    let mut sum = 0u64;
    for _ in 0..256 {
        for v in &table {
            sum = sum.wrapping_add(core::hint::black_box(*v));
        }
        watchdog::feed();
    }
    writeln!(
        MemLog::steal(),
        "256 passes over 16 KiB in {} us",
        timer::now_us() - t0
    )
    .ok();
    sum
}

fn pattern(addr: usize) -> u64 {
    (addr as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
}

#[allow(unsafe_code)]
fn read(addr: usize) -> u64 {
    // SAFETY: 8-byte aligned addresses in free DRAM above the program.
    unsafe { ptr::read_volatile(addr as *const u64) }
}

#[allow(unsafe_code)]
fn write(addr: usize, value: u64) {
    // SAFETY: as for `read`.
    unsafe { ptr::write_volatile(addr as *mut u64, value) }
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    writeln!(MemLog::steal(), "\npanic: {info}").ok();
    loop {}
}
