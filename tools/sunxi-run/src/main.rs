//! Cargo runner for sunxi-hal programs: loads the ELF cargo built into the
//! H618's SRAM over USB with the boot ROM's FEL protocol, starts it in
//! `AArch64`, then shows the console with timestamps.
//!
//! ```text
//! sunxi-run <elf> [--port PORT] [--core N] [--until TEXT[|TEXT...]] [--timeout SECONDS]
//! sunxi-run --version
//! ```
//!
//! The board must come up in FEL: with `fel-sdboot.sunxi` on its SD card the
//! boot ROM goes straight there. If no FEL device is on USB, the runner asks a
//! running program to reset the board (programs that call
//! `Uart0::poll_reset_request` do), and failing that runs the command in
//! `SUNXI_POWER_CYCLE`, if set, to power-cycle it.
//!
//! The console port comes from `--port`, else `SUNXI_PORT`, else the only USB
//! serial port present. Without `--until` the console runs until Ctrl-C; with
//! it, the runner exits 0 on the first line containing one of the texts and 1
//! if `--timeout` (default 30 s) passes first.
//!
//! With `--core 1` (to 3) the program runs on that core instead, and the boot
//! ROM's FEL code goes on running on core 0, so the next program loads
//! without a reset.

mod fel;

use object::{Object, ObjectSegment};
use std::{
    env,
    process::{Command, ExitCode},
    time::{Duration, Instant},
};

/// The console rate.
const BAUD: u32 = 115_200;
/// What a program's `Uart0::poll_reset_request` waits for.
const RESET_REQUEST: &[u8] = &[0x04; 3];
/// How long the board takes from a reset to FEL showing up on USB.
const FEL_WAIT: Duration = Duration::from_secs(5);
/// The same after a power cycle, which also waits for the supply.
const POWER_CYCLE_WAIT: Duration = Duration::from_secs(20);
/// The part of SRAM A1 a program may occupy while FEL is running: above the
/// boot ROM's buffer at 0x21000 and below its buffers from 0x52a00.
const SRAM_RANGE: std::ops::Range<u64> = 0x22000..0x52A00;
/// DRAM, which a program may occupy once U-Boot's SPL has set it up; the
/// smallest Zero 2W has 1 GiB.
const DRAM_RANGE: std::ops::Range<u64> = 0x4000_0000..0x8000_0000;

type Result<T> = std::result::Result<T, String>;

struct Args {
    elf: String,
    port: Option<String>,
    until: Vec<String>,
    timeout: Duration,
    core: u32,
}

fn parse_args() -> Result<Args> {
    let mut args = env::args().skip(1);
    let mut elf = None;
    let mut port = None;
    let mut until = Vec::new();
    let mut timeout = Duration::from_secs(30);
    let mut core = 0;
    while let Some(arg) = args.next() {
        let mut value = |name: &str| args.next().ok_or(format!("{name} needs a value"));
        match arg.as_str() {
            "--version" => {
                println!("sunxi-run {}", env!("SUNXI_RUN_VERSION"));
                std::process::exit(0);
            }
            "--port" => port = Some(value("--port")?),
            "--core" => {
                let s = value("--core")?;
                core = s
                    .parse()
                    .ok()
                    .filter(|c| (0..=3).contains(c))
                    .ok_or(format!("bad --core {s}: 0 to 3"))?;
            }
            "--until" => until = value("--until")?.split('|').map(String::from).collect(),
            "--timeout" => {
                let s = value("--timeout")?;
                let secs: f64 = s.parse().map_err(|_| format!("bad --timeout {s}"))?;
                timeout = Duration::from_secs_f64(secs);
            }
            _ if arg.starts_with("--") => return Err(format!("unknown option {arg}")),
            _ if elf.is_none() => elf = Some(arg),
            _ => return Err(format!("unexpected argument {arg}")),
        }
    }
    Ok(Args {
        elf: elf.ok_or("usage: sunxi-run <elf> [--port PORT] [--until TEXT] [--timeout S]")?,
        port,
        until,
        timeout,
        core,
    })
}

