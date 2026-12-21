//! Checks USB1 (`sunxi_hal::usb_host`) with `usb-host`'s OHCI driver: starts
//! the controller on the uncached window, waits for a device on the board's
//! host USB-C port, resets the port, and reads the device's descriptor at
//! address 0. Plug the device in before or during the wait.
//!
//! It logs to the memory console, so it runs on core 1 while FEL goes on
//! answering on core 0:
//!
//! ```text
//! sunxi-run usb-host-check.elf --until "USB HOST CHECK"
//! ```

#![no_std]
#![no_main]

use core::fmt::Write;
use sunxi_hal::usb_host::{self as board, Clock, Ohci, Uncached};
use sunxi_hal::{memlog::MemLog, mmu, timer, watchdog};
use usb_host::Parts;
use usb_host::ohci::{AREA_BYTES, Controller, Data, RootReset, Target};
use usb_host::usb::{Setup, Speed};

sunxi_hal::entry!(main);

/// How long to wait for a device.
const WAIT_US: u64 = 20_000_000;
/// The device descriptor's type, and its length.
const DEVICE: u8 = 1;
const DEVICE_BYTES: u16 = 18;

fn main() -> ! {
    watchdog::start(8000);
    timer::init();
    mmu::enable();
    let mut log = MemLog::new();
    writeln!(
        log,
        "\nsunxi-hal {} usb-host-check",
        env!("FIRMWARE_VERSION")
    )
    .ok();
    board::power_up();
    let Some(memory) = Uncached::take(AREA_BYTES) else {
        fail(&mut log, format_args!("no uncached memory"));
    };
    let parts = Parts {
        registers: Ohci::new(),
        memory,
        clock: Clock,
    };
    let mut host = match Controller::start(parts) {
        Ok(host) => host,
        Err((error, _)) => fail(&mut log, format_args!("start: {error:?}")),
    };
    writeln!(log, "started: {} root port(s)", host.ports()).ok();
    let start = timer::now_us();
    while !host.root_port(0).connected {
        if timer::now_us() - start > WAIT_US {
            fail(&mut log, format_args!("no device on the port"));
        }
        watchdog::feed();
        timer::delay_us(10_000);
    }
    host.clear_root_changes(0);
    let peek = Ohci::new();
    let before = timer::now_us();
    writeln!(log, "port before reset: {:#010x}", peek.read32(0x54)).ok();
    let reset = host.reset_root_port(0);
    writeln!(
        log,
        "port after reset: {:#010x}, {} us",
        peek.read32(0x54),
        timer::now_us() - before
    )
    .ok();
    let speed = match reset {
        RootReset::Ready(speed) => speed,
        other => fail(&mut log, format_args!("reset_root_port(0): {other:?}")),
    };
    writeln!(log, "reset_root_port(0): Ready({speed:?})").ok();
    let mut target = Target {
        address: 0,
        speed,
        max_packet: if speed == Speed::Low { 8 } else { 64 },
        translator: None,
        slot: 0,
        route: 0,
        root_port: 0,
    };
    // The first 8 bytes give the control endpoint's packet size.
    let mut descriptor = [0u8; DEVICE_BYTES as usize];
    let setup = Setup::get_descriptor(DEVICE, 0, 0, 8);
    if let Err(error) = host.control(&target, &setup, Data::In(&mut descriptor[..8])) {
        writeln!(
            log,
            "first 8 bytes at {speed:?}: {error:?}; trying low speed"
        )
        .ok();
        target.speed = Speed::Low;
        target.max_packet = 8;
        if let Err(error) = host.control(&target, &setup, Data::In(&mut descriptor[..8])) {
            dump(&mut log, &peek);
            fail(&mut log, format_args!("first 8 bytes: {error:?}"));
        }
    }
    target.max_packet = u16::from(descriptor[7]);
    let setup = Setup::get_descriptor(DEVICE, 0, 0, DEVICE_BYTES);
    let n = match host.control(&target, &setup, Data::In(&mut descriptor)) {
        Ok(n) => n,
        Err(error) => fail(&mut log, format_args!("device descriptor: {error:?}")),
    };
    let word = |at: usize| u16::from_le_bytes([descriptor[at], descriptor[at + 1]]);
    writeln!(
        log,
        "device descriptor ({n} bytes): USB {:x}.{:02x}, class {:02x}, EP0 {} bytes, {:04x}:{:04x}",
        descriptor[3],
        descriptor[2],
        descriptor[4],
        descriptor[7],
        word(8),
        word(10)
    )
    .ok();
    if host.shutdown().is_ok() {
        board::power_down();
    } else {
        writeln!(log, "shutdown: the controller may still run").ok();
    }
    writeln!(log, "USB HOST CHECK OK").ok();
    loop {
        watchdog::feed();
    }
}

/// The OHCI's registers, and the words at the control list's head and the
/// TDs it points to, for a failed transfer.
#[expect(unsafe_code, reason = "reads the uncached window the driver owns")]
fn dump(log: &mut MemLog, ohci: &Ohci) {
    for row in (0..0x58).step_by(16) {
        writeln!(
            log,
            "{row:#04x}: {:08x} {:08x} {:08x} {:08x}",
            ohci.read32(row),
            ohci.read32(row + 4),
            ohci.read32(row + 8),
            ohci.read32(row + 12)
        )
        .ok();
    }
    let head = ohci.read32(0x20) as usize;
    let words = |at: usize| -> [u32; 4] {
        if at < sunxi_hal::mmu::UNCACHED || at + 16 > sunxi_hal::mmu::UNCACHED + AREA_BYTES {
            return [0; 4];
        }
        // SAFETY: inside the uncached window the controller was given,
        // read only, after it has stopped with the transfer.
        core::array::from_fn(|i| unsafe { core::ptr::read_volatile((at + 4 * i) as *const u32) })
    };
    let ed = words(head);
    writeln!(
        log,
        "ED at {head:#x}: {:08x} {:08x} {:08x} {:08x}",
        ed[0], ed[1], ed[2], ed[3]
    )
    .ok();
    let mut td = (ed[2] & !0xF) as usize;
    for _ in 0..4 {
        let w = words(td);
        writeln!(
            log,
            "TD at {td:#x}: {:08x} {:08x} {:08x} {:08x}",
            w[0], w[1], w[2], w[3]
        )
        .ok();
        if w[2] == 0 || w[2] as usize == td {
            break;
        }
        td = w[2] as usize;
    }
    let mut td = words(sunxi_hal::mmu::UNCACHED + 0x84)[0] as usize & !0xF;
    for _ in 0..4 {
        let w = words(td);
        writeln!(
            log,
            "done TD at {td:#x}: {:08x} {:08x} {:08x} {:08x}",
            w[0], w[1], w[2], w[3]
        )
        .ok();
        if w[2] == 0 {
            break;
        }
        td = w[2] as usize & !0xF;
    }
    let done = words(sunxi_hal::mmu::UNCACHED + 0x80);
    writeln!(log, "HCCA frame/done: {:08x} {:08x}", done[0], done[1]).ok();
}

fn fail(log: &mut MemLog, why: core::fmt::Arguments) -> ! {
    writeln!(log, "USB HOST CHECK FAILED: {why}").ok();
    loop {
        watchdog::feed();
    }
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    writeln!(MemLog::steal(), "\nUSB HOST CHECK FAILED: panic: {info}").ok();
    loop {}
}
