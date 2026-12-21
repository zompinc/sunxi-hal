//! A USB headset on USB0, through the polled `usb-function` controller:
//! `usb-audio`'s UAC2 headset and `usb-mtp`'s MTP interface, as the call
//! recorder carries them. The PC sees a "sunxi-hal headset test" with
//! headphones and a microphone, and a media device holding `TEST.BIN`.
//! What it plays is counted; the microphone sends a 1 kHz triangle wave.
//!
//! The MTP interface says still-image class (6, 1, 1) here, which Windows
//! binds without the Microsoft OS 2.0 descriptors the call recorder sends.
//!
//! The console (UART0) prints the bus events, the streams opening and
//! closing, and once a second the packets moved.
//!
//! VID:PID 1209:0001 is pid.codes' test ID, for development only.

#![no_std]
#![no_main]

use core::fmt::Write;
use sunxi_hal::uart::Uart0;
use sunxi_hal::usb_function::Controller;
use sunxi_hal::{timer, watchdog};
use usb_audio::{
    DESCRIPTOR_BYTES, FEEDBACK_IN, Headset, INTERFACES, MICROPHONE_IN, NOMINAL_FEEDBACK,
    SAMPLES_PER_PACKET, SPEAKER_OUT, descriptors, feedback,
};
use usb_function::standard::{Descriptors, Standard, State};
use usb_function::{
    EndpointInfo, Endpoints, Function, Reply, Setup, Speed, Status, endpoints::done,
};
use usb_mtp::link::{self, Link, Request};
use usb_mtp::{Failure, Identity, Object, Store};

sunxi_hal::entry!(main);

/// bcdUSB 2.0, an interface association device (class EF/02/01), 64-byte
/// EP0, 1209:0001, strings 1 and 2, one configuration.
const DEVICE: [u8; 18] = [
    18, 1, 0x00, 0x02, 0xEF, 0x02, 0x01, 64, 0x09, 0x12, 0x01, 0x00, 0x00, 0x01, 1, 2, 0, 1,
];
/// The same at the other speed.
const QUALIFIER: [u8; 10] = [10, 6, 0x00, 0x02, 0xEF, 0x02, 0x01, 64, 1, 0];
/// The MTP interface's number and name string, after the headset's.
const MTP_INTERFACE: u8 = INTERFACES;
const MTP_NAME: u8 = 3;
const CONFIGURATION_BYTES: usize = 9 + DESCRIPTOR_BYTES + link::DESCRIPTOR_BYTES;

/// The configuration: its header, the headset's interfaces from 0, then
/// MTP's.
const fn configuration(high_speed: bool) -> [u8; CONFIGURATION_BYTES] {
    let mut bytes = [0; CONFIGURATION_BYTES];
    #[expect(clippy::cast_possible_truncation, reason = "a few hundred bytes")]
    let [low, high] = (CONFIGURATION_BYTES as u16).to_le_bytes();
    let header = [9, 2, low, high, INTERFACES + 1, 1, 0, 0x80, 50];
    let function = descriptors(0, high_speed);
    let mut mtp = link::descriptors(MTP_INTERFACE, MTP_NAME, high_speed);
    // Still-image class, for Windows' own driver.
    (mtp[5], mtp[6], mtp[7]) = (6, 1, 1);
    let mut i = 0;
    while i < CONFIGURATION_BYTES {
        bytes[i] = if i < 9 {
            header[i]
        } else if i < 9 + DESCRIPTOR_BYTES {
            function[i - 9]
        } else {
            mtp[i - 9 - DESCRIPTOR_BYTES]
        };
        i += 1;
    }
    bytes
}

static FULL_SPEED: [u8; CONFIGURATION_BYTES] = configuration(false);
static HIGH_SPEED: [u8; CONFIGURATION_BYTES] = configuration(true);
static DESCRIPTORS: Descriptors<'static> = Descriptors {
    device: &DEVICE,
    qualifier: &QUALIFIER,
    full_speed: &FULL_SPEED,
    high_speed: &HIGH_SPEED,
    // The streams' endpoints come with their alternate settings.
    full_speed_endpoints: &[],
    high_speed_endpoints: &[],
    strings: &["Zomp", "sunxi-hal headset test", link::INTERFACE_STRING],
};

