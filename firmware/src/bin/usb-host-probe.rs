//! Checks USB1's bring-up (`sunxi_hal::usb_host`) for a host driver: the
//! OHCI answers (`HcRevision` 0x10), runs frames and writes each frame's
//! number to its HCCA in the uncached window by DMA (so the window works
//! with the MMU on), and the root hub sees a device plugged into the
//! board's host USB-C port. It schedules no transfers.
//!
//! It logs to the memory console, so it runs on core 1 while FEL goes on
//! answering on core 0:
//!
//! ```text
//! sunxi-run usb-host-probe.elf --until "USB HOST PROBE"
//! ```

#![no_std]
#![no_main]

use core::fmt::Write;
use sunxi_hal::usb_host::{self, Ohci, Uncached};
use sunxi_hal::{memlog::MemLog, mmu, timer, watchdog};

sunxi_hal::entry!(main);

/// OHCI 1.0a register offsets and bits.
const HC_REVISION: u32 = 0x00;
const HC_CONTROL: u32 = 0x04;
/// `HostControllerFunctionalState`: `USBOPERATIONAL`.
const OPERATIONAL: u32 = 0b10 << 6;
const HC_HCCA: u32 = 0x18;
const HC_FM_INTERVAL: u32 = 0x34;
const HC_FM_NUMBER: u32 = 0x3C;
const HC_PERIODIC_START: u32 = 0x40;
const HC_RH_DESCRIPTOR_A: u32 = 0x48;
const HC_RH_STATUS: u32 = 0x50;
/// `SetGlobalPower`.
const LPSC: u32 = 1 << 16;
const HC_RH_PORT_STATUS: u32 = 0x54;
/// `CurrentConnectStatus` and `LowSpeedDeviceAttached`.
const CCS: u32 = 1;
const LSDA: u32 = 1 << 9;
/// 12000 bit times a frame, and the largest packet that fits after the
/// overhead (the OHCI specification's formula).
const FRAME_INTERVAL: u32 = 11_999;
const FS_LARGEST_DATA_PACKET: u32 = (FRAME_INTERVAL - 210) * 6 / 7;
/// The HCCA's frame number, which the controller writes each frame.
const HCCA_FRAME_NUMBER: usize = 0x80;
/// How long the port is watched for a device.
const WATCH_US: u64 = 15_000_000;

fn main() -> ! {
    watchdog::start(8000);
    timer::init();
    mmu::enable();
    let mut log = MemLog::new();
    writeln!(
        log,
        "\nsunxi-hal {} usb-host-probe",
        env!("FIRMWARE_VERSION")
    )
    .ok();
    usb_host::power_up();
    let mut ohci = Ohci::new();
    let revision = ohci.read32(HC_REVISION) & 0xFF;
    let descriptor_a = ohci.read32(HC_RH_DESCRIPTOR_A);
    writeln!(
        log,
        "HcRevision {revision:#x}, {} root port(s), HcRhDescriptorA {descriptor_a:#010x}",
        descriptor_a & 0xFF
    )
    .ok();
    if revision != 0x10 {
        halt(&mut log, format_args!("USB HOST PROBE FAILED: no OHCI"));
    }
    let Some(hcca) = Uncached::take(256) else {
        halt(&mut log, format_args!("USB HOST PROBE FAILED: no window"));
    };
    let Some(hcca_address) = hcca.device_address(0) else {
        halt(&mut log, format_args!("USB HOST PROBE FAILED: no address"));
    };
    hcca.barrier();
    ohci.write32(HC_HCCA, hcca_address);
    ohci.write32(
        HC_FM_INTERVAL,
        1 << 31 | FS_LARGEST_DATA_PACKET << 16 | FRAME_INTERVAL,
    );
    ohci.write32(HC_PERIODIC_START, FRAME_INTERVAL * 9 / 10);
    ohci.write32(HC_CONTROL, OPERATIONAL);
    ohci.write32(HC_RH_STATUS, LPSC);
    timer::delay_us(50_000);
    let first = hcca.read32(HCCA_FRAME_NUMBER) & 0xFFFF;
    timer::delay_us(100_000);
    let second = hcca.read32(HCCA_FRAME_NUMBER) & 0xFFFF;
    let frames = second.wrapping_sub(first) & 0xFFFF;
    writeln!(
        log,
        "frames: HcFmNumber {:#x}; HCCA frame number {first} then {second} 100 ms later",
        ohci.read32(HC_FM_NUMBER)
    )
    .ok();
    let dma = (90..=110).contains(&frames);
    let start = timer::now_us();
    let mut last = u32::MAX;
    let mut seen = false;
    while timer::now_us() - start < WATCH_US {
        let port = ohci.read32(HC_RH_PORT_STATUS);
        if port != last {
            let speed = if port & LSDA != 0 { "low" } else { "full" };
            if port & CCS != 0 {
                seen = true;
                writeln!(
                    log,
                    "port 1: {port:#010x}, device connected ({speed} speed)"
                )
                .ok();
            } else {
                writeln!(log, "port 1: {port:#010x}, nothing connected").ok();
            }
            last = port;
        }
        watchdog::feed();
        timer::delay_us(10_000);
    }
    ohci.write32(HC_CONTROL, 0);
    timer::delay_us(2_000);
    drop(hcca);
    usb_host::power_down();
    if dma {
        writeln!(
            log,
            "USB HOST PROBE OK: {frames} frames in 100 ms by DMA; device {}",
            if seen { "seen" } else { "not seen" }
        )
        .ok();
    } else {
        writeln!(log, "USB HOST PROBE FAILED: {frames} frames in 100 ms").ok();
    }
    loop {
        watchdog::feed();
    }
}

fn halt(log: &mut MemLog, last: core::fmt::Arguments) -> ! {
    writeln!(log, "{last}").ok();
    loop {
        watchdog::feed();
    }
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    writeln!(MemLog::steal(), "\nUSB HOST PROBE FAILED: panic: {info}").ok();
    loop {}
}
