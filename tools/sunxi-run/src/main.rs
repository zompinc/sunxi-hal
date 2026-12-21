//! Cargo runner for sunxi-hal programs: loads the ELF cargo built into the
//! H618's SRAM over USB with the boot ROM's FEL protocol, starts it in
//! `AArch64`, then shows the console with timestamps.
//!
//! ```text
//! sunxi-run <elf> [--port PORT] [--core N] [--data ADDR=FILE]... [--until TEXT[|TEXT...]]
//!           [--fail TEXT[|TEXT...]] [--timeout SECONDS] [--read ADDR+LEN=FILE]...
//! sunxi-run <elf> --image FILE --selector ELF [--data ADDR=FILE]...
//! sunxi-run <elf> --slot FILE [--data ADDR=FILE]...
//! sunxi-run <elf> --update FILE [--data ADDR=FILE]...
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
//! if `--timeout` (default 30 s) passes first, or a line contains one of the
//! `--fail` texts.
//!
//! With `--core 1` (to 3) the program runs on that core instead, and the boot
//! ROM's FEL code goes on running on core 0. A program that writes to the
//! memory console (`sunxi_hal::memlog`, the `SUNXI_LOG` symbol) runs on core 1
//! unless `--core` says otherwise, and the runner reads its console over FEL:
//! no serial cable needed. To load the next program, the runner resets the
//! board through FEL, as starting a core a second time hangs FEL.
//!
//! `--data ADDR=FILE` writes a file the program needs (firmware for a
//! peripheral, say) to memory before the program starts: its length as a
//! little-endian 32-bit word at `ADDR`, then its bytes from `ADDR + 4`.
//! Addresses in DRAM have U-Boot's SPL set DRAM up first, as a program there
//! does.
//!
//! `--read ADDR+LEN=FILE` saves `LEN` bytes of memory at `ADDR` to a file
//! over FEL once an `--until` line has arrived: what a program left in
//! memory, such as a copy of the SPI flash. It needs FEL running, so the
//! program must run on core 1 to 3.
//!
//! `--slot FILE` and `--image FILE` touch no board. `--slot` writes a
//! program slot (`sunxi_flash::slot`): the program and the `--data` files,
//! which boot-select copies where `--data` would have put them. It is what
//! an update writes (the slot-write program, say). `--image` writes a whole
//! SPI flash image, laid out as `sunxi_flash` describes: U-Boot's SPL
//! (`SUNXI_SPL`, built with SPI boot by scripts/build-spl.ps1) at 0, the
//! boot-select program given by `--selector` as a U-Boot legacy image at
//! 1 MiB, and the slot in slot A. Write it with the spi-write program.
//!
//! `--update FILE` writes the slot signed as an update (ab-boot's `update`),
//! which the program installs into its spare slot. The product and version
//! come from the program's symbols `UPDATE_PRODUCT` and `UPDATE_VERSION`;
//! the signing key is `UPDATE_SIGNING_KEY`, 32 bytes in hex, never printed.

mod fel;

use object::{Object, ObjectSegment, ObjectSymbol};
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
    data: Vec<(u32, String)>,
    read: Vec<(u32, u32, String)>,
    fail: Vec<String>,
    image: Option<String>,
    selector: Option<String>,
    slot: Option<String>,
    update: Option<String>,
    port: Option<String>,
    until: Vec<String>,
    timeout: Duration,
    core: Option<u32>,
}

