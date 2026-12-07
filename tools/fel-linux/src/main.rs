//! Builds what it takes to boot Linux on the Orange Pi Zero 2W over FEL,
//! from an Armbian image, without an SD card:
//!
//! ```text
//! fel-linux <Armbian_...img.xz | .img> <out-dir>
//! ```
//!
//! It writes three files to `<out-dir>`: the image's kernel, gzipped
//! (`Image.gz`), the board's device tree (`board.dtb`) and an initramfs
//! (`initramfs.cpio.gz`) holding the whole root filesystem the reference
//! needs: a shell and the usual tools, Wi-Fi and Bluetooth tools, the
//! UWE5622's kernel modules and firmware. `/init` loads the UWE5622 drivers,
//! prints `FEL-LINUX ready` and runs a root shell on the serial console.
//!
//! The ext4 root partition is read in place, with no mount: an `.xz` image
//! is first decompressed next to the output, once. Binaries bring along the
//! shared libraries they name (`DT_NEEDED`), modules the modules they
//! depend on (`modules.dep`).
//!
//! `scripts/fel-linux.ps1` builds U-Boot and TF-A to go with these and
//! boots them with `sunxi-run`.

use ext4_view::{Ext4, Ext4Read};
use std::{
    collections::{BTreeMap, BTreeSet},
    env,
    error::Error,
    fs::{self, File},
    io::{self, BufReader, BufWriter, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    process::ExitCode,
};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

/// Programs the initramfs carries, looked up in `/usr/bin` and `/usr/sbin`.
const BINARIES: &[&str] = &[
    // Shell and everyday tools.
    "bash",
    "dash",
    "sh",
    "ls",
    "cat",
    "cp",
    "mv",
    "rm",
    "mkdir",
    "rmdir",
    "ln",
    "ps",
    "grep",
    "sed",
    "mawk",
    "awk",
    "head",
    "tail",
    "sleep",
    "mount",
    "umount",
    "dmesg",
    "cut",
    "tr",
    "wc",
    "find",
    "xargs",
    "env",
    "uname",
    "date",
    "free",
    "stty",
    "setsid",
    "chroot",
    "dd",
    "hexdump",
    "od",
    "md5sum",
    "sha256sum",
    "tee",
    "kill",
    "true",
    "false",
    "test",
    "which",
    "timeout",
    "sort",
    "uniq",
    "stat",
    "touch",
    "chmod",
    "readlink",
    "realpath",
    "basename",
    "dirname",
    "printf",
    "echo",
    "less",
    "pidof",
    "pgrep",
    "top",
    "cmp",
    "diff",
    "hostname",
    "sync",
    // Modules.
    "kmod",
    "modprobe",
    "insmod",
    "lsmod",
    "rmmod",
    "modinfo",
    // Networking and Wi-Fi.
    "ip",
    "iw",
    "ping",
    "ss",
    "ethtool",
    "wpa_supplicant",
    "wpa_cli",
    "rfkill",
    // Bluetooth.
    "hciattach",
    "hciattach_opi",
    "hciconfig",
    "hcitool",
    "btmgmt",
    "btmon",
];

/// Modules the initramfs carries, with what they depend on.
const MODULES: &[&str] = &[
    "sunxi_addr",
    "uwe5622_bsp_sdio",
    "sprdwl_ng",
    "sprdbt_tty",
    "hci_uart",
    "cfg80211",
    "rfkill",
    "bluetooth",
    "rfcomm",
    "bnep",
];

/// Other files and directories, as found in the image.
const EXTRA: &[&str] = &[
    "/usr/lib/firmware/uwe5622",
    // The Wi-Fi driver reads its settings from here, not from uwe5622/, and
    // stops the chip without them.
    "/usr/lib/firmware/wifi_2355b001_1ant.ini",
    "/usr/lib/firmware/regulatory.db",
    "/usr/lib/firmware/regulatory.db.p7s",
    "/etc/wpa_supplicant",
    "/etc/modprobe.d",
    "/etc/nsswitch.conf",
    "/etc/passwd",
    "/etc/group",
    "/etc/ld.so.conf",
    "/etc/ld.so.cache",
];

/// The board's device tree, under `/boot/dtb-<kernel>/`.
const DTB: &str = "allwinner/sun50i-h618-orangepi-zero2w.dtb";

const INIT: &str = r#"#!/bin/sh
mount -t proc proc /proc
mount -t sysfs sys /sys
mount -t devtmpfs dev /dev
mkdir -p /dev/pts && mount -t devpts devpts /dev/pts
mount -t tmpfs tmp /tmp
mount -t tmpfs run /run
hostname fel-linux
export PATH=/usr/sbin:/usr/bin HOME=/root TERM=vt100
modprobe sunxi_addr
modprobe sprdwl_ng
modprobe sprdbt_tty
echo "FEL-LINUX ready: $(uname -r), CPUs $(cat /sys/devices/system/cpu/online)"
while true; do
  setsid -c bash -l <>/dev/ttyS0 >&0 2>&1
done
"#;

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("fel-linux: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<()> {
    let args: Vec<String> = env::args().skip(1).collect();
    let [image, out] = args.as_slice() else {
        return Err("usage: fel-linux <Armbian image .img.xz or .img> <out-dir>".into());
    };
    let out = Path::new(out);
    fs::create_dir_all(out)?;
    let raw = raw_image(Path::new(image), out)?;
    let offset = root_partition(&raw)?;
    let fs = Ext4::load(Box::new(Partition {
        file: File::open(&raw)?,
        offset,
    }))?;
    let rootfs = RootFs::new(&fs);

    let kver = kernel_version(&fs)?;
    println!("kernel {kver}");
    gzip_to(
        &fs.read(format!("/boot/vmlinuz-{kver}").as_str())?,
        &out.join("Image.gz"),
    )?;
    fs::write(
        out.join("board.dtb"),
        fs.read(format!("/boot/dtb-{kver}/{DTB}").as_str())?,
    )?;

    let mut set = Selection::new(&rootfs);
    for b in BINARIES {
        match ["/usr/bin", "/usr/sbin"]
            .iter()
            .map(|d| format!("{d}/{b}"))
            .find(|p| rootfs.exists(p))
        {
            Some(p) => set.add_elf(&p)?,
            None => println!("warning: no program {b}"),
        }
    }
    let modules = set.add_modules(&kver)?;
    for e in EXTRA {
        if rootfs.exists(e) {
            set.add(e)?;
        } else {
            println!("warning: no {e}");
        }
    }
    let (files, bytes) = set.write_cpio(&out.join("initramfs.cpio.gz"))?;
    println!(
        "initramfs: {files} entries, {:.1} MB of files, {modules} modules",
        mb(bytes)
    );
    for f in ["Image.gz", "board.dtb", "initramfs.cpio.gz"] {
        println!("{}: {:.1} MB", f, mb(fs::metadata(out.join(f))?.len()));
    }
    Ok(())
}

#[allow(clippy::cast_precision_loss, reason = "a size for people to read")]
fn mb(n: u64) -> f64 {
    n as f64 / 1e6
}

/// The image decompressed: `.img` files as they are, `.img.xz` decompressed
/// into `out` once.
fn raw_image(image: &Path, out: &Path) -> Result<PathBuf> {
    let name = image.file_name().ok_or("bad image path")?.to_string_lossy();
    let Some(stem) = name.strip_suffix(".xz") else {
        return Ok(image.to_owned());
    };
    let raw = out.join(stem);
    if raw.exists() {
        return Ok(raw);
    }
    println!("decompressing {name}");
    let part = raw.with_extension("part");
    let mut reader = lzma_rust2::XzReader::new(BufReader::new(File::open(image)?), true);
    let mut writer = BufWriter::new(File::create(&part)?);
    io::copy(&mut reader, &mut writer)?;
    writer.flush()?;
    drop(writer);
    fs::rename(&part, &raw)?;
    Ok(raw)
}

/// The byte offset of the first Linux partition in the image's MBR.
fn root_partition(raw: &Path) -> Result<u64> {
    let mut mbr = [0u8; 512];
    File::open(raw)?.read_exact(&mut mbr)?;
    if mbr[510..] != [0x55, 0xAA] {
        return Err(format!("{}: no MBR", raw.display()).into());
    }
    (0..4)
        .map(|i| &mbr[446 + 16 * i..462 + 16 * i])
        .find(|e| e[4] == 0x83)
        .map(|e| u64::from(u32::from_le_bytes([e[8], e[9], e[10], e[11]])) * 512)
        .ok_or_else(|| format!("{}: no Linux partition", raw.display()).into())
}

/// A partition of the image file, as ext4-view reads it.
struct Partition {
    file: File,
    offset: u64,
}

impl Ext4Read for Partition {
    fn read(
        &mut self,
        start_byte: u64,
        dst: &mut [u8],
    ) -> std::result::Result<(), Box<dyn Error + Send + Sync + 'static>> {
        self.file.seek(SeekFrom::Start(self.offset + start_byte))?;
        self.file.read_exact(dst)?;
        Ok(())
    }
}

