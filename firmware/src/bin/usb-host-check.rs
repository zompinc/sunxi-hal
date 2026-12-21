//! Checks USB1 (`sunxi_hal::usb_host`) with `usb-host`'s drivers: starts the
//! EHCI on the uncached window, waits for a device on the board's host
//! USB-C port and resets the port. A high-speed device stays with the EHCI;
//! a full- or low-speed one is handed back, and the OHCI takes over. Either
//! way it then gives the device an address and reads its descriptor. Plug
//! the device in before or during the wait.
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
use sunxi_hal::usb_host::Registers;
use sunxi_hal::{mmu, timer, watchdog};
use sunxi_hal_firmware::usb_host_test::{self as test, Board, Report};
use usb_host::{Parts, ehci, ohci};

sunxi_hal::entry!(main);

const NAME: &str = "USB HOST CHECK";

fn main() -> ! {
    watchdog::start(8000);
    timer::init();
    mmu::enable();
    let mut report = Report::new(NAME, "usb-host-check", env!("FIRMWARE_VERSION"));
    let mut ehci = test::start_ehci(&mut report);
    writeln!(report, "EHCI started: {} root port(s)", ehci.ports()).ok();
    test::wait_for_device(&mut report, &ehci);
    match ehci.reset_root_port(0) {
        ehci::RootReset::Ready(speed) => {
            writeln!(report, "EHCI reset_root_port(0): Ready({speed:?})").ok();
            test::enumerate(&mut report, &mut ehci, speed);
        }
        ehci::RootReset::Handed => {
            writeln!(report, "EHCI reset_root_port(0): Handed, to the OHCI").ok();
            let stopped: Result<Board, Board> = ehci.shutdown();
            let Ok(parts) = stopped else {
                report.fail(format_args!("EHCI would not stop"));
            };
            let parts = Parts {
                registers: Registers::ohci(),
                ..parts
            };
            let mut ohci = match ohci::Controller::start(parts) {
                Ok(host) => host,
                Err((error, _)) => report.fail(format_args!("OHCI start: {error:?}")),
            };
            test::wait_for_device(&mut report, &ohci);
            match ohci.reset_root_port(0) {
                ohci::RootReset::Ready(speed) => {
                    writeln!(report, "OHCI reset_root_port(0): Ready({speed:?})").ok();
                    test::enumerate(&mut report, &mut ohci, speed);
                }
                other => report.fail(format_args!("OHCI reset_root_port(0): {other:?}")),
            }
        }
        other => report.fail(format_args!("EHCI reset_root_port(0): {other:?}")),
    }
    report.pass();
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    Report::panic(NAME, info);
}
