//! Writes a slot image (`sunxi-run --slot`) to the slot an update would
//! use and asks for it to be tried at the next boot: the update path
//! without the network. The image is the file `sunxi-run --data` put at
//! `IMAGE`; it goes to the flash in 1 KiB pieces, as it would arrive from a
//! socket.
//!
//! ```text
//! sunxi-run slot-write.elf --data 0x44000000=slot.img --until "SLOT WRITE OK" --fail FAILED
//! sunxi-run boot-select.elf --until "WIFI AP READY"
//! ```

#![no_std]
#![no_main]

use core::fmt::Write;
use sunxi_hal::flash_boot::{self, LAYOUT, SlotWriter};
use sunxi_hal::{memlog::MemLog, sunxi_run, timer, watchdog};

sunxi_hal::entry!(main);

/// Where `sunxi-run --data` puts the image.
const IMAGE: usize = 0x4400_0000;
/// How many boots the new slot gets to confirm itself.
const TRIES: u8 = 3;

fn main() -> ! {
    watchdog::start(16_000);
    timer::init();
    let mut log = MemLog::new();
    writeln!(log, "\nsunxi-hal {} slot-write", env!("FIRMWARE_VERSION")).ok();
    // SAFETY: sunxi-run's --data wrote the image there, above the program,
    // and nothing else touches it.
    #[allow(unsafe_code)]
    let image = unsafe { sunxi_run::data(IMAGE) };
    let mut flash = flash_boot::flash().unwrap_or_else(|e| panic!("no flash: {e:?}"));
    let state = flash_boot::boot_log(&mut flash)
        .unwrap_or_else(|e| panic!("reading the boot log: {e:?}"))
        .state();
    let slot = flash_boot::update_slot(&state);
    writeln!(
        log,
        "{state:?}; writing {} bytes to slot {slot}",
        image.len()
    )
    .ok();

    let t0 = timer::now_us();
    let mut writer = SlotWriter::new(&mut flash, &LAYOUT, slot);
    for piece in image.chunks(1024) {
        watchdog::feed();
        writer
            .write(piece)
            .unwrap_or_else(|e| panic!("writing: {e:?}"));
    }
    let (flash, header) = writer
        .finish()
        .unwrap_or_else(|e| panic!("checking: {e:?}"));
    let ms = (timer::now_us() - t0) / 1000;
    flash_boot::boot_log(flash)
        .and_then(|mut log| log.try_slot(slot, TRIES))
        .unwrap_or_else(|e| panic!("writing the boot log: {e:?}"));
    writeln!(
        log,
        "SLOT WRITE OK: slot {slot}, {} bytes, {} entries, in {ms} ms; {TRIES} tries from the next boot",
        header.length,
        header.entries().len()
    )
    .ok();
    loop {
        watchdog::feed();
    }
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    writeln!(MemLog::steal(), "\nSLOT WRITE FAILED: {info}").ok();
    loop {}
}
