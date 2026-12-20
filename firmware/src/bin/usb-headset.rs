//! A USB headset on USB0, through the polled `usb-function` controller:
//! `usb-audio`'s UAC2 headset, as the call recorder carries it. The PC
//! sees a "sunxi-hal headset test" with headphones and a microphone. What
//! it plays is counted; the microphone sends a 1 kHz triangle wave.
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

sunxi_hal::entry!(main);

/// bcdUSB 2.0, an interface association device (class EF/02/01), 64-byte
/// EP0, 1209:0001, strings 1 and 2, one configuration.
const DEVICE: [u8; 18] = [
    18, 1, 0x00, 0x02, 0xEF, 0x02, 0x01, 64, 0x09, 0x12, 0x01, 0x00, 0x00, 0x01, 1, 2, 0, 1,
];
/// The same at the other speed.
const QUALIFIER: [u8; 10] = [10, 6, 0x00, 0x02, 0xEF, 0x02, 0x01, 64, 1, 0];
const CONFIGURATION_BYTES: usize = 9 + DESCRIPTOR_BYTES;

/// The configuration: its header, then the headset's interfaces from 0.
const fn configuration(high_speed: bool) -> [u8; CONFIGURATION_BYTES] {
    let mut bytes = [0; CONFIGURATION_BYTES];
    #[expect(clippy::cast_possible_truncation, reason = "a few hundred bytes")]
    let [low, high] = (CONFIGURATION_BYTES as u16).to_le_bytes();
    let header = [9, 2, low, high, INTERFACES, 1, 0, 0x80, 50];
    let function = descriptors(0, high_speed);
    let mut i = 0;
    while i < CONFIGURATION_BYTES {
        bytes[i] = if i < 9 { header[i] } else { function[i - 9] };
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
    strings: &["Zomp", "sunxi-hal headset test"],
};

/// The device: chapter 9 and the headset.
struct Device {
    standard: Standard,
    headset: Headset,
    open: ([EndpointInfo; 3], usize),
}

impl Device {
    fn high_speed(&self) -> bool {
        self.standard.speed() == Speed::High
    }

    fn update(&mut self) {
        self.open = self.headset.open_endpoints(self.high_speed());
    }
}

impl Function for Device {
    fn reset(&mut self) {
        self.standard.reset();
        self.headset.close();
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
        // SET_CONFIGURATION closes the streams.
        if setup.request_type == 0 && setup.request == 9 {
            self.headset.close();
            self.update();
        }
        self.standard.answer(setup, &DESCRIPTORS)
    }

    fn out_data(&mut self, data: &[u8]) -> Status {
        self.headset.out_data(data).unwrap_or(Status::Stall)
    }

    fn endpoints(&self) -> &[EndpointInfo] {
        &self.open.0[..self.open.1]
    }
}

fn main() -> ! {
    let mut uart = Uart0::new(115_200);
    writeln!(uart, "\nsunxi-hal {} usb-headset", env!("FIRMWARE_VERSION")).ok();
    let mut device = Device {
        standard: Standard::new(),
        headset: Headset::new(0),
        open: Headset::new(0).open_endpoints(true),
    };
    let mut usb = Controller::new(Speed::High, &mut device);
    let mut speed = Speed::Full;
    let mut packet = [0u8; 1024];
    let mut phase = 0usize;
    let (mut played, mut bytes, mut sent, mut feedbacks) = (0u32, 0usize, 0u32, 0u32);
    let mut next_report = timer::now_us() + 1_000_000;
    loop {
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
            let samples = &mut packet[..2 * SAMPLES_PER_PACKET];
            for sample in samples.as_chunks_mut::<2>().0 {
                sample.copy_from_slice(&triangle(phase).to_le_bytes());
                phase = (phase + 1) % SAMPLES_PER_PACKET;
            }
            if !done(usb.iso_write(MICROPHONE_IN, samples)) {
                break;
            }
            sent += 1;
        }
        if timer::now_us() >= next_report {
            next_report += 1_000_000;
            writeln!(
                uart,
                "played {played} packets ({bytes} bytes), sent {sent}, feedback {feedbacks}"
            )
            .ok();
            (played, bytes, sent, feedbacks) = (0, 0, 0, 0);
        }
        uart.poll_reset_request();
        watchdog::feed();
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