/// The version of the one kernel in `/boot`, from `vmlinuz-<version>`.
fn kernel_version(fs: &Ext4) -> Result<String> {
    let mut found = Vec::new();
    for entry in fs.read_dir("/boot")? {
        let name = entry?.file_name().as_str()?.to_owned();
        if let Some(v) = name.strip_prefix("vmlinuz-") {
            found.push(v.to_owned());
        }
    }
    match found.as_slice() {
        [one] => Ok(one.clone()),
        _ => Err(format!("expected one /boot/vmlinuz-*, found {found:?}").into()),
    }
}

fn gzip_to(data: &[u8], path: &Path) -> Result<()> {
    let mut gz = flate2::write::GzEncoder::new(
        BufWriter::new(File::create(path)?),
        flate2::Compression::best(),
    );
    gz.write_all(data)?;
    gz.finish()?.flush()?;
    Ok(())
}

/// What the image's root filesystem holds at a path, without following a
/// final symlink.
#[derive(Clone)]
enum Node {
    Dir,
    File(u16),
    Link(String),
}

/// The root filesystem, with lookups that do not follow symlinks.
struct RootFs<'a> {
    fs: &'a Ext4,
}

impl<'a> RootFs<'a> {
    fn new(fs: &'a Ext4) -> Self {
        Self { fs }
    }

