//! The Unisoc UWE5622 Wi-Fi and Bluetooth module (sold as AW859A) on the
//! Orange Pi Zero 2W: power-up, and access to the chip's memory over SDIO.
//!
//! The chip has no public documentation. What is here follows a protocol
//! description written from Unisoc's GPL Linux driver (see the feasibility
//! report); none of the driver's code is used. Function 1 carries all data,
//! with a block size of 840 bytes. Chip memory is reached through a "direct
//! window": a 32-bit chip address in function 0 registers `0x15c`-`0x15f`
//! (least significant byte first), then a CMD53 to function 1 address
//! `0x0f` reads or writes from there.

use crate::gpio::{self, Port, Pull, function};
use crate::sdio::{self, Addressing, Sdio};
use crate::{rtc, timer};

/// Function 1's block size.
pub const BLOCK_SIZE: u16 = 840;
/// The chip ID register; a UWE5622 reads `0x2355_B00x`.
pub const CHIP_ID: u32 = 0x4083_C208;

/// Function 0 registers that hold the window's chip address.
const WINDOW_ADDR: u32 = 0x15C;
/// The function 1 address through which CMD53 reaches the window.
const WINDOW_PORT: u32 = 0x0F;
/// The longest byte-mode CMD53.
const BYTE_MODE_MAX: usize = 512;
/// The most blocks one transfer sends: just under 32 KiB.
const MAX_BLOCKS: usize = 39;

/// The module's reset (`WL_REG_ON`), active low.
const RESET_PIN: u8 = 18;
/// The 32 kHz clock to the module.
const CLOCK_PIN: u8 = 10;

/// Routes the SDIO pins (PG0 to PG5, 1.8 V) and powers the module up as
/// Linux's `mmc-pwrseq-simple` does on this board: reset held while the
/// 32 kHz clock starts, then released, then 200 ms for the module to wake.
pub fn power_up() {
    gpio::set_function(Port::G, RESET_PIN, function::OUTPUT);
    gpio::write(Port::G, RESET_PIN, false);

    gpio::set_1v8(Port::G);
    for pin in 0..=5 {
        gpio::set_function(Port::G, pin, function::PG_MMC1);
        gpio::set_drive(Port::G, pin, 2);
        gpio::set_pull(Port::G, pin, Pull::Up);
    }
    rtc::enable_32k_output();
    gpio::set_function(Port::G, CLOCK_PIN, function::PG_X32KFOUT);

    timer::delay_us(10_000);
    gpio::write(Port::G, RESET_PIN, true);
    timer::delay_us(200_000);
}

/// Reads `buf.len()` bytes of chip memory from `addr`.
///
/// # Errors
///
/// If a transfer fails.
pub fn read(
    card: &mut Sdio,
    addr: u32,
    addressing: Addressing,
    buf: &mut [u8],
) -> Result<(), sdio::Error> {
    let mut done = 0;
    while done < buf.len() {
        let len = piece(buf.len() - done);
        set_window(card, addr + offset(done))?;
        card.read(1, WINDOW_PORT, addressing, &mut buf[done..done + len])?;
        done += len;
    }
    Ok(())
}

/// Writes `data` to chip memory at `addr`.
///
/// # Errors
///
/// If a transfer fails.
pub fn write(
    card: &mut Sdio,
    addr: u32,
    addressing: Addressing,
    data: &[u8],
) -> Result<(), sdio::Error> {
    let mut done = 0;
    while done < data.len() {
        let len = piece(data.len() - done);
        set_window(card, addr + offset(done))?;
        card.write(1, WINDOW_PORT, addressing, &data[done..done + len])?;
        done += len;
    }
    Ok(())
}

/// Reads a 32-bit word of chip memory.
///
/// # Errors
///
/// If a transfer fails.
pub fn read_word(card: &mut Sdio, addr: u32) -> Result<u32, sdio::Error> {
    let mut word = [0u8; 4];
    read(card, addr, Addressing::Incrementing, &mut word)?;
    Ok(u32::from_le_bytes(word))
}

/// Writes a 32-bit word of chip memory.
///
/// # Errors
///
/// If a transfer fails.
pub fn write_word(card: &mut Sdio, addr: u32, value: u32) -> Result<(), sdio::Error> {
    write(card, addr, Addressing::Incrementing, &value.to_le_bytes())
}

fn set_window(card: &mut Sdio, addr: u32) -> Result<(), sdio::Error> {
    for (i, byte) in (0u32..).zip(addr.to_le_bytes()) {
        card.write_byte(0, WINDOW_ADDR + i, byte)?;
    }
    Ok(())
}

/// How much of `remaining` bytes one CMD53 takes: whole blocks if there is
/// at least one, else a byte-mode transfer.
fn piece(remaining: usize) -> usize {
    let block = usize::from(BLOCK_SIZE);
    if remaining >= block {
        (remaining / block).min(MAX_BLOCKS) * block
    } else {
        remaining.min(BYTE_MODE_MAX)
    }
}

fn offset(done: usize) -> u32 {
    u32::try_from(done).expect("chip memory is under 4 GiB")
}