/// A program as FEL loads it: its loadable segments laid out from the lowest
/// address, as `objcopy -O binary` makes them, and its entry point.
struct Program {
    base: u32,
    image: Vec<u8>,
    entry: u32,
}

fn load_elf(path: &str) -> Result<Program> {
    let data = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
    let file = object::File::parse(&*data).map_err(|e| format!("{path}: {e}"))?;
    let segments: Vec<_> = file
        .segments()
        .filter_map(|s| {
            let bytes = s.data().ok()?;
            (!bytes.is_empty()).then_some((s.address(), bytes))
        })
        .collect();
    let base = segments
        .iter()
        .map(|s| s.0)
        .min()
        .ok_or("no loadable segments")?;
    let end = segments
        .iter()
        .map(|(a, b)| a + b.len() as u64)
        .max()
        .unwrap_or(base);
    let fits = |range: &std::ops::Range<u64>| range.contains(&base) && end <= range.end;
    if !fits(&SRAM_RANGE) && !fits(&DRAM_RANGE) {
        return Err(format!(
            "{path}: occupies {base:#x}..{end:#x}, outside SRAM A1's free {:#x}..{:#x} \
             and DRAM {:#x}..{:#x}",
            SRAM_RANGE.start, SRAM_RANGE.end, DRAM_RANGE.start, DRAM_RANGE.end
        ));
    }
    let too_big = |_| format!("{path}: image too large");
    let mut image = vec![0u8; usize::try_from(end - base).map_err(too_big)?];
    for (addr, bytes) in segments {
        let off = usize::try_from(addr - base).map_err(too_big)?;
        image[off..off + bytes.len()].copy_from_slice(bytes);
    }
    // LOAD_RANGE is below 4 GiB, so both fit.
    Ok(Program {
        base: u32::try_from(base).map_err(too_big)?,
        image,
        entry: u32::try_from(file.entry()).map_err(too_big)?,
    })
}

fn pick_port(explicit: Option<String>) -> Result<String> {
    if let Some(p) = explicit.or_else(|| env::var("SUNXI_PORT").ok()) {
        return Ok(p);
    }
    let ports = serialport::available_ports().map_err(|e| e.to_string())?;
    let usb: Vec<_> = ports
        .into_iter()
        .filter(|p| matches!(p.port_type, serialport::SerialPortType::UsbPort(_)))
        .map(|p| p.port_name)
        .collect();
    match usb.as_slice() {
        [one] => Ok(one.clone()),
        [] => Err("no USB serial port found; set SUNXI_PORT or pass --port".into()),
        many => Err(format!(
            "several USB serial ports ({}); set SUNXI_PORT",
            many.join(", ")
        )),
    }
}

