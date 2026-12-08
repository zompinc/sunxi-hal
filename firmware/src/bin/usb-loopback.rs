//! A USB device on USB0 that echoes what the PC sends: a vendor interface
//! with a bulk OUT and a bulk IN endpoint, which Windows binds to `WinUSB` by
//! itself (Microsoft OS 2.0 descriptors). `tools/usb-loopback` on the PC
//! sends data and checks what comes back.
//!
//! When the PC sends [`REENUMERATE`], the device leaves the bus, waits
//! 300 ms and comes back as a new device, alternating between high and full
//! speed: the re-enumeration an Android Open Accessory does.
//!
//! VID:PID 1209:0001 is pid.codes' test ID, for development only.

#![no_std]
#![no_main]

use core::fmt::Write;
use embassy_futures::select::select;
use embassy_usb::driver::{Endpoint, EndpointIn, EndpointOut, Speed};
use embassy_usb::msos::{self, windows_version};
use embassy_usb::{Builder, Config, EndpointOptions, UsbDeviceSpeed};
use sunxi_hal::{embassy, uart::Uart0, usb, watchdog};

sunxi_hal::entry!(main);

/// Lets Windows programs find the interface; generated for this program.
const DEVICE_INTERFACE_GUIDS: &[&str] = &["{6E0A2E5C-8F1B-4C57-9A3E-2B7D41C9F0A6}"];
/// A transfer that asks the device to re-enumerate; `tools/usb-loopback`
/// sends the same bytes.
const REENUMERATE: &[u8] = b"sunxi-hal: re-enumerate";

fn main() -> ! {
    let mut uart = Uart0::new(115_200);
    writeln!(
        uart,
        "\nsunxi-hal {} usb-loopback",
        env!("FIRMWARE_VERSION")
    )
    .ok();
    embassy::run(|spawner| {
        spawner.spawn(device().unwrap());
        spawner.spawn(reset_watch().unwrap());
    })
}

/// Answers sunxi-run's reset request on the console, so the next run finds
/// the board in FEL, feeds the watchdog, and prints the controller's state.
#[embassy_executor::task]
async fn reset_watch() {
    let mut uart = Uart0::steal();
    let mut ticks = 0u32;
    loop {
        uart.poll_reset_request();
        watchdog::feed();
        embassy_time::Timer::after_millis(20).await;
        ticks += 1;
        if ticks == 10 || ticks.is_multiple_of(100) {
            let d = usb::diagnostics();
            writeln!(
                uart,
                "usb: 40={:08x} iscr={:08x} irqs={} resets={} inits={} session_timeouts={} usb_seen={:02x} tx_rx={:08x} storms={} nonzero={}",
                d.power,
                d.iscr,
                d.interrupts,
                d.resets,
                d.inits,
                d.session_timeouts,
                d.usb_seen,
                d.last_tx_rx,
                d.storms,
                d.usb_nonzero
            )
            .ok();
        }
    }
}

#[embassy_executor::task]
async fn device() {
    let mut high = true;
    loop {
        run(high).await;
        writeln!(Uart0::steal(), "off the bus").ok();
        embassy_time::Timer::after_millis(300).await;
        high = !high;
    }
}

/// Runs the device at high speed (or full speed) until the PC asks it to
/// re-enumerate; returning drops it, which takes it off the bus.
async fn run(high: bool) {
    let mut config = Config::new(0x1209, 0x0001);
    config.manufacturer = Some("Zomp");
    config.product = Some("sunxi-hal usb-loopback");
    config.serial_number = Some(env!("FIRMWARE_VERSION"));
    config.max_packet_size_0 = 64;
    config.max_speed = if high {
        UsbDeviceSpeed::High
    } else {
        UsbDeviceSpeed::Full
    };

    let mut config_descriptor = [0; 256];
    let mut bos_descriptor = [0; 256];
    let mut msos_descriptor = [0; 256];
    let mut control_buf = [0; 64];
    let mut builder = Builder::new(
        usb::Driver::new(if high { Speed::High } else { Speed::Full }),
        config,
        &mut config_descriptor,
        &mut bos_descriptor,
        &mut msos_descriptor,
        &mut control_buf,
    );
    builder.msos_descriptor(windows_version::WIN8_1, 0);
    builder.msos_feature(msos::CompatibleIdFeatureDescriptor::new("WINUSB", ""));
    builder.msos_feature(msos::RegistryPropertyFeatureDescriptor::new(
        "DeviceInterfaceGUIDs",
        msos::PropertyData::RegMultiSz(DEVICE_INTERFACE_GUIDS),
    ));
    let mut function = builder.function(0xFF, 0, 0);
    let mut interface = function.interface();
    let mut alt = interface.alt_setting(0xFF, 0, 0, None);
    let mut options = EndpointOptions::new();
    // The largest bulk packet at the speed: 512 bytes at high speed.
    options.max_packet_size = None;
    let mut out_ep = alt.endpoint_bulk_out(None, options);
    let mut in_ep = alt.endpoint_bulk_in(None, options);
    drop(function);
    let mut device = builder.build();

    let echo = async {
        let mut uart = Uart0::steal();
        let mut buf = [0; 4096];
        loop {
            out_ep.wait_enabled().await;
            writeln!(
                uart,
                "configured ({} speed)",
                if high { "high" } else { "full" }
            )
            .ok();
            let mut transfers = 0u32;
            loop {
                let Ok(n) = out_ep.read_transfer(&mut buf).await else {
                    break;
                };
                if &buf[..n] == REENUMERATE {
                    writeln!(uart, "re-enumerating after {transfers} transfers").ok();
                    return;
                }
                if in_ep.write_transfer(&buf[..n], true).await.is_err() {
                    break;
                }
                transfers += 1;
                if transfers.is_power_of_two() {
                    writeln!(uart, "echoed {transfers} transfers").ok();
                }
            }
            writeln!(uart, "disabled after {transfers} transfers").ok();
        }
    };
    select(device.run(), echo).await;
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    let mut uart = Uart0::steal();
    writeln!(uart, "PANIC: {info}").ok();
    loop {
        uart.poll_reset_request();
    }
}