/// The device: chapter 9, the headset and MTP.
struct Device {
    standard: Standard,
    headset: Headset,
    mtp: Link,
    /// MTP's endpoints, then the streams' that are open.
    open: [EndpointInfo; 6],
    open_len: usize,
}

impl Device {
    fn high_speed(&self) -> bool {
        self.standard.speed() == Speed::High
    }

    fn update(&mut self) {
        let high_speed = self.high_speed();
        let (streams, n) = self.headset.open_endpoints(high_speed);
        self.open[..3].copy_from_slice(&link::endpoints(high_speed));
        self.open[3..3 + n].copy_from_slice(&streams[..n]);
        self.open_len = 3 + n;
    }
}

impl Function for Device {
    fn reset(&mut self) {
        self.standard.reset();
        self.headset.close();
        self.mtp.reset(Request::Reset);
        self.update();
    }

    fn set_speed(&mut self, speed: Speed) {
        self.standard.set_speed(speed);
        self.update();
    }

    fn setup(&mut self, setup: &Setup) -> Reply<'_> {
        let configured = self.standard.state() == State::Configured;
        if let Some(reply) = self.headset.setup(setup, configured) {
            self.update();
            return reply;
        }
        if let Some((reply, request)) = link::class(setup, MTP_INTERFACE) {
            if request != Request::None {
                self.mtp.reset(request);
            }
            return reply;
        }
        // SET_CONFIGURATION closes the streams and MTP's session.
        if setup.request_type == 0 && setup.request == 9 {
            self.headset.close();
            self.mtp.reset(Request::Reset);
            self.update();
        }
        self.standard.answer(setup, &DESCRIPTORS)
    }

    fn out_data(&mut self, data: &[u8]) -> Status {
        self.headset.out_data(data).unwrap_or(Status::Stall)
    }

    fn endpoints(&self) -> &[EndpointInfo] {
        &self.open[..self.open_len]
    }
}

fn main() -> ! {
    let mut uart = Uart0::new(115_200);
    writeln!(uart, "\nsunxi-hal {} usb-headset", env!("FIRMWARE_VERSION")).ok();
    let mut device = Device {
        standard: Standard::new(),
        headset: Headset::new(0),
        mtp: Link::new(),
        open: [link::endpoints(true)[0]; 6],
        open_len: 0,
    };
    device.update();
    let mut store = TestFile;
    let mut usb = Controller::new(Speed::High, &mut device);
    let mut speed = Speed::Full;
    let mut packet = [0u8; 1024];
    let mut phase = 0usize;
    let mut phase_ms = 0u32;
    let (mut played, mut bytes, mut sent, mut feedbacks) = (0u32, 0usize, 0u32, 0u32);
    // The loudest sample played this second.
    let mut peak = 0u16;
    // Bus frames (milliseconds of the host's clock) since the report, and
    // the longest pass of the loop outside the report.
    let mut frame = usb.frame();
    let mut frames = 0u32;
    let mut longest = 0u64;
    let mut last = timer::now_us();
    let mut next_report = timer::now_us() + REPORT_US;
    loop {
        let start = timer::now_us();
        longest = longest.max(start - last);
        last = start;
        let now = usb.frame();
        frames += u32::from(now.wrapping_sub(frame) & 0x7FF);
        frame = now;
        let notice = usb.poll(&mut device);
        if notice.reset {
            writeln!(uart, "bus reset").ok();
        }
        if let Some(s) = notice.connected {
            speed = s;
            writeln!(uart, "connected at {s:?} speed").ok();
        }
        if notice.configuration {
            writeln!(uart, "configured: {}", device.standard.configuration()).ok();
        }
        if notice.interface {
            writeln!(
                uart,
                "streams: headphones {}, microphone {}",
                device.headset.speaker_open(),
                device.headset.microphone_open()
            )
            .ok();
        }
        // What the PC plays.
        while let Some(len) = done(usb.iso_read(SPEAKER_OUT, &mut packet)) {
            played += 1;
            bytes += len;
            for sample in packet[..len].as_chunks::<2>().0 {
                peak = peak.max(i16::from_le_bytes(*sample).unsigned_abs());
            }
        }
        // The rate the PC follows: nominal, as nothing consumes the audio.
        if device.headset.speaker_open() && usb.iso_space(FEEDBACK_IN) > 0 {
            let (value, len) = feedback(speed, NOMINAL_FEEDBACK);
            if done(usb.iso_write(FEEDBACK_IN, &value[..len])) {
                feedbacks += 1;
            }
        }
        // The microphone: a millisecond of a 1 kHz triangle per packet.
        while device.headset.microphone_open() && usb.iso_space(MICROPHONE_IN) > 0 {
            // Half a second on, half off: Windows' noise suppression
            // takes a steady tone out.
            let on = phase_ms < 500;
            phase_ms = (phase_ms + 1) % 1000;
            let samples = &mut packet[..2 * SAMPLES_PER_PACKET];
            for sample in samples.as_chunks_mut::<2>().0 {
                let value = if on { triangle(phase) } else { 0 };
                sample.copy_from_slice(&value.to_le_bytes());
                phase = (phase + 1) % SAMPLES_PER_PACKET;
            }
            if !done(usb.iso_write(MICROPHONE_IN, samples)) {
                break;
            }
            sent += 1;
        }
        if device.standard.state() == State::Configured {
            device.mtp.poll(&mut usb, &IDENTITY, &mut store);
        }
        if timer::now_us() >= next_report {
            next_report += REPORT_US;
            writeln!(
                uart,
                "{frames} frames: played {played} ({bytes} bytes, peak {peak}), sent {sent}, feedback {feedbacks}, longest loop {longest} us"
            )
            .ok();
            (played, bytes, sent, feedbacks, peak, frames) = (0, 0, 0, 0, 0, 0);
            // The report itself is not the loop's.
            last = timer::now_us();
            longest = 0;
        }
        uart.poll_reset_request();
        watchdog::feed();
    }
}

