//! Boots the UWE5622's firmware, following the feasibility report's boot
//! sequence: power up, SDIO at 12 MHz on 4 bits, check the chip ID, write
//! `wcnmodem.bin` to chip address `0x4050_0000`, release the chip's CPU, and
//! watch the handshake word for its first value, `0xF0F0F0F1`.
//!
//! First it writes a test pattern to the same chip RAM and reads it back, in
//! both CMD53 addressing modes, to find which one the window wants.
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
use sunxi_hal::{
    ccu::MmcSource,
    memlog::MemLog,
    mmc::Mmc,
    sdio::{self, Addressing, Sdio},
    timer, uwe5622, watchdog,
};

sunxi_hal::entry!(main);

/// Where sunxi-run's `--data` puts the firmware: its length, then its bytes.
const FIRMWARE: usize = 0x4100_0000;
/// Where the firmware goes in the chip.
const LOAD_ADDR: u32 = 0x4050_0000;
/// Bit 0 holds the chip's CPU in reset.
const CPU_RESET: u32 = 0x4008_8288;
/// The handshake word the firmware writes as it starts.
const SYNC: u32 = 0x405E_73B0;
/// The first value it writes there.
const SYNC_STARTED: u32 = 0xF0F0_F0F1;

fn main() -> ! {
    watchdog::start(16_000);
    timer::init();
    let mut log = MemLog::new();
    writeln!(log, "\nsunxi-hal {} uwe-boot", env!("FIRMWARE_VERSION")).ok();
    match run(&mut log) {
        Ok(()) => writeln!(log, "UWE BOOT DONE").ok(),
        Err(e) => writeln!(log, "UWE BOOT FAILED: {e:?}").ok(),
    };
    loop {
        watchdog::feed();
    }
}

fn run(log: &mut MemLog) -> Result<(), sdio::Error> {
    uwe5622::power_up();
    let mut mmc = Mmc::new(1);
    mmc.set_clock(MmcSource::Osc24M, 400_000)?;
    let mut card = Sdio::init(mmc)?;
    card.set_4bit()?;
    card.mmc().set_clock(MmcSource::Osc24M, 12_000_000)?;
    card.enable_function(1)?;
    card.set_block_size(1, uwe5622::BLOCK_SIZE)?;
    let id = uwe5622::read_word(&mut card, uwe5622::CHIP_ID)?;
    writeln!(log, "chip ID {id:#010x}").ok();

    let Some(addressing) = write_test(log, &mut card)? else {
        writeln!(log, "neither addressing mode round-trips").ok();
        return Ok(());
    };

    let firmware = firmware();
    writeln!(log, "firmware: {} bytes in DRAM", firmware.len()).ok();
    let start = timer::now_us();
    for (i, chunk) in firmware.chunks(32 * 1024).enumerate() {
        let addr = LOAD_ADDR + u32::try_from(i * 32 * 1024).expect("under 4 GiB");
        uwe5622::write(&mut card, addr, addressing, chunk)?;
        watchdog::feed();
    }
    let ms = (timer::now_us() - start) / 1000;
    writeln!(log, "written to {LOAD_ADDR:#x} in {ms} ms").ok();

    let mut back = [0u8; 4096];
    let mut mismatched = 0;
    for (i, chunk) in firmware.chunks(back.len()).enumerate() {
        let addr = LOAD_ADDR + u32::try_from(i * back.len()).expect("under 4 GiB");
        let back = &mut back[..chunk.len()];
        uwe5622::read(&mut card, addr, addressing, back)?;
        if back != chunk {
            mismatched += 1;
        }
        watchdog::feed();
    }
    writeln!(log, "read back: {mismatched} 4 KiB chunks differ").ok();
    if mismatched != 0 {
        return Ok(());
    }

    let reset = uwe5622::read_word(&mut card, CPU_RESET)?;
    uwe5622::write_word(&mut card, CPU_RESET, reset & !1)?;
    writeln!(log, "CPU reset {reset:#010x} -> {:#010x}", reset & !1).ok();

    let start = timer::now_us();
    let mut last = None;
    while timer::now_us() - start < 3_000_000 {
        let sync = uwe5622::read_word(&mut card, SYNC)?;
        if last != Some(sync) {
            let ms = (timer::now_us() - start) / 1000;
            writeln!(log, "{ms:5} ms: handshake {sync:#010x}").ok();
            last = Some(sync);
        }
        if sync == SYNC_STARTED {
            writeln!(log, "firmware started").ok();
            return Ok(());
        }
        timer::delay_us(20_000);
        watchdog::feed();
    }
    writeln!(log, "no {SYNC_STARTED:#010x} within 3 s").ok();
    Ok(())
}

/// Writes 2 KiB of a pattern where the firmware will go and reads it back in
/// each addressing mode; returns the first that round-trips, if any.
fn write_test(log: &mut MemLog, card: &mut Sdio) -> Result<Option<Addressing>, sdio::Error> {
    let mut pattern = [0u8; 2048];
    for (i, byte) in pattern.iter_mut().enumerate() {
        let [lo, hi, ..] = i.to_le_bytes();
        *byte = lo.wrapping_mul(31).wrapping_add(hi);
    }
    let mut found = None;
    for addressing in [Addressing::Fixed, Addressing::Incrementing] {
        uwe5622::write(card, LOAD_ADDR, addressing, &pattern)?;
        let mut back = [0u8; 2048];
        uwe5622::read(card, LOAD_ADDR, addressing, &mut back)?;
        let ok = back == pattern;
        writeln!(
            log,
            "write test ({addressing:?}): {}",
            if ok { "round-trips" } else { "DIFFERS" }
        )
        .ok();
        if !ok {
            writeln!(log, "  first bytes back: {:02x?}", &back[..16]).ok();
        }
        if ok && found.is_none() {
            found = Some(addressing);
        }
    }
    Ok(found)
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
