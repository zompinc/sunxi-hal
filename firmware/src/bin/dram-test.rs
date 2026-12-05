//! Milestone 2: runs from DRAM, which U-Boot's SPL set up before sunxi-run
//! loaded this program at its start (`0x4000_0000`). Finds how much DRAM there
//! is by where it wraps around, then writes and reads back a pattern.

#![no_std]
#![no_main]

use core::fmt::Write;
use core::ptr;
use sunxi_hal::{timer, uart::Uart0, watchdog};

sunxi_hal::entry!(main);

const DRAM_BASE: usize = 0x4000_0000;
/// Above the program and its stack (firmware/build.rs gives them 16 MiB).
const FREE: usize = DRAM_BASE + 0x0100_0000;
/// How much of the free DRAM the pattern test covers.
const TEST_BYTES: usize = 16 << 20;

fn main() -> ! {
    watchdog::start(4000);
    timer::init();
    let mut uart = Uart0::new(115_200);
    writeln!(
        uart,
        "\nsunxi-hal {} dram-test: EL{}, running from {:#x}",
        env!("FIRMWARE_VERSION"),
        timer::current_el(),
        main as fn() -> ! as usize,
    )
    .ok();

    match dram_size() {
        Some(size) => writeln!(uart, "DRAM wraps at {} MiB", size >> 20).ok(),
        None => writeln!(uart, "DRAM does not wrap below 2048 MiB").ok(),
    };

    let start = timer::now_us();
    let errors = pattern_test(FREE, TEST_BYTES);
    let ms = (timer::now_us() - start) / 1000;
    writeln!(
        uart,
        "pattern test: {} MiB at {FREE:#x}, {errors} errors, {ms} ms",
        TEST_BYTES >> 20
    )
    .ok();
    writeln!(
        uart,
        "{}",
        if errors == 0 {
            "DRAM OK"
        } else {
            "DRAM FAILED"
        }
    )
    .ok();

    loop {
        uart.poll_reset_request();
        watchdog::feed();
    }
}

#[allow(unsafe_code)]
fn read(addr: usize) -> u64 {
    // SAFETY: the callers pass 8-byte aligned addresses in DRAM, which SPL
    // set up, above this program and its stack.
    unsafe { ptr::read_volatile(addr as *const u64) }
}

#[allow(unsafe_code)]
fn write(addr: usize, value: u64) {
    // SAFETY: as for `read`.
    unsafe { ptr::write_volatile(addr as *mut u64, value) }
}

/// The smallest power of two from 256 MiB to 2 GiB at which DRAM wraps back
/// onto itself, which is its size.
fn dram_size() -> Option<usize> {
    const MARKER: u64 = 0xA5A5_5A5A_0F0F_F0F0;
    for shift in 28..=31 {
        let size = 1usize << shift;
        write(FREE, MARKER);
        write(FREE + size, size as u64);
        if read(FREE) == size as u64 {
            return Some(size);
        }
        watchdog::feed();
    }
    None
}

/// Writes a pattern that differs at every address, reads it back, and counts
/// the 8-byte words that came back wrong.
fn pattern_test(base: usize, len: usize) -> usize {
    let pattern = |addr: usize| (addr as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    for addr in (base..base + len).step_by(8) {
        write(addr, pattern(addr));
        if addr % (1 << 20) == 0 {
            watchdog::feed();
        }
    }
    let mut errors = 0;
    for addr in (base..base + len).step_by(8) {
        if read(addr) != pattern(addr) {
            errors += 1;
        }
        if addr % (1 << 20) == 0 {
            watchdog::feed();
        }
    }
    errors
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    let mut uart = Uart0::steal();
    writeln!(uart, "\npanic: {info}").ok();
    // No more feeding: the watchdog resets the board into FEL.
    loop {
        uart.poll_reset_request();
    }
}