fn parse_args() -> Result<Args> {
    let mut args = env::args().skip(1);
    let mut elf = None;
    let mut port = None;
    let mut until = Vec::new();
    let mut timeout = Duration::from_secs(30);
    let mut core = None;
    let mut data = Vec::new();
    let mut read = Vec::new();
    let mut fail = Vec::new();
    let mut image = None;
    let mut selector = None;
    let mut slot = None;
    let mut update = None;
    while let Some(arg) = args.next() {
        let mut value = |name: &str| args.next().ok_or(format!("{name} needs a value"));
        match arg.as_str() {
            "--version" => {
                println!("sunxi-run {}", env!("SUNXI_RUN_VERSION"));
                std::process::exit(0);
            }
            "--port" => port = Some(value("--port")?),
            "--data" => {
                let s = value("--data")?;
                let (addr, path) = s
                    .split_once('=')
                    .ok_or(format!("--data {s}: expected ADDR=FILE"))?;
                let addr = hex(addr).ok_or(format!("--data {s}: the address is not hex"))?;
                data.push((addr, path.to_owned()));
            }
            "--read" => {
                let s = value("--read")?;
                let bad = || format!("--read {s}: expected ADDR+LEN=FILE, in hex");
                let (range, path) = s.split_once('=').ok_or_else(bad)?;
                let (addr, len) = range.split_once('+').ok_or_else(bad)?;
                read.push((
                    hex(addr).ok_or_else(bad)?,
                    hex(len).ok_or_else(bad)?,
                    path.to_owned(),
                ));
            }
            "--image" => image = Some(value("--image")?),
            "--selector" => selector = Some(value("--selector")?),
            "--slot" => slot = Some(value("--slot")?),
            "--update" => update = Some(value("--update")?),
            "--fail" => fail = value("--fail")?.split('|').map(String::from).collect(),
            "--core" => {
                let s = value("--core")?;
                core = Some(
                    s.parse()
                        .ok()
                        .filter(|c| (0..=3).contains(c))
                        .ok_or(format!("bad --core {s}: 0 to 3"))?,
                );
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
    if image.is_some() != selector.is_some() {
        return Err("--image and --selector go together".into());
    }
    if [&image, &slot, &update]
        .iter()
        .filter(|o| o.is_some())
        .count()
        > 1
    {
        return Err("--image, --slot and --update each write a file: give one".into());
    }
    if !read.is_empty() && until.is_empty() {
        return Err("--read needs --until, to know when the memory is ready".into());
    }
    Ok(Args {
        data,
        read,
        fail,
        image,
        selector,
        slot,
        update,
        elf: elf.ok_or("usage: sunxi-run <elf> [--port PORT] [--until TEXT] [--timeout S]")?,
        port,
        until,
        timeout,
        core,
    })
}

/// A hex number, with or without `0x` and `_` separators.
fn hex(s: &str) -> Option<u32> {
    u32::from_str_radix(&s.trim_start_matches("0x").replace('_', ""), 16).ok()
}

/// A program as FEL loads it: its loadable segments laid out from the lowest
/// address, as `objcopy -O binary` makes them, and its entry point.
struct Program {
    base: u32,
    image: Vec<u8>,
    entry: u32,
    /// Where its memory console is, if it has one.
    log: Option<u32>,
    /// The ELF file as read, so `--update` signs the version of the same
    /// bytes the image came from.
    elf: Vec<u8>,
}

/// The memory console's header, as `sunxi_hal::memlog` lays it out.
const LOG_MAGIC: u32 = u32::from_le_bytes(*b"SXLG");
const LOG_HEADER: u32 = 16;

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
    let log = file
        .symbols()
        .find(|s| s.name() == Ok("SUNXI_LOG"))
        .map(|s| u32::try_from(s.address()).map_err(too_big))
        .transpose()?;
    // The ranges are below 4 GiB, so these fit.
    let base = u32::try_from(base).map_err(too_big)?;
    let entry = u32::try_from(file.entry()).map_err(too_big)?;
    Ok(Program {
        base,
        image,
        entry,
        log,
        elf: data,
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
fn reach_fel(port: Option<&mut Box<dyn serialport::SerialPort>>) -> Result<()> {
    if fel::present() {
        return Ok(());
    }
    if let Some(port) = port {
        eprintln!("sunxi-run: no FEL device; asking the running program to reset");
        port.write_all(RESET_REQUEST).map_err(|e| e.to_string())?;
        if wait_for_fel(FEL_WAIT) {
            return Ok(());
        }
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

/// A file for `--data`: its length, then its bytes.
fn data_image(path: &str) -> Result<Vec<u8>> {
    let bytes = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
    sunxi_flash::slot::data_file(&bytes).map_err(|_| format!("{path}: too large"))
}

/// The program and the `--data` files as a slot (see `--slot`).
fn slot_image(program: &Program, data: &[(u32, String)]) -> Result<Vec<u8>> {
    if !DRAM_RANGE.contains(&u64::from(program.base)) {
        return Err("a slot needs a program that runs from DRAM".into());
    }
    if program.entry != program.base {
        return Err("a slot needs a program that starts at its first byte".into());
    }
    let files = data
        .iter()
        .map(|(addr, path)| {
            Ok((
                *addr,
                std::fs::read(path).map_err(|e| format!("{path}: {e}"))?,
            ))
        })
        .collect::<Result<Vec<_>>>()?;
    let files: Vec<_> = files.iter().map(|(a, b)| (*a, b.as_slice())).collect();
    sunxi_flash::slot::build(&sunxi_flash::LAYOUT, program.base, &program.image, &files)
        .map_err(|e| format!("the slot: {e:?} (at most 6 MiB, in DRAM below 0x7f000000)"))
}

/// Writes the signed update of `program`, read from `elf` (see `--update`).
fn write_update(elf: &str, program: &Program, data: &[(u32, String)], path: &str) -> Result<()> {
    use sunxi_flash::update::host;
    let slot = slot_image(program, data)?;
    let key = host::signing_key_from_env().map_err(|e| e.to_string())?;
    let (update, product) =
        host::sign_program(&program.elf, &slot, &key).map_err(|e| format!("{elf}: {e}"))?;
    // Written whole or not at all, so a failure never leaves part of one.
    let part = format!("{path}.part");
    std::fs::write(&part, &update).map_err(|e| format!("{part}: {e}"))?;
    std::fs::rename(&part, path).map_err(|e| format!("{path}: {e}"))?;
    eprintln!("sunxi-run: wrote {path}: {product}, {} bytes", update.len());
    Ok(())
}

/// Writes the SPI flash image that boots `program` (see `--image`).
fn flash_image(
    program: &Program,
    data: &[(u32, String)],
    selector: &str,
    path: &str,
) -> Result<()> {
    let spl_path = env::var("SUNXI_SPL").map_err(|_| "--image needs SUNXI_SPL, U-Boot's SPL")?;
    let spl = std::fs::read(&spl_path).map_err(|e| format!("{spl_path}: {e}"))?;
    let selector_offset = sunxi_flash::SELECTOR as usize;
    let slot_offset = sunxi_flash::LAYOUT.offset(sunxi_flash::Slot::A) as usize;
    if spl.get(4..12) != Some(b"eGON.BT0") || spl.len() > selector_offset {
        return Err(format!(
            "{spl_path}: not a U-Boot SPL with an eGON.BT0 header"
        ));
    }
    let select = load_elf(selector)?;
    if !DRAM_RANGE.contains(&u64::from(select.base)) {
        return Err(format!("{selector}: not boot-select, which runs from DRAM"));
    }
    let slot = slot_image(program, data)?;

    let mut out = spl;
    out.resize(selector_offset, 0xFF);
    out.extend(legacy_image(&select));
    if out.len() > slot_offset {
        return Err(format!("{selector}: does not fit before slot A"));
    }
    out.resize(slot_offset, 0xFF);
    out.extend(slot);
    std::fs::write(path, &out).map_err(|e| format!("{path}: {e}"))?;
    eprintln!(
        "sunxi-run: wrote {path}: {} bytes (SPL, boot-select at {selector_offset:#x}, slot A at {slot_offset:#x} with {} files)",
        out.len(),
        data.len()
    );
    Ok(())
}

/// The program as a U-Boot legacy image: a 64-byte big-endian header (magic,
/// header CRC, time, size, load address, entry, data CRC, then OS U-Boot,
/// architecture Arm64, type firmware, no compression, and a name), then
/// the program. U-Boot's SPL loads it to the load address and jumps to the
/// entry point.
fn legacy_image(program: &Program) -> Vec<u8> {
    const MAGIC: u32 = 0x2705_1956;
    const OS_U_BOOT: u8 = 17;
    const ARCH_ARM64: u8 = 22;
    const TYPE_FIRMWARE: u8 = 5;
    let size = u32::try_from(program.image.len()).expect("ELF segments under 4 GiB");
    let header = |header_crc: u32| {
        let mut h = Vec::with_capacity(64);
        for word in [
            MAGIC,
            header_crc,
            0,
            size,
            program.base,
            program.entry,
            crc32(&program.image),
        ] {
            h.extend(word.to_be_bytes());
        }
        h.extend([OS_U_BOOT, ARCH_ARM64, TYPE_FIRMWARE, 0]);
        let mut name = [0u8; 32];
        name[..9].copy_from_slice(b"sunxi-hal");
        h.extend(name);
        h
    };
    let mut image = header(crc32(&header(0)));
    image.extend(&program.image);
    image
}

/// CRC-32 (IEEE, as zlib computes it), bit by bit: the images are small.
fn crc32(data: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xEDB8_8320 & (crc & 1).wrapping_neg());
        }
    }
    !crc
}

/// How much of the program each read-back reads.
const READBACK_CHUNK: usize = 64 * 1024;

fn load(fel: &mut fel::Fel, program: &Program, data: &[(u32, Vec<u8>)], core: u32) -> Result<()> {
    let soc = fel
        .soc_id()
        .map_err(|e| format!("reading the SoC id: {e}"))?;
    if soc != fel::SOC_H616 {
        return Err(format!(
            "the SoC is {soc:#06x}, not an H616/H618 ({:#06x})",
            fel::SOC_H616
        ));
    }
    let in_dram = |addr: u32| DRAM_RANGE.contains(&u64::from(addr));
    if in_dram(program.base) || data.iter().any(|(addr, _)| in_dram(*addr)) {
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
    for (addr, image) in data {
        let start = Instant::now();
        fel.write(*addr, image)
            .map_err(|e| format!("writing data at {addr:#x}: {e}"))?;
        eprintln!(
            "sunxi-run: wrote {} bytes of data at {addr:#x} in {:.2} s",
            image.len() - 4,
            start.elapsed().as_secs_f64()
        );
    }
    let start = Instant::now();
    fel.write(program.base, &program.image)
        .map_err(|e| format!("writing the program: {e}"))?;
    // Read it back: a cheap check that FEL wrote where the program expects.
    // In pieces: one read of a 250 KiB program failed on the board with a
    // USB receive error.
    for (i, chunk) in program.image.chunks(READBACK_CHUNK).enumerate() {
        let offset = u32::try_from(i * READBACK_CHUNK).map_err(|_| "program too large")?;
        if fel.read(program.base + offset, chunk.len())? != chunk {
            return Err("the program read back from memory differs from what was written".into());
        }
    }
    eprintln!(
        "sunxi-run: loaded {} bytes at {:#x} in {:.2} s; starting at {:#x}",
        program.image.len(),
        program.base,
        start.elapsed().as_secs_f64(),
        program.entry
    );
    if let Some(log) = program.log {
        // So the console shows nothing until this program sets it up.
        fel.write(log, &[0; LOG_HEADER as usize])?;
    }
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

/// Where the console's bytes come from.
enum Console {
    Serial(Box<dyn serialport::SerialPort>),
    /// The memory console, read over FEL; `seen` counts the bytes shown.
    Memory {
        fel: fel::Fel,
        addr: u32,
        seen: u32,
    },
}

impl Console {
    /// Returns the bytes that arrived since the last call, waiting a little
    /// if none did.
    fn read(&mut self) -> Result<Vec<u8>> {
        match self {
            Console::Serial(port) => {
                let mut buf = [0u8; 256];
                let n = port.read(&mut buf).unwrap_or(0);
                Ok(buf[..n].to_vec())
            }
            Console::Memory { fel, addr, seen } => {
                let header = fel.read(*addr, LOG_HEADER as usize)?;
                let word = |i: usize| {
                    u32::from_le_bytes(header[4 * i..4 * i + 4].try_into().expect("4 bytes"))
                };
                let (size, head) = (word(1), word(2));
                if word(0) != LOG_MAGIC || size == 0 || head == *seen {
                    std::thread::sleep(Duration::from_millis(50));
                    return Ok(Vec::new());
                }
                let mut out = Vec::new();
                let behind = head.wrapping_sub(*seen);
                if behind > size {
                    out.extend(format!("[sunxi-run: lost {} bytes]\n", behind - size).bytes());
                    *seen = head.wrapping_sub(size);
                }
                // Up to two reads: to the end of the ring, then from its start.
                while *seen != head {
                    let at = *seen % size;
                    let len = head.wrapping_sub(*seen).min(size - at);
                    out.extend(fel.read(*addr + LOG_HEADER + at, len as usize)?);
                    *seen = seen.wrapping_add(len);
                }
                Ok(out)
            }
        }
    }
}

/// Prints console lines; returns whether a line matched `until` before
/// `timeout` passed or a line matched `fail`.
fn console(
    source: &mut Console,
    until: &[String],
    fail: &[String],
    timeout: Duration,
) -> Result<bool> {
    let start = Instant::now();
    let mut line = Vec::new();
    while until.is_empty() || start.elapsed() < timeout {
        for b in source.read()? {
            match b {
                b'\n' => {
                    let text = String::from_utf8_lossy(&line);
                    println!("[{:8.3}] {text}", start.elapsed().as_secs_f64());
                    if fail.iter().any(|f| text.contains(f.as_str())) {
                        return Ok(false);
                    }
                    if until.iter().any(|u| text.contains(u.as_str())) {
                        return Ok(true);
                    }
                    line.clear();
                }
                b'\r' => {}
                _ => line.push(b),
            }
        }
    }
    Ok(false)
}

/// Writes the file `--image`, `--update` or `--slot` asks for, if any: these
/// touch no board.
fn write_file(args: &Args, program: &Program) -> Result<bool> {
    if let (Some(path), Some(selector)) = (&args.image, &args.selector) {
        flash_image(program, &args.data, selector, path)?;
        return Ok(true);
    }
    if let Some(path) = &args.update {
        write_update(&args.elf, program, &args.data, path)?;
        return Ok(true);
    }
    if let Some(path) = &args.slot {
        let slot = slot_image(program, &args.data)?;
        std::fs::write(path, &slot).map_err(|e| format!("{path}: {e}"))?;
        eprintln!(
            "sunxi-run: wrote {path}: {} bytes, {} files",
            slot.len(),
            args.data.len()
        );
        return Ok(true);
    }
    Ok(false)
}

fn run() -> Result<bool> {
    let args = parse_args()?;
    let program = load_elf(&args.elf)?;
    if write_file(&args, &program)? {
        return Ok(true);
    }
    let data = args
        .data
        .iter()
        .map(|(addr, path)| Ok((*addr, data_image(path)?)))
        .collect::<Result<Vec<_>>>()?;
    let core = match (args.core, program.log) {
        (Some(0), Some(_)) => {
            return Err("a program with a memory console needs --core 1 to 3, \
                        so that FEL can read it"
                .into());
        }
        (Some(core), _) => core,
        (None, Some(_)) => 1,
        (None, None) => 0,
    };
    // The serial console: needed to show a program without a memory
    // console, and otherwise only to ask a running program to reset.
    let port = match pick_port(args.port) {
        Ok(name) => {
            // Open it first, so nothing the program prints is lost.
            let port = serialport::new(&name, BAUD)
                .timeout(Duration::from_millis(50))
                .open()
                .map_err(|e| format!("{name}: {e}"));
            match (port, program.log) {
                (Ok(port), _) => Some((name, port)),
                (Err(e), None) => return Err(e),
                (Err(_), Some(_)) => None,
            }
        }
        Err(e) if program.log.is_none() => return Err(e),
        Err(_) => None,
    };
    match &port {
        Some((name, _)) => eprintln!("sunxi-run: {} on {name}", args.elf),
        None => eprintln!("sunxi-run: {}", args.elf),
    }
    let mut port = port.map(|(_, port)| port);
    reach_fel(port.as_mut())?;
    if let Some(port) = &mut port {
        port.clear(serialport::ClearBuffer::Input)
            .map_err(|e| e.to_string())?;
    }
    let mut fel = fel::Fel::open()?;
    // A program from an earlier run may still be running on another core,
    // alongside FEL; the board has to be reset to stop it.
    for other in 1..=3 {
        if fel.core_running(other)? {
            eprintln!("sunxi-run: core {other} is running a program; resetting the board");
            fel.reset_board()?;
            drop(fel);
            // Give the watchdog time to fire before looking for FEL again.
            std::thread::sleep(Duration::from_millis(700));
            if !wait_for_fel(FEL_WAIT) {
                return Err("no FEL device after resetting the board".into());
            }
            fel = fel::Fel::open()?;
            break;
        }
    }
    if let Err(e) = load(&mut fel, &program, &data, core) {
        // What reached the console says how far the load got: U-Boot's SPL
        // reports each step there.
        if let Some(port) = port {
            eprintln!("sunxi-run: console output since the load began:");
            console(
                &mut Console::Serial(port),
                &["\u{0}".to_owned()],
                &[],
                Duration::from_secs(1),
            )?;
        }
        return Err(e);
    }
    let mut source = match (program.log, port) {
        (Some(addr), _) => Console::Memory { fel, addr, seen: 0 },
        (None, Some(port)) => Console::Serial(port),
        (None, None) => unreachable!("a program without a memory console needs the port"),
    };
    if !console(&mut source, &args.until, &args.fail, args.timeout)? {
        return Ok(false);
    }
    if args.read.is_empty() {
        return Ok(true);
    }
    let Console::Memory { fel, .. } = &mut source else {
        return Err("--read needs FEL: run the program on core 1 to 3".into());
    };
    for (addr, len, path) in &args.read {
        save(fel, *addr, *len, path)?;
    }
    Ok(true)
}

/// Writes `len` bytes of memory at `addr` to `path`, read in pieces.
fn save(fel: &mut fel::Fel, addr: u32, len: u32, path: &str) -> Result<()> {
    let start = Instant::now();
    let mut bytes = Vec::with_capacity(len as usize);
    let chunk = u32::try_from(READBACK_CHUNK).expect("64 KiB");
    let mut at = 0;
    while at < len {
        let n = chunk.min(len - at);
        bytes.extend(
            fel.read(addr + at, n as usize)
                .map_err(|e| format!("reading {:#x}: {e}", addr + at))?,
        );
        at += n;
    }
    std::fs::write(path, &bytes).map_err(|e| format!("{path}: {e}"))?;
    eprintln!(
        "sunxi-run: saved {len:#x} bytes from {addr:#x} to {path} in {:.1} s",
        start.elapsed().as_secs_f64()
    );
    Ok(())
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

#[cfg(test)]
mod tests {
    use super::crc32;

    #[test]
    fn crc32_check_value() {
        // The standard check value for CRC-32/ISO-HDLC.
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }
}