fn wait_for_fel(limit: Duration) -> bool {
    let start = Instant::now();
    while start.elapsed() < limit {
        if fel::present() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    false
}

/// Gets the board into FEL: it may be there already, running a program that
/// resets on request, or in need of a power cycle.
fn reach_fel(port: &mut dyn serialport::SerialPort) -> Result<()> {
    if fel::present() {
        return Ok(());
    }
    eprintln!("sunxi-run: no FEL device; asking the running program to reset");
    port.write_all(RESET_REQUEST).map_err(|e| e.to_string())?;
    if wait_for_fel(FEL_WAIT) {
        return Ok(());
    }
    let Ok(cycle) = env::var("SUNXI_POWER_CYCLE") else {
        return Err(
            "no FEL device: power-cycle the board (with fel-sdboot.sunxi on its SD \
                    card), or set SUNXI_POWER_CYCLE to a command that does"
                .into(),
        );
    };
    eprintln!("sunxi-run: power-cycling with `{cycle}`");
    let status = shell(&cycle)
        .status()
        .map_err(|e| format!("running `{cycle}`: {e}"))?;
    if !status.success() {
        return Err(format!("`{cycle}` failed: {status}"));
    }
    if wait_for_fel(POWER_CYCLE_WAIT) {
        Ok(())
    } else {
        Err("still no FEL device after the power cycle; is fel-sdboot.sunxi on the card?".into())
    }
}

fn shell(command: &str) -> Command {
    if cfg!(windows) {
        let mut c = Command::new("cmd");
        c.args(["/C", command]);
        c
    } else {
        let mut c = Command::new("sh");
        c.args(["-c", command]);
        c
    }
}

fn load(program: &Program, core: u32) -> Result<()> {
    let mut fel = fel::Fel::open()?;
    let soc = fel.soc_id()?;
    if soc != fel::SOC_H616 {
        return Err(format!(
            "the SoC is {soc:#06x}, not an H616/H618 ({:#06x})",
            fel::SOC_H616
        ));
    }
    // A program from an earlier run may still be running on another core,
    // alongside FEL.
    for other in 1..=3 {
        fel.stop_core(other)?;
    }
    if DRAM_RANGE.contains(&u64::from(program.base)) {
        let path = env::var("SUNXI_SPL").map_err(|_| {
            "the program runs from DRAM: set SUNXI_SPL to U-Boot's SPL \
             (scripts/build-spl.ps1 builds artifacts/sunxi-spl.bin)"
                .to_owned()
        })?;
        let spl = std::fs::read(&path).map_err(|e| format!("{path}: {e}"))?;
        let start = Instant::now();
        fel.run_spl(&spl)?;
        eprintln!(
            "sunxi-run: DRAM set up by {path} in {:.2} s",
            start.elapsed().as_secs_f64()
        );
    }
    let start = Instant::now();
    fel.write(program.base, &program.image)?;
    // Read it back: a cheap check that FEL wrote where the program expects.
    if fel.read(program.base, program.image.len())? != program.image {
        return Err("the program read back from SRAM differs from what was written".into());
    }
    eprintln!(
        "sunxi-run: loaded {} bytes at {:#x} in {:.2} s; starting at {:#x}",
        program.image.len(),
        program.base,
        start.elapsed().as_secs_f64(),
        program.entry
    );
    if core == 0 {
        fel.start_aarch64(program.entry)
    } else {
        fel.start_core(core, program.entry)?;
        // FEL should still answer, on core 0.
        fel.soc_id()
            .map_err(|e| format!("FEL stopped answering after starting core {core}: {e}"))?;
        eprintln!("sunxi-run: started on core {core}; FEL still answers on core 0");
        Ok(())
    }
}

/// Prints console lines; returns whether a line matched `until`.
fn console(port: &mut dyn serialport::SerialPort, until: &[String], timeout: Duration) -> bool {
    let start = Instant::now();
    let mut line = Vec::new();
    let mut buf = [0u8; 256];
    while until.is_empty() || start.elapsed() < timeout {
        let Ok(n) = port.read(&mut buf) else { continue };
        for &b in &buf[..n] {
            match b {
                b'\n' => {
                    let text = String::from_utf8_lossy(&line);
                    println!("[{:8.3}] {text}", start.elapsed().as_secs_f64());
                    if until.iter().any(|u| text.contains(u.as_str())) {
                        return true;
                    }
                    line.clear();
                }
                b'\r' => {}
                _ => line.push(b),
            }
        }
    }
    false
}

fn run() -> Result<bool> {
    let args = parse_args()?;
    let program = load_elf(&args.elf)?;
    let name = pick_port(args.port)?;
    // Open the console first, so nothing the program prints is lost.
    let mut port = serialport::new(&name, BAUD)
        .timeout(Duration::from_millis(50))
        .open()
        .map_err(|e| format!("{name}: {e}"))?;
    eprintln!("sunxi-run: {} on {name}", args.elf);
    reach_fel(&mut *port)?;
    port.clear(serialport::ClearBuffer::Input)
        .map_err(|e| e.to_string())?;
    if let Err(e) = load(&program, args.core) {
        // What reached the console says how far the load got: U-Boot's SPL
        // reports each step there.
        eprintln!("sunxi-run: console output since the load began:");
        console(&mut *port, &["\u{0}".to_owned()], Duration::from_secs(1));
        return Err(e);
    }
    Ok(console(&mut *port, &args.until, args.timeout))
}

fn main() -> ExitCode {
    match run() {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => {
            eprintln!("sunxi-run: timed out");
            ExitCode::FAILURE
        }
        Err(e) => {
            eprintln!("sunxi-run: {e}");
            ExitCode::from(2)
        }
    }
}