    fn node(&self, path: &str) -> Option<Node> {
        let m = self.fs.symlink_metadata(path).ok()?;
        Some(if m.is_symlink() {
            let target = self.fs.read_link(path).ok()?;
            Node::Link(target.to_str().ok()?.to_owned())
        } else if m.is_dir() {
            Node::Dir
        } else {
            Node::File(m.mode() & 0o7777)
        })
    }

    fn exists(&self, path: &str) -> bool {
        self.node(path).is_some()
    }

    /// Resolves every symlink along `path`, adding each to `links`.
    fn resolve(
        &self,
        path: &str,
        links: &mut BTreeMap<String, String>,
        depth: u32,
    ) -> Result<String> {
        if depth > 40 {
            return Err(format!("{path}: too many symlinks").into());
        }
        let parts: Vec<&str> = path
            .split('/')
            .filter(|p| !p.is_empty() && *p != ".")
            .collect();
        let mut cur = String::new();
        for (i, part) in parts.iter().enumerate() {
            if *part == ".." {
                cur.truncate(cur.rfind('/').unwrap_or(0));
                continue;
            }
            let next = format!("{cur}/{part}");
            if let Some(Node::Link(target)) = self.node(&next) {
                links.insert(next, target.clone());
                let base = if target.starts_with('/') {
                    target
                } else {
                    format!("{cur}/{target}")
                };
                let rest = parts[i + 1..].join("/");
                let joined = if rest.is_empty() {
                    base
                } else {
                    format!("{base}/{rest}")
                };
                return self.resolve(&joined, links, depth + 1);
            }
            cur = next;
        }
        Ok(if cur.is_empty() { "/".into() } else { cur })
    }
}

/// The files chosen for the initramfs.
struct Selection<'a> {
    root: &'a RootFs<'a>,
    /// Regular files and directories, by resolved path.
    nodes: BTreeMap<String, Node>,
    /// Symlinks met on the way, with their targets as stored.
    links: BTreeMap<String, String>,
}

impl<'a> Selection<'a> {
    fn new(root: &'a RootFs<'a>) -> Self {
        let mut links = BTreeMap::new();
        // The usr merge: /bin, /sbin and /lib point into /usr.
        for top in ["/bin", "/sbin", "/lib"] {
            if let Some(Node::Link(t)) = root.node(top) {
                links.insert(top.to_owned(), t);
            }
        }
        Self {
            root,
            nodes: BTreeMap::new(),
            links,
        }
    }

    /// Adds `path`, the links on the way to it and, for a directory,
    /// everything in it. Returns the resolved path.
    fn add(&mut self, path: &str) -> Result<String> {
        let real = self.root.resolve(path, &mut self.links, 0)?;
        let node = self
            .root
            .node(&real)
            .ok_or_else(|| format!("{path}: missing in the image"))?;
        if matches!(node, Node::Dir) && !self.nodes.contains_key(&real) {
            self.nodes.insert(real.clone(), Node::Dir);
            let entries: Vec<String> = self
                .root
                .fs
                .read_dir(real.as_str())?
                .filter_map(std::result::Result::ok)
                .filter_map(|e| e.file_name().as_str().ok().map(String::from))
                .filter(|n| n != "." && n != "..")
                .collect();
            for name in entries {
                self.add(&format!("{real}/{name}"))?;
            }
        } else {
            self.nodes.insert(real.clone(), node);
        }
        Ok(real)
    }

