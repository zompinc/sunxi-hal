//! What the USB host programs share: a report on the memory console, the
//! EHCI started on USB1, waiting for a device, and enumerating it.

use core::fmt::{self, Write};
use sunxi_hal::usb_host::{self as board, Clock, Registers, Uncached};
use sunxi_hal::{memlog::MemLog, timer, watchdog};
use usb_host::host::{Data, Host, Place, Target};
use usb_host::usb::{DEVICE, DeviceDescriptor, Setup, Speed, is_control_packet};
use usb_host::{Parts, ehci, ohci};

/// The board's parts for a controller.
pub type Board = Parts<Registers, Uncached, Clock>;
/// The EHCI on USB1.
pub type Ehci = ehci::Controller<Registers, Uncached, Clock>;

/// How long to wait for a device.
const WAIT_US: u64 = 20_000_000;
/// The wait after a connection before its reset, as USB 2.0 asks.
const DEBOUNCE_US: u64 = 100_000;
/// The address the device gets.
pub const ADDRESS: u8 = 1;

/// A program's lines on the memory console. Its last line is `<name> OK`
/// or `<name> FAILED: <why>`, which `sunxi-run --until <name>` waits for.
pub struct Report {
    log: MemLog,
    name: &'static str,
}

impl Report {
    /// Starts the console with the program's banner.
    #[must_use]
    pub fn new(name: &'static str, program: &str, version: &str) -> Self {
        let mut report = Self {
            log: MemLog::new(),
            name,
        };
        writeln!(report, "\nsunxi-hal {version} {program}").ok();
        report
    }

    /// Ends with success.
    pub fn pass(&mut self) -> ! {
        writeln!(self.log, "{} OK", self.name).ok();
        idle();
    }

    /// Ends with a failure.
    pub fn fail(&mut self, why: fmt::Arguments) -> ! {
        writeln!(self.log, "{} FAILED: {why}", self.name).ok();
        idle();
    }

    /// Ends with a panic: for a program's panic handler.
    pub fn panic(name: &str, info: &core::panic::PanicInfo) -> ! {
        writeln!(MemLog::steal(), "\n{name} FAILED: panic: {info}").ok();
        idle();
    }
}

impl Write for Report {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        self.log.write_str(s)
    }
}

fn idle() -> ! {
    loop {
        watchdog::feed();
    }
}

/// Powers USB1 and starts its EHCI, with memory for either controller.
pub fn start_ehci(report: &mut Report) -> Ehci {
    board::power_up();
    let Some(memory) = Uncached::take(ehci::AREA_BYTES.max(ohci::AREA_BYTES)) else {
        report.fail(format_args!("no uncached memory"));
    };
    let parts = Parts {
        registers: Registers::ehci(),
        memory,
        clock: Clock,
    };
    match ehci::Controller::start(parts) {
        Ok(host) => host,
        Err((error, _)) => report.fail(format_args!("EHCI start: {error:?}")),
    }
}

/// Waits for a device on root port 0, then for it to settle.
pub fn wait_for_device(report: &mut Report, host: &impl Host) {
    let start = timer::now_us();
    while !host.root_port(0).connected {
        if timer::now_us() - start > WAIT_US {
            report.fail(format_args!("no device on the port"));
        }
        watchdog::feed();
        timer::delay_us(10_000);
    }
    timer::delay_us(DEBOUNCE_US);
}

/// The device just reset on root port 0, in the default state: its target
/// before it has an address.
pub fn open(report: &mut Report, host: &mut impl Host, speed: Speed) -> Target {
    let place = Place {
        root_port: 0,
        route: 0,
        speed,
        translator: None,
    };
    match host.open(&place) {
        Ok(target) => target,
        Err(error) => report.fail(format_args!("open: {error:?}")),
    }
}

/// Gives the device just reset on root port 0 an address and reads its
/// device descriptor.
pub fn enumerate(
    report: &mut Report,
    host: &mut impl Host,
    speed: Speed,
) -> (Target, DeviceDescriptor) {
    let mut target = open(report, host, speed);
    // The first 8 bytes give the control endpoint's packet size.
    let mut bytes = [0u8; 18];
    let setup = Setup::get_descriptor(DEVICE, 0, 0, 8);
    if let Err(error) = host.control(&target, &setup, Data::In(&mut bytes[..8])) {
        report.fail(format_args!("first 8 bytes: {error:?}"));
    }
    let max_packet = if is_control_packet(bytes[7]) {
        u16::from(bytes[7])
    } else {
        speed.default_max_packet()
    };
    if let Err(error) = host.assign(&mut target, ADDRESS, max_packet) {
        report.fail(format_args!("address: {error:?}"));
    }
    let setup = Setup::get_descriptor(DEVICE, 0, 0, 18);
    let got = match host.control(&target, &setup, Data::In(&mut bytes)) {
        Ok(got) => got,
        Err(error) => report.fail(format_args!("device descriptor: {error:?}")),
    };
    let Some(device) = DeviceDescriptor::parse(&bytes[..got]) else {
        report.fail(format_args!("device descriptor: {got} bytes"));
    };
    writeln!(
        report,
        "{speed:?} device {:04x}:{:04x} at address {}, class {:02x}, EP0 {} bytes",
        device.vendor, device.product, target.address, device.class, device.max_packet
    )
    .ok();
    (target, device)
}
