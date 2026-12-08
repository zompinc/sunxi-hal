//! Talks to the board's `usb-loopback` program over USB: sends transfers of
//! sizes around the 64- and 512-byte packet boundaries, checks each comes back
//! unchanged, then measures throughput. Then it asks the device to
//! re-enumerate a few times, checking each time that the device leaves the
//! bus, comes back, and echoes again.
//!
//! ```text
//! cargo run --release            (in tools/usb-loopback)
//! ```

use std::process::ExitCode;
use std::time::{Duration, Instant};

use nusb::MaybeFuture;
use nusb::transfer::{Buffer, Bulk, In, Out};

/// pid.codes' test VID:PID, which usb-loopback uses.
const VID: u16 = 0x1209;
const PID: u16 = 0x0001;
const TIMEOUT: Duration = Duration::from_secs(2);
/// The device's receive buffer: a transfer this long ends without a short
/// packet.
const DEVICE_BUF: usize = 4096;
/// The transfer that asks the device to re-enumerate; the board's
/// usb-loopback matches the same bytes.
const REENUMERATE: &[u8] = b"sunxi-hal: re-enumerate";
/// Re-enumerations to check.
const CYCLES: usize = 6;

type Result<T> = std::result::Result<T, String>;

struct Loopback {
    out: nusb::Endpoint<Bulk, Out>,
    inp: nusb::Endpoint<Bulk, In>,
    mps: usize,
}

impl Loopback {
    fn open() -> Result<Self> {
        let info = nusb::list_devices()
            .wait()
            .map_err(|e| format!("listing USB devices: {e}"))?
            .find(|d| d.vendor_id() == VID && d.product_id() == PID)
            .ok_or("no usb-loopback device (1209:0001) on USB")?;
        println!(
            "found {} {} (serial {})",
            info.manufacturer_string().unwrap_or("?"),
            info.product_string().unwrap_or("?"),
            info.serial_number().unwrap_or("?")
        );
        let device = info.open().wait().map_err(|e| format!("opening: {e}"))?;
        let interface = device
            .claim_interface(0)
            .wait()
            .map_err(|e| format!("claiming interface 0: {e}"))?;
        let (mut ep_in, mut ep_out, mut mps) = (None, None, 64);
        if let Some(desc) = interface.descriptor() {
            for ep in desc.endpoints() {
                mps = ep.max_packet_size();
                if ep.address() & 0x80 != 0 {
                    ep_in = Some(ep.address());
                } else {
                    ep_out = Some(ep.address());
                }
            }
        }
        let (Some(ep_in), Some(ep_out)) = (ep_in, ep_out) else {
            return Err("interface 0 has no bulk endpoint pair".into());
        };
        println!("bulk OUT {ep_out:#04x}, IN {ep_in:#04x}, {mps}-byte packets");
        let err = |e: nusb::Error| format!("opening an endpoint: {e}");
        Ok(Self {
            out: interface.endpoint::<Bulk, Out>(ep_out).map_err(err)?,
            inp: interface.endpoint::<Bulk, In>(ep_in).map_err(err)?,
            mps,
        })
    }

    fn send(&mut self, data: &[u8]) -> Result<()> {
        let c = self
            .out
            .transfer_blocking(Buffer::from(data.to_vec()), TIMEOUT);
        c.status
            .map_err(|e| format!("send {} bytes: {e}", data.len()))
    }

    /// One echo: the data, plus a zero-length packet when it is a whole
    /// number of packets the device would otherwise wait past.
    fn echo(&mut self, data: &[u8]) -> Result<Vec<u8>> {
        self.send(data)?;
        if data.len().is_multiple_of(self.mps) && data.len() < DEVICE_BUF {
            self.send(&[])?;
        }
        // One packet more than the data, so the device's short or
        // zero-length packet ends the transfer.
        let want = (data.len() / self.mps + 1) * self.mps;
        let c = self.inp.transfer_blocking(Buffer::new(want), TIMEOUT);
        c.status
            .map_err(|e| format!("receive {} bytes: {e}", data.len()))?;
        Ok(c.buffer[..c.actual_len].to_vec())
    }
}

fn pattern(len: usize, seed: usize) -> Vec<u8> {
    #[expect(clippy::cast_possible_truncation, reason = "a byte pattern")]
    (0..len).map(|i| (i * 7 + seed * 13) as u8).collect()
}

/// Whether the device is on the bus.
fn present() -> Result<bool> {
    Ok(nusb::list_devices()
        .wait()
        .map_err(|e| format!("listing USB devices: {e}"))?
        .any(|d| d.vendor_id() == VID && d.product_id() == PID))
}

/// Waits up to `limit` for the device to be on the bus (or off it).
fn wait_for(on: bool, limit: Duration) -> Result<Duration> {
    let start = Instant::now();
    while present()? != on {
        if start.elapsed() > limit {
            let state = if on { "back" } else { "off the bus" };
            return Err(format!("device not {state} after {limit:?}"));
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    Ok(start.elapsed())
}

/// Echoes transfers of sizes around the packet boundaries.
fn check_sizes(usb: &mut Loopback) -> Result<()> {
    let sizes = [
        1, 2, 63, 64, 65, 127, 128, 500, 511, 512, 513, 1000, 1023, 1024, 1025, 4095, DEVICE_BUF,
    ];
    for (seed, &len) in sizes.iter().enumerate() {
        let data = pattern(len, seed);
        let back = usb.echo(&data)?;
        if back != data {
            let at = back.iter().zip(&data).position(|(a, b)| a != b);
            return Err(format!(
                "{len} bytes: got {} back, first difference at {at:?}",
                back.len()
            ));
        }
        println!("{len:>5} bytes: ok");
    }
    Ok(())
}

fn run() -> Result<()> {
    let mut usb = Loopback::open()?;
    check_sizes(&mut usb)?;
    // About 32 MiB each way: long enough to show a sustained rate.
    let rounds = 8192;
    let start = Instant::now();
    for seed in 0..rounds {
        let data = pattern(DEVICE_BUF, seed);
        if usb.echo(&data)? != data {
            return Err(format!("throughput round {seed}: data differs"));
        }
    }
    let secs = start.elapsed().as_secs_f64();
    #[expect(clippy::cast_precision_loss, reason = "a rate")]
    let mbit = (rounds * DEVICE_BUF) as f64 * 8.0 / secs / 1e6;
    println!("{rounds} x {DEVICE_BUF} bytes each way in {secs:.2} s: {mbit:.1} Mbit/s each way");
    for cycle in 1..=CYCLES {
        usb.send(REENUMERATE)?;
        drop(usb);
        let off = wait_for(false, Duration::from_secs(3))?;
        let back = wait_for(true, Duration::from_secs(10))?;
        println!(
            "re-enumeration {cycle}: off the bus after {} ms, back {} ms later",
            off.as_millis(),
            back.as_millis()
        );
        usb = Loopback::open()?;
        check_sizes(&mut usb)?;
    }
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => {
            println!("usb-loopback: all ok");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("usb-loopback: {e}");
            ExitCode::FAILURE
        }
    }
}