    /// Adds a program with its interpreter and every shared library it
    /// needs, transitively.
    fn add_elf(&mut self, path: &str) -> Result<()> {
        let mut todo = vec![path.to_owned()];
        let mut seen = BTreeSet::new();
        while let Some(p) = todo.pop() {
            let real = self.add(&p)?;
            if !seen.insert(real.clone()) {
                continue;
            }
            let data = self.root.fs.read(real.as_str())?;
            let Some((interp, needed)) = elf_deps(&data) else {
                continue;
            };
            todo.extend(interp);
            for lib in needed {
                match ["/usr/lib/aarch64-linux-gnu", "/usr/lib"]
                    .iter()
                    .map(|d| format!("{d}/{lib}"))
                    .find(|p| self.root.exists(p))
                {
                    Some(p) => todo.push(p),
                    None => println!("warning: {lib}, which {path} needs, is not in the image"),
                }
            }
        }
        Ok(())
    }

    /// Adds `MODULES`, what they depend on, and the module indexes. Returns
    /// how many modules.
    fn add_modules(&mut self, kver: &str) -> Result<usize> {
        let dir = format!("/usr/lib/modules/{kver}");
        let dep = self
            .root
            .fs
            .read_to_string(format!("{dir}/modules.dep").as_str())?;
        let deps: BTreeMap<&str, Vec<&str>> = dep
            .lines()
            .filter_map(|l| l.split_once(':'))
            .map(|(m, rest)| (m, rest.split_whitespace().collect()))
            .collect();
        let by_name: BTreeMap<String, &str> = deps
            .keys()
            .map(|m| {
                let base = m.rsplit('/').next().unwrap_or(m);
                (
                    base.split(".ko").next().unwrap_or(base).replace('-', "_"),
                    *m,
                )
            })
            .collect();
        let mut todo = Vec::new();
        for m in MODULES {
            match by_name.get(*m) {
                Some(p) => todo.push(*p),
                None => println!("warning: no module {m} (built into the kernel?)"),
            }
        }
        let mut chosen = BTreeSet::new();
        while let Some(m) = todo.pop() {
            if chosen.insert(m) {
                todo.extend(deps.get(m).into_iter().flatten());
            }
        }
        for m in &chosen {
            self.add(&format!("{dir}/{m}"))?;
        }
        for entry in self.root.fs.read_dir(dir.as_str())? {
            let name = entry?.file_name().as_str()?.to_owned();
            if name.starts_with("modules.") {
                self.add(&format!("{dir}/{name}"))?;
            }
        }
        Ok(chosen.len())
    }

    /// Writes the selection as a gzipped newc cpio archive, with `/init`
    /// and the mount points. Returns the entry count and the bytes of file
    /// data.
    fn write_cpio(&self, path: &Path) -> Result<(usize, u64)> {
        let mut dirs: BTreeSet<String> = ["dev", "proc", "sys", "tmp", "run", "root", "etc"]
            .iter()
            .map(|d| (*d).to_owned())
            .collect();
        for p in self.nodes.keys().chain(self.links.keys()) {
            let mut d = p.trim_start_matches('/');
            while let Some(i) = d.rfind('/') {
                d = &d[..i];
                dirs.insert(d.to_owned());
            }
        }
        for (p, n) in &self.nodes {
            if matches!(n, Node::Dir) {
                dirs.insert(p.trim_start_matches('/').to_owned());
            }
        }
        for l in self.links.keys() {
            dirs.remove(l.trim_start_matches('/'));
        }

        let mut cpio = Cpio::new(path)?;
        for d in &dirs {
            cpio.entry(d, 0o040_755, &[], (0, 0))?;
        }
        // The kernel opens it for init's output before devtmpfs is mounted.
        cpio.entry("dev/console", 0o020_600, &[], (5, 1))?;
        for (l, target) in &self.links {
            cpio.entry(
                l.trim_start_matches('/'),
                0o120_777,
                target.as_bytes(),
                (0, 0),
            )?;
        }
        let mut bytes = 0;
        for (p, n) in &self.nodes {
            if let Node::File(mode) = n {
                let data = self.root.fs.read(p.as_str())?;
                bytes += data.len() as u64;
                cpio.entry(
                    p.trim_start_matches('/'),
                    0o100_000 | u32::from(*mode),
                    &data,
                    (0, 0),
                )?;
            }
        }
        cpio.entry("init", 0o100_755, INIT.as_bytes(), (0, 0))?;
        cpio.entry("etc/hostname", 0o100_644, b"fel-linux\n", (0, 0))?;
        let count = cpio.count;
        cpio.finish()?;
        Ok((count, bytes))
    }
}

