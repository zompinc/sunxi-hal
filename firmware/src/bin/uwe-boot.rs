//! Boots the UWE5622's firmware and asks it for its version, following
//! docs/uwe5622-protocol.md: power up, SDIO at 12 MHz on 4 bits, check the
//! chip ID, write `wcnmodem.bin` to chip address `0x4050_0000`, release the
//! chip's CPU, run the sync-block handshake to "ready", then send
//! `at+spatgetcp2info` on the AT channel and poll the FIFO for the reply.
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
    timer,
    uwe5622::{self, state},
    watchdog,
};

sunxi_hal::entry!(main);

/// Where sunxi-run's `--data` puts the firmware: its length, then its bytes.
const FIRMWARE: usize = 0x4100_0000;
/// Where the firmware goes in the chip.
const LOAD_ADDR: u32 = 0x4050_0000;
/// Bit 0 holds the chip's CPU in reset.
const CPU_RESET: u32 = 0x4008_8288;
/// The CCCR's interrupt enable and interrupt pending registers.
const CCCR_INT_ENABLE: u32 = 0x04;
const CCCR_INT_PENDING: u32 = 0x05;
/// The receive channel on which the firmware streams its (binary) log.
const CHANNEL_LOG: u8 = 15;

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

    let firmware = firmware();
    let start = timer::now_us();
    for (i, chunk) in firmware.chunks(32 * 1024).enumerate() {
        let addr = LOAD_ADDR + u32::try_from(i * 32 * 1024).expect("under 4 GiB");
        uwe5622::write(&mut card, addr, Addressing::Incrementing, chunk)?;
        watchdog::feed();
    }
    let ms = (timer::now_us() - start) / 1000;
    writeln!(log, "firmware: {} bytes written in {ms} ms", firmware.len()).ok();

    let reset = uwe5622::read_word(&mut card, CPU_RESET)?;
    uwe5622::write_word(&mut card, CPU_RESET, reset & !1)?;
    if !handshake(log, &mut card)? {
        return Ok(());
    }

    // Enable function 1's interrupt in the card, though the host does not
    // take it, to see whether the pending bit can be polled.
    card.write_byte(0, CCCR_INT_ENABLE, 0b11)?;
    let mut buf = [0u8; 6 * uwe5622::BLOCK_SIZE as usize];
    // Whatever the firmware sent before anyone asked.
    poll(log, &mut card, &mut buf, 300_000)?;

    for command in ["at+spatgetcp2info", "at+armlog=0"] {
        // The text, CR LF and a NUL, as Linux sends it.
        let mut payload = [0u8; 32];
        payload[..command.len()].copy_from_slice(command.as_bytes());
        payload[command.len()..command.len() + 2].copy_from_slice(b"\r\n");
        uwe5622::send(
            &mut card,
            uwe5622::CHANNEL_AT,
            &payload[..command.len() + 3],
        )?;
        writeln!(log, "sent {command}").ok();
        if !poll(log, &mut card, &mut buf, 3_000_000)? {
            writeln!(log, "no AT reply within 3 s").ok();
        }
    }
    // With the log off, the firmware should go quiet.
    writeln!(log, "listening for 1 s").ok();
    poll(log, &mut card, &mut buf, 1_000_000)?;
    Ok(())
}

/// Runs the sync-block handshake from release to ready, logging each state.
/// Returns whether the firmware reached ready within 3 s.
fn handshake(log: &mut MemLog, card: &mut Sdio) -> Result<bool, sdio::Error> {
    let start = timer::now_us();
    let mut last = None;
    while timer::now_us() - start < 3_000_000 {
        let sync = uwe5622::read_sync(card)?;
        let word = u32::from_le_bytes([sync[0], sync[1], sync[2], sync[3]]);
        if last != Some(word) {
            let ms = (timer::now_us() - start) / 1000;
            writeln!(log, "{ms:5} ms: state {word:#010x}").ok();
            last = Some(word);
        }
        match word {
            state::CONFIG_WAITING => {
                uwe5622::write_config(card, uwe5622::CONFIG_POLLED)?;
                writeln!(
                    log,
                    "        config {:#010x} written",
                    uwe5622::CONFIG_POLLED
                )
                .ok();
                continue;
            }
            state::VERIFY_WAITING => {
                writeln!(log, "        challenge {:02x?}", &sync[0x40..0x50]).ok();
                uwe5622::answer_verify(card, &sync)?;
                writeln!(log, "        answer written").ok();
                continue;
            }
            state::READY => return Ok(true),
            _ => {}
        }
        timer::delay_us(20_000);
        watchdog::feed();
    }
    writeln!(log, "not ready within 3 s").ok();
    Ok(false)
}

/// Polls for packets for up to `us` microseconds and logs each one. Reads
/// the FIFO when the card flags an interrupt, and every 300 ms anyway.
/// Returns whether an AT reply came.
fn poll(log: &mut MemLog, card: &mut Sdio, buf: &mut [u8], us: u64) -> Result<bool, sdio::Error> {
    let start = timer::now_us();
    let mut last_read = start;
    let mut size = uwe5622::RX_FIRST;
    let mut got_reply = false;
    while timer::now_us() - start < us {
        let pending = card.read_byte(0, CCCR_INT_PENDING)?;
        let now = timer::now_us();
        if pending & 0b10 == 0 && now - last_read < 300_000 {
            timer::delay_us(5_000);
            watchdog::feed();
            continue;
        }
        last_read = now;
        let ms = (now - start) / 1000;
        let read = size.min(buf.len());
        let trailer = match uwe5622::receive(card, &mut buf[..read]) {
            Ok(trailer) => trailer,
            Err(e) => {
                writeln!(log, "{ms:5} ms: FIFO read failed: {e:?}").ok();
                continue;
            }
        };
        if trailer.valid != 0 || trailer.pending != 0 || pending & 0b10 != 0 {
            writeln!(log, "{ms:5} ms: {read} bytes read, {} valid", trailer.valid).ok();
        }
        for packet in uwe5622::packets(&buf[..read], trailer) {
            if packet.channel == CHANNEL_LOG {
                writeln!(
                    log,
                    "        channel 15: {} bytes of firmware log",
                    packet.payload.len()
                )
                .ok();
                continue;
            }
            write!(
                log,
                "        channel {} ({} bytes): ",
                packet.channel,
                packet.payload.len()
            )
            .ok();
            let text = packet.payload.split(|&b| b == 0).next().unwrap_or_default();
            for &byte in text {
                match byte {
                    b' '..=b'~' => log.write_char(char::from(byte)).ok(),
                    b'\r' => log.write_str("\\r").ok(),
                    b'\n' => log.write_str("\\n").ok(),
                    _ => write!(log, "\\x{byte:02x}").ok(),
                };
            }
            writeln!(log).ok();
            got_reply |= packet.channel == uwe5622::CHANNEL_AT_REPLY;
        }
        size = trailer.next_read();
        if got_reply && trailer.pending == 0 {
            return Ok(true);
        }
    }
    Ok(got_reply)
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
