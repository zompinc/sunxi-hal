//! USB audio earphones on USB1, the board's host USB-C port: the call
//! recorder's headset, driven as a USB Audio 2.0 host through `usb-host`'s
//! EHCI driver and its `uac` module.
//!
//! The program enumerates the device and reads its audio streams from the
//! configuration. It sets each stream's clock to 48 kHz, unmutes it, opens
//! its isochronous endpoint and selects its alternate setting. For 40 s it
//! then plays a 1 kHz tone at -30 dBFS into the earpiece and reads the
//! microphone. Every 5 s it prints the packets each way, the intervals
//! missed and the packets queued each way, and the microphone's peak, RMS
//! and mean (its DC offset), in 16-bit counts.
//!
//! It logs to the memory console, so it runs on core 1 while FEL goes on
//! answering on core 0:
//!
//! ```text
//! sunxi-run usb-earphones.elf --until "USB EARPHONES"
//! ```

#![no_std]
#![no_main]

use core::fmt::Write;
use sunxi_hal::{mmu, timer, watchdog};
use sunxi_hal_firmware::usb_host_test::{self as test, Report};
use usb_host::ehci::RootReset;
use usb_host::host::{Data, Endpoint, Error, Host, Target};
use usb_host::uac::{self, Headset, Stream};
use usb_host::usb::{CONFIGURATION, Configuration, Setup};

sunxi_hal::entry!(main);

const NAME: &str = "USB EARPHONES";
/// How long to play and listen.
const RUN_US: u64 = 40_000_000;
const REPORT_US: u64 = 5_000_000;
/// The sampling rate both streams run at.
const RATE: u32 = 48_000;
/// Earpiece packets kept queued: 4 ms at one a microframe.
const EARPIECE_QUEUED: usize = 32;
/// One period of 1 kHz at 48 kHz, at -30 dBFS (1036 of 32767).
const TONE: [i16; 48] = [
    0, 135, 268, 396, 518, 631, 733, 822, 897, 957, 1001, 1027, 1036, 1027, 1001, 957, 897, 822,
    733, 631, 518, 396, 268, 135, 0, -135, -268, -396, -518, -631, -733, -822, -897, -957, -1001,
    -1027, -1036, -1027, -1001, -957, -897, -822, -733, -631, -518, -396, -268, -135,
];

/// The microphone's samples over one report.
#[derive(Default)]
struct Level {
    samples: u64,
    peak: u16,
    sum: i64,
    squares: u64,
}

impl Level {
    fn add(&mut self, sample: i16) {
        self.samples += 1;
        self.peak = self.peak.max(sample.unsigned_abs());
        self.sum += i64::from(sample);
        self.squares += u64::from(sample.unsigned_abs()).pow(2);
    }

    fn rms(&self) -> u64 {
        self.squares.checked_div(self.samples).unwrap_or(0).isqrt()
    }

    fn mean(&self) -> i64 {
        i64::try_from(self.samples)
            .ok()
            .and_then(|n| self.sum.checked_div(n))
            .unwrap_or(0)
    }
}

fn main() -> ! {
    watchdog::start(8000);
    timer::init();
    mmu::enable();
    let mut report = Report::new(NAME, "usb-earphones", env!("FIRMWARE_VERSION"));
    let mut hc = test::start_ehci(&mut report);
    test::wait_for_device(&mut report, &hc);
    let speed = match hc.reset_root_port(0) {
        RootReset::Ready(speed) => speed,
        other => report.fail(format_args!("reset_root_port(0): {other:?}")),
    };
    let (target, _) = test::enumerate(&mut report, &mut hc, speed);
    let headset = match configure(&mut report, &mut hc, &target) {
        Ok(headset) => headset,
        Err(error) => report.fail(format_args!("configuration: {error:?}")),
    };
    if let Err(error) = stream(&mut report, &mut hc, &target, &headset) {
        report.fail(format_args!("streaming: {error:?}"));
    }
    report.pass();
}

/// Reads the configuration, says what audio it has, and selects it.
fn configure<H: Host>(report: &mut Report, hc: &mut H, target: &Target) -> Result<Headset, Error> {
    let mut config = [0u8; 1024];
    let got = hc.control(
        target,
        &Setup::get_descriptor(CONFIGURATION, 0, 0, 9),
        Data::In(&mut config[..9]),
    )?;
    let total = Configuration::total_length(&config[..got])
        .map_or(9, usize::from)
        .min(config.len());
    let got = hc.control(
        target,
        &Setup::get_descriptor(CONFIGURATION, 0, 0, u16::try_from(total).unwrap_or(9)),
        Data::In(&mut config[..total]),
    )?;
    let value = Configuration::parse(&config[..got]).map_or(1, |c| c.value);
    let Some(headset) = Headset::parse(&config[..got]) else {
        report.fail(format_args!("no audio streams"));
    };
    for (name, stream) in [
        ("microphone", headset.microphone),
        ("earpiece", headset.earpiece),
    ] {
        if let Some(s) = stream {
            writeln!(
                report,
                "{name}: interface {} alt {}, endpoint {:#04x} of {} bytes every {}, \
                 {} channels of {} bits, clock {}, unit {:?}",
                s.interface,
                s.alternate,
                s.endpoint,
                s.max_packet,
                s.interval,
                s.channels,
                s.bits,
                s.clock,
                s.feature_unit
            )
            .ok();
        }
    }
    hc.control(target, &Setup::set_configuration(value), Data::None)?;
    Ok(headset)
}