/// How often the console reports: a line takes about 8 ms at 115200
/// baud, longer than the isochronous FIFOs hold.
const REPORT_US: u64 = 10_000_000;

const IDENTITY: Identity<'static> = Identity {
    manufacturer: "Zomp",
    model: "sunxi-hal headset test",
    version: env!("FIRMWARE_VERSION"),
    serial: "0001",
};

/// MTP's storage: one read-only file, `TEST.BIN`, whose byte at `i` is
/// `i % 251`, so a copy can be checked.
struct TestFile;

const TEST_SIZE: u32 = 4 << 20;
const TEST: Object = Object {
    handle: 1,
    name: *b"TEST.BIN\0\0\0\0",
    name_len: 8,
    size: TEST_SIZE,
    // 2026-12-20, 12:00.
    modified: ((46 << 9) + (12 << 5) + 20, 12 << 11),
};

impl Store for TestFile {
    fn ready(&mut self) -> bool {
        true
    }

    fn can_transfer(&mut self) -> bool {
        true
    }

    fn space(&mut self) -> (u64, u64) {
        (u64::from(TEST_SIZE), 0)
    }

    fn next(&mut self, after: u32) -> Result<Option<Object>, Failure> {
        Ok((after < TEST.handle).then_some(TEST))
    }

    fn object(&mut self, handle: u32) -> Result<Object, Failure> {
        if handle == TEST.handle {
            Ok(TEST)
        } else {
            Err(Failure::Gone)
        }
    }

    fn read(&mut self, handle: u32, offset: u32, out: &mut [u8]) -> Result<usize, Failure> {
        self.object(handle)?;
        let n = out.len().min(TEST_SIZE.saturating_sub(offset) as usize);
        for (i, byte) in out[..n].iter_mut().enumerate() {
            #[expect(clippy::cast_possible_truncation, reason = "below 251")]
            let value = ((offset as usize + i) % 251) as u8;
            *byte = value;
        }
        Ok(n)
    }

    fn delete(&mut self, _handle: u32) -> Result<(), Failure> {
        Err(Failure::Refused)
    }
}

/// Sample `i` of a triangle wave one packet (1 ms) long, at a quarter of
/// full scale.
fn triangle(i: usize) -> i16 {
    let half = SAMPLES_PER_PACKET / 2;
    let up = if i < half { i } else { SAMPLES_PER_PACKET - i };
    // From -8192 at 0 to 8192 at half, in steps of 16384 / half.
    let step = i16::try_from(16_384 / half).unwrap_or(0);
    i16::try_from(up).unwrap_or(0) * step - 8192
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    writeln!(Uart0::steal(), "\nusb-headset: {info}").ok();
    loop {}
}