/// The interpreter and the `DT_NEEDED` names of a 64-bit little-endian ELF,
/// or `None` for anything else (scripts, say).
fn elf_deps(data: &[u8]) -> Option<(Option<String>, Vec<String>)> {
    let u16_at = |o: usize| Some(u16::from_le_bytes(data.get(o..o + 2)?.try_into().ok()?));
    let u32_at = |o: usize| Some(u32::from_le_bytes(data.get(o..o + 4)?.try_into().ok()?));
    let u64_at = |o: usize| Some(u64::from_le_bytes(data.get(o..o + 8)?.try_into().ok()?));
    let usize_at = |o: usize| usize::try_from(u64_at(o)?).ok();
    if data.get(..5)? != b"\x7fELF\x02" || data.get(5)? != &1 {
        return None;
    }
    let phoff = usize_at(0x20)?;
    let phentsize = usize::from(u16_at(0x36)?);
    let phnum = usize::from(u16_at(0x38)?);
    let mut loads = Vec::new();
    let (mut dynamic, mut interp) = (None, None);
    for i in 0..phnum {
        let o = phoff + i * phentsize;
        let (off, vaddr, filesz) = (u64_at(o + 8)?, u64_at(o + 16)?, u64_at(o + 32)?);
        match u32_at(o)? {
            1 => loads.push((vaddr, off, filesz)),
            2 => dynamic = Some((usize::try_from(off).ok()?, usize::try_from(filesz).ok()?)),
            3 => {
                let s =
                    data.get(usize::try_from(off).ok()?..usize::try_from(off + filesz).ok()?)?;
                interp = Some(String::from_utf8_lossy(s).trim_end_matches('\0').to_owned());
            }
            _ => {}
        }
    }
    let Some((dyn_off, dyn_len)) = dynamic else {
        return Some((interp, Vec::new()));
    };
    let to_offset = |v: u64| {
        loads
            .iter()
            .find(|(vaddr, _, size)| (*vaddr..vaddr + size).contains(&v))
            .and_then(|(vaddr, off, _)| usize::try_from(v - vaddr + off).ok())
    };
    let (mut needed, mut strtab) = (Vec::new(), None);
    for i in 0..dyn_len / 16 {
        let (tag, val) = (u64_at(dyn_off + i * 16)?, u64_at(dyn_off + i * 16 + 8)?);
        match tag {
            0 => break,
            1 => needed.push(val),
            5 => strtab = to_offset(val),
            _ => {}
        }
    }
    let strtab = strtab?;
    let names = needed
        .into_iter()
        .filter_map(|n| {
            let start = strtab + usize::try_from(n).ok()?;
            let len = data.get(start..)?.iter().position(|b| *b == 0)?;
            Some(String::from_utf8_lossy(&data[start..start + len]).into_owned())
        })
        .collect();
    Some((interp, names))
}

/// A newc cpio archive, gzipped as it is written.
struct Cpio {
    out: flate2::write::GzEncoder<BufWriter<File>>,
    pos: usize,
    ino: u32,
    count: usize,
}

impl Cpio {
    fn new(path: &Path) -> Result<Self> {
        Ok(Self {
            out: flate2::write::GzEncoder::new(
                BufWriter::new(File::create(path)?),
                flate2::Compression::best(),
            ),
            pos: 0,
            ino: 1000,
            count: 0,
        })
    }

    fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.out.write_all(bytes)?;
        self.pos += bytes.len();
        Ok(())
    }

    fn pad(&mut self) -> io::Result<()> {
        let n = (4 - self.pos % 4) % 4;
        self.write(&[0; 3][..n])
    }

    fn entry(&mut self, name: &str, mode: u32, data: &[u8], rdev: (u32, u32)) -> Result<()> {
        self.ino += 1;
        self.count += 1;
        let name_len = u32::try_from(name.len() + 1)?;
        let fields = [
            self.ino,
            mode,
            0,
            0,
            1,
            0,
            u32::try_from(data.len())?,
            0,
            0,
            rdev.0,
            rdev.1,
            name_len,
            0,
        ];
        let header: String = std::iter::once("070701".to_owned())
            .chain(fields.iter().map(|f| format!("{f:08X}")))
            .collect();
        self.write(header.as_bytes())?;
        self.write(name.as_bytes())?;
        self.write(&[0])?;
        self.pad()?;
        self.write(data)?;
        self.pad()?;
        Ok(())
    }

    fn finish(mut self) -> Result<()> {
        self.entry("TRAILER!!!", 0, &[], (0, 0))?;
        self.out.finish()?.flush()?;
        Ok(())
    }
}