/// Sets a stream's clock to [`RATE`] and unmutes it; says what the clock
/// reads back.
fn prepare<H: Host>(
    report: &mut Report,
    hc: &mut H,
    target: &Target,
    control: u8,
    stream: &Stream,
) -> Result<(), Error> {
    hc.control(
        target,
        &setup(uac::set_sample_rate(control, stream.clock), 4),
        Data::Out(&RATE.to_le_bytes()),
    )?;
    let mut rate = [0u8; 4];
    hc.control(
        target,
        &setup(uac::get_sample_rate(control, stream.clock), 4),
        Data::In(&mut rate),
    )?;
    writeln!(
        report,
        "clock {} at {} Hz",
        stream.clock,
        u32::from_le_bytes(rate)
    )
    .ok();
    if let Some(unit) = stream.feature_unit {
        hc.control(
            target,
            &setup(uac::set_mute(control, unit), 1),
            Data::Out(&[0]),
        )?;
    }
    Ok(())
}

/// Selects a stream's alternate setting: 0 stops it.
fn select<H: Host>(
    hc: &mut H,
    target: &Target,
    stream: &Stream,
    alternate: u8,
) -> Result<usize, Error> {
    hc.control(
        target,
        &setup(uac::set_interface(stream.interface, alternate), 0),
        Data::None,
    )
}

fn endpoint(stream: &Stream) -> Endpoint {
    Endpoint {
        number: stream.endpoint & 0x0F,
        max_packet: stream.max_packet,
        interval: stream.interval,
    }
}

fn stream<H: Host>(
    report: &mut Report,
    hc: &mut H,
    target: &Target,
    headset: &Headset,
) -> Result<(), Error> {
    let (Some(microphone), Some(earpiece)) = (headset.microphone, headset.earpiece) else {
        report.fail(format_args!("not a headset: it needs both ways"));
    };
    prepare(report, hc, target, headset.control, &microphone)?;
    prepare(report, hc, target, headset.control, &earpiece)?;
    let mic = hc.open_iso(target, &endpoint(&microphone), true)?;
    let ear = hc.open_iso(target, &endpoint(&earpiece), false)?;
    select(hc, target, &microphone, microphone.alternate)?;
    select(hc, target, &earpiece, earpiece.alternate)?;
    writeln!(report, "streaming").ok();

    let frames = earpiece.frames_per_interval(RATE) as usize;
    let frame_bytes = earpiece.frame_bytes();
    let channels = usize::from(earpiece.channels);
    let mut tone = 0;
    let (mut said, mut heard, mut empty) = (0u32, 0u32, 0u32);
    let mut level = Level::default();
    let mut packet = [0u8; 64];
    let start = timer::now_us();
    let mut next_report = start + REPORT_US;
    let mut result = Ok(());
    while timer::now_us() - start < RUN_US {
        watchdog::feed();
        if let Err(e) = hc.service(|_| {}) {
            result = Err(e);
            break;
        }
        // The earpiece: the tone in both channels.
        while hc.iso_queued(ear) < EARPIECE_QUEUED {
            let bytes = frames * frame_bytes;
            for frame in packet[..bytes].chunks_exact_mut(frame_bytes) {
                let sample = TONE[tone].to_le_bytes();
                tone = (tone + 1) % TONE.len();
                for channel in frame.chunks_exact_mut(frame_bytes / channels) {
                    channel[..2].copy_from_slice(&sample);
                }
            }
            if !hc.iso_write(ear, &packet[..bytes]) {
                break;
            }
            said += 1;
        }
        // The microphone.
        while let Some(length) = hc.iso_read(mic, &mut packet) {
            heard += 1;
            empty += u32::from(length == 0);
            for &sample in packet[..length].as_chunks::<2>().0 {
                level.add(i16::from_le_bytes(sample));
            }
        }
        if timer::now_us() >= next_report {
            next_report += REPORT_US;
            writeln!(
                report,
                "said {said}, heard {heard} ({empty} empty); missed out {} in {}; \
                 queued out {} in {}; mic peak {} rms {} mean {}",
                hc.iso_missed(ear),
                hc.iso_missed(mic),
                hc.iso_queued(ear),
                hc.iso_queued(mic),
                level.peak,
                level.rms(),
                level.mean(),
            )
            .ok();
            level = Level::default();
        }
    }
    select(hc, target, &microphone, 0).ok();
    select(hc, target, &earpiece, 0).ok();
    hc.close_iso(mic);
    hc.close_iso(ear);
    writeln!(report, "said {said}, heard {heard}").ok();
    result
}

fn setup(r: uac::Request, length: u16) -> Setup {
    Setup {
        request_type: r.request_type,
        request: r.request,
        value: r.value,
        index: r.index,
        length,
    }
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    Report::panic(NAME, info);
}
