//! First contact with the Wi-Fi and Bluetooth module (a Unisoc UWE5622) on
//! SDIO: powers it up, identifies it on MMC1 at 400 kHz, reads its CCCR and
//! the vendor and device ID from its CIS, then moves to the 4-bit bus at
//! 12 MHz and checks the data lines: it reads the CIS with CMD53, in byte and
//! in block mode, and compares it with what CMD52 reads. Last, it enables
//! function 1 and reads the chip ID through the chip's memory window. Prints
//! to the memory console, so it needs no serial cable.

#![no_std]
#![no_main]

use core::fmt::Write;
use sunxi_hal::{
    ccu::MmcSource,
    gpio::{self, Port, Pull, function},
    memlog::MemLog,
    mmc::Mmc,
    rtc,
    sdio::{self, Addressing, Sdio},
    timer, watchdog,
};

sunxi_hal::entry!(main);

/// The module's reset (`WL_REG_ON`), active low.
const WIFI_RESET: u8 = 18;
/// The 32 kHz clock to the module.
const X32KFOUT: u8 = 10;

fn main() -> ! {
    watchdog::start(4000);
    timer::init();
    let mut log = MemLog::new();
    writeln!(
        log,
        "\nsunxi-hal {} sdio-probe: core {}",
        env!("FIRMWARE_VERSION"),
        timer::core_id()
    )
    .ok();

    power_up_module();
    writeln!(log, "module powered: reset released, 32 kHz clock on").ok();

    if let Err(e) = probe(&mut log) {
        writeln!(log, "SDIO FAILED: {e:?}").ok();
    }
    loop {
        watchdog::feed();
    }
}

/// Routes the SDIO pins at 1.8 V, starts the 32 kHz clock, and takes the
/// module out of reset as Linux's `mmc-pwrseq-simple` does: reset held while
/// the clock starts, then released, then 200 ms for the module to wake.
fn power_up_module() {
    gpio::set_function(Port::G, WIFI_RESET, function::OUTPUT);
    gpio::write(Port::G, WIFI_RESET, false);

    gpio::set_1v8(Port::G);
    for pin in 0..=5 {
        gpio::set_function(Port::G, pin, function::PG_MMC1);
        gpio::set_drive(Port::G, pin, 2);
        gpio::set_pull(Port::G, pin, Pull::Up);
    }
    rtc::enable_32k_output();
    gpio::set_function(Port::G, X32KFOUT, function::PG_X32KFOUT);

    timer::delay_us(10_000);
    gpio::write(Port::G, WIFI_RESET, true);
    timer::delay_us(200_000);
}

fn probe(log: &mut MemLog) -> Result<(), sdio::Error> {
    let mut mmc = Mmc::new(1);
    let hz = mmc.set_clock(MmcSource::Osc24M, 400_000)?;
    writeln!(log, "MMC1 card clock {hz} Hz, 1-bit").ok();

    let mut card = Sdio::init(mmc)?;
    let id = card.identity();
    writeln!(
        log,
        "SDIO card: OCR {:#010x}, {} function(s), RCA {:#06x}",
        id.ocr,
        id.functions(),
        id.rca
    )
    .ok();
    report(log, &mut card)?;

    card.set_4bit()?;
    let hz = card.mmc().set_clock(MmcSource::Osc24M, 12_000_000)?;
    writeln!(log, "4-bit bus, card clock {hz} Hz").ok();
    report(log, &mut card)?;
    data_test(log, &mut card)?;
    card.enable_function(1)?;
    card.set_block_size(1, 840)?;
    writeln!(log, "function 1 enabled, block size 840").ok();
    for addressing in [Addressing::Fixed, Addressing::Incrementing] {
        match chip_read(&mut card, CHIP_ID, addressing) {
            Ok(id) => writeln!(log, "chip ID at {CHIP_ID:#x} ({addressing:?}): {id:#010x}").ok(),
            Err(e) => writeln!(log, "chip ID read ({addressing:?}) failed: {e:?}").ok(),
        };
    }
    writeln!(log, "SDIO OK").ok();
    Ok(())
}

/// The chip ID register; a UWE5622 reads `0x2355B00x`.
const CHIP_ID: u32 = 0x4083_C208;
/// Function 0 registers that hold the chip address of the direct window,
/// least significant byte first.
const WINDOW_ADDR: u32 = 0x15C;
/// The function 1 address through which CMD53 reaches that chip address.
const WINDOW_PORT: u32 = 0x0F;

/// Reads a 32-bit word of chip memory through the direct window.
fn chip_read(card: &mut Sdio, addr: u32, addressing: Addressing) -> Result<u32, sdio::Error> {
    for (i, byte) in (0u32..).zip(addr.to_le_bytes()) {
        card.write_byte(0, WINDOW_ADDR + i, byte)?;
    }
    let mut word = [0u8; 4];
    card.read(1, WINDOW_PORT, addressing, &mut word)?;
    Ok(u32::from_le_bytes(word))
}

/// Reads the common CIS over the data lines and compares it with CMD52.
fn data_test(log: &mut MemLog, card: &mut Sdio) -> Result<(), sdio::Error> {
    const LEN: usize = 64;
    let mut ptr = 0;
    for i in 0..3 {
        ptr |= u32::from(card.read_byte(0, sdio::CCCR_CIS_POINTER + i)?) << (8 * i);
    }
    let mut expected = [0u8; LEN];
    for (addr, byte) in (ptr..).zip(expected.iter_mut()) {
        *byte = card.read_byte(0, addr)?;
    }

    let mut bytes = [0u8; LEN];
    card.read(0, ptr, Addressing::Incrementing, &mut bytes)?;
    let byte_mode = if bytes == expected { "match" } else { "DIFFER" };

    card.set_block_size(0, 16)?;
    let mut blocks = [0u8; LEN];
    card.read(0, ptr, Addressing::Incrementing, &mut blocks)?;
    card.set_block_size(0, 0)?;
    let block_mode = if blocks == expected {
        "match"
    } else {
        "DIFFER"
    };

    writeln!(
        log,
        "CMD53 read of {LEN} CIS bytes: byte mode {byte_mode}, 4 blocks of 16 {block_mode}"
    )
    .ok();
    if bytes != expected || blocks != expected {
        writeln!(log, "CMD52: {expected:02x?}").ok();
        writeln!(log, "bytes: {bytes:02x?}").ok();
        writeln!(log, "blocks: {blocks:02x?}").ok();
    }
    Ok(())
}

fn report(log: &mut MemLog, card: &mut Sdio) -> Result<(), sdio::Error> {
    let revision = card.read_byte(0, sdio::CCCR_REVISION)?;
    let capability = card.read_byte(0, sdio::CCCR_CAPABILITY)?;
    let (vendor, device) = card.manufacturer()?;
    writeln!(
        log,
        "CCCR revision {revision:#04x}, capability {capability:#04x}; \
         vendor {vendor:#06x}, device {device:#06x}"
    )
    .ok();
    Ok(())
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    writeln!(MemLog::steal(), "\npanic: {info}").ok();
    // No more feeding: the watchdog resets the board into FEL.
    loop {}
}
