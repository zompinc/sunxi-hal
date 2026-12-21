//! Checks USB1 (`sunxi_hal::usb_host`) with `usb-host`'s drivers: starts the
//! EHCI on the uncached window, waits for a device on the board's host
//! USB-C port and resets the port. A high-speed device stays with the EHCI;
//! a full- or low-speed one is handed back, and the OHCI takes over. Either
//! way it then reads the device's descriptor. Plug the device in before or
//! during the wait.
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
use sunxi_hal::usb_host::{self as board, Clock, Registers, Uncached};
use sunxi_hal::{memlog::MemLog, mmu, timer, watchdog};
use usb_host::host::{Data, Host, Place};
use usb_host::usb::{Setup, Speed};
use usb_host::{Parts, ehci, ohci};

sunxi_hal::entry!(main);

/// How long to wait for a device.
const WAIT_US: u64 = 20_000_000;
/// The device descriptor's type, and its length.
const DEVICE: u8 = 1;
const DEVICE_BYTES: u16 = 18;
/// The address the device gets.
const ADDRESS: u8 = 1;

type Board = Parts<Registers, Uncached, Clock>;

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
    let Some(memory) = Uncached::take(ehci::AREA_BYTES.max(ohci::AREA_BYTES)) else {
        fail(&mut log, format_args!("no uncached memory"));
    };
    let parts = Parts {
        registers: Registers::ehci(),
        memory,
        clock: Clock,
    };
    let mut ehci = match ehci::Controller::start(parts) {
        Ok(host) => host,
        Err((error, _)) => fail(&mut log, format_args!("EHCI start: {error:?}")),
    };
    writeln!(log, "EHCI started: {} root port(s)", ehci.ports()).ok();
    wait_for_device(&mut log, &ehci);
    match ehci.reset_root_port(0) {
        ehci::RootReset::Ready(speed) => {
            writeln!(log, "EHCI reset_root_port(0): Ready({speed:?})").ok();
            describe(&mut log, &mut ehci, speed);
        }
        ehci::RootReset::Handed => {
            writeln!(log, "EHCI reset_root_port(0): Handed, to the OHCI").ok();
            let stopped: Result<Board, Board> = ehci.shutdown();
            let Ok(parts) = stopped else {
                fail(&mut log, format_args!("EHCI would not stop"));
            };
            let parts = Parts {
                registers: Registers::ohci(),
                ..parts
            };
            let mut ohci = match ohci::Controller::start(parts) {
                Ok(host) => host,
                Err((error, _)) => fail(&mut log, format_args!("OHCI start: {error:?}")),
            };
            wait_for_device(&mut log, &ohci);
            match ohci.reset_root_port(0) {
                ohci::RootReset::Ready(speed) => {
                    writeln!(log, "OHCI reset_root_port(0): Ready({speed:?})").ok();
                    describe(&mut log, &mut ohci, speed);
                }
                other => fail(&mut log, format_args!("OHCI reset_root_port(0): {other:?}")),
            }
        }
        other => fail(&mut log, format_args!("EHCI reset_root_port(0): {other:?}")),
    }
    writeln!(log, "USB HOST CHECK OK").ok();
    loop {
        watchdog::feed();
    }
}

/// Waits for a device on root port 0.
fn wait_for_device(log: &mut MemLog, host: &impl Host) {
    let start = timer::now_us();
    while !host.root_port(0).connected {
        if timer::now_us() - start > WAIT_US {
            fail(log, format_args!("no device on the port"));
        }
        watchdog::feed();
        timer::delay_us(10_000);
    }
}

/// Reads the device descriptor of the device just reset on root port 0,
/// giving it an address on the way.
fn describe(log: &mut MemLog, host: &mut impl Host, speed: Speed) {
    let place = Place {
        root_port: 0,
        route: 0,
        speed,
        translator: None,
    };
    let mut target = match host.open(&place) {
        Ok(target) => target,
        Err(error) => fail(log, format_args!("open: {error:?}")),
    };
    // The first 8 bytes give the control endpoint's packet size.
    let mut descriptor = [0u8; DEVICE_BYTES as usize];
    let setup = Setup::get_descriptor(DEVICE, 0, 0, 8);
    if let Err(error) = host.control(&target, &setup, Data::In(&mut descriptor[..8])) {
        fail(log, format_args!("first 8 bytes: {error:?}"));
    }
    if let Err(error) = host.assign(&mut target, ADDRESS, u16::from(descriptor[7])) {
        fail(log, format_args!("address: {error:?}"));
    }
    let setup = Setup::get_descriptor(DEVICE, 0, 0, DEVICE_BYTES);
    let n = match host.control(&target, &setup, Data::In(&mut descriptor)) {
        Ok(n) => n,
        Err(error) => fail(log, format_args!("device descriptor: {error:?}")),
    };
    let word = |at: usize| u16::from_le_bytes([descriptor[at], descriptor[at + 1]]);
    writeln!(
        log,
        "device descriptor ({n} bytes) at address {}: USB {:x}.{:02x}, class {:02x}, EP0 {} bytes, {:04x}:{:04x}",
        target.address,
        descriptor[3],
        descriptor[2],
        descriptor[4],
        descriptor[7],
        word(8),
        word(10)
    )
    .ok();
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
