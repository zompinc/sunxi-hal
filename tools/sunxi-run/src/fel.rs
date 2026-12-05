//! The Allwinner boot ROM's FEL protocol over USB, as far as `sunxi-run` needs
//! it: identify the SoC, write memory, run code, and start a program in
//! `AArch64`. Follows sunxi-tools' `fel_lib.c` and `fel.c`.
//!
//! Every FEL request is wrapped in a USB request: a 32-byte `AWUC` header on
//! the bulk OUT endpoint, then the data in the direction the header names,
//! then a 13-byte `AWUS` status from the device. A FEL request is a 16-byte
//! command sent that way, its payload (if any), and an 8-byte FEL status read
//! that way.

use std::time::Duration;

use nusb::{
    MaybeFuture,
    transfer::{Buffer, Bulk, In, Out},
};

/// The boot ROM's FEL device.
pub const VID: u16 = 0x1F3A;
/// See [`VID`].
pub const PID: u16 = 0xEFE8;

/// The H616 and H618 report this SoC id.
pub const SOC_H616: u16 = 0x1823;

/// Where the boot ROM lets small helper code run: the first 4 KiB of the
/// buffer FEL itself uses, as sunxi-tools does.
const SCRATCH: u32 = 0x21000;

/// Where the boot ROM runs an SPL from: the start of SRAM A1.
const SPL_ADDR: u32 = 0x20000;
/// FEL's own 4 KiB at [`SCRATCH`] sits inside an SPL, so that part of the SPL
/// is written to this spare buffer instead, and swapped in only while the
/// SPL runs (sunxi-tools' H616 `swap_buffers`).
const SWAP_BUF: u32 = 0x52A00;
const SWAP_SIZE: u32 = 0x1000;
/// Where the code that calls the SPL goes, just above [`SWAP_BUF`].
/// What replaces "eGON.BT0" in an SPL started over FEL, as sunxi-tools does.
const SPL_FEL_MAGIC: &[u8; 8] = b"eGON.FEL";
const THUNK_ADDR: u32 = 0x53A00;
/// An SPL must end below [`SWAP_BUF`].
const SPL_MAX: usize = (SWAP_BUF - SPL_ADDR) as usize;
/// The register that holds the reset vector (RVBAR) for core 0, and its
/// address on the second H616 die variant.
const RVBAR: u32 = 0x0901_0040;
const RVBAR_ALT: u32 = 0x0810_0040;
/// The SoC version register: a nonzero low byte means the second die variant.
const VER_REG: u32 = 0x0300_0024;

// CPU power and reset registers for cluster 0, from TF-A's
// sunxi_cpucfg_ncat.h. Die variant 0 uses the CPUCFG and R_CPUCFG blocks;
// variant 2 moves the per-core controls and reset vectors around.
const CPUCFG_RST_CTRL: u32 = 0x0901_0000;
const CPUCFG_CLS_CTRL0: u32 = 0x0901_0010;
const CPUCFG_RVBAR_LO: u32 = 0x0901_0040;
const C0_CPU_CTRL: u32 = 0x0901_0060;
const CPUCFG_DBG_REG0: u32 = 0x0901_00C0;
const CPUSUBSYS_CPU_CTRL: u32 = 0x0810_0020;
const CPUSUBSYS_RVBAR_LO: u32 = 0x0810_0040;
const R_CPUCFG_POWERON_RST: u32 = 0x0700_0440;
const R_CPUCFG_POWEROFF_GATING: u32 = 0x0700_0444;
const R_CPUCFG_POWER_CLAMP: u32 = 0x0700_0450;
const R_CPUCFG_CPU_UNK: u32 = 0x0700_0470;

/// The watchdog's control, configuration and mode registers (`sunxi_hal::watchdog`).
const WDOG_CTRL: u32 = 0x0300_90B0;
const WDOG_CFG: u32 = 0x0300_90B4;
const WDOG_MODE: u32 = 0x0300_90B8;

const USB_TIMEOUT: Duration = Duration::from_secs(10);

const AW_USB_READ: u16 = 0x11;
const AW_USB_WRITE: u16 = 0x12;
const FEL_VERSION: u32 = 0x001;
const FEL_WRITE: u32 = 0x101;
const FEL_EXEC: u32 = 0x102;
const FEL_READ: u32 = 0x103;

type Result<T> = std::result::Result<T, String>;

/// An open FEL device.
pub struct Fel {
    out: nusb::Endpoint<Bulk, Out>,
    inp: nusb::Endpoint<Bulk, In>,
}

/// Whether a FEL device is on the bus and answering. Being listed is not
/// enough: Windows keeps listing the device after the boot ROM has handed
/// the core to a program, and every transfer to it then fails.
pub fn present() -> bool {
    Fel::open().and_then(|mut fel| fel.soc_id()).is_ok()
}

impl Fel {
    /// Opens the first FEL device.
    pub fn open() -> Result<Self> {
        let info = nusb::list_devices()
            .wait()
            .map_err(|e| format!("listing USB devices: {e}"))?
            .find(|d| d.vendor_id() == VID && d.product_id() == PID)
            .ok_or("no FEL device (1f3a:efe8) on USB")?;
        let device = info.open().wait().map_err(|e| {
            format!(
                "opening the FEL device: {e} (on Windows it needs the WinUSB driver: \
                 bind it once with Zadig)"
            )
        })?;
        let interface = device
            .claim_interface(0)
            .wait()
            .map_err(|e| format!("claiming the FEL interface: {e}"))?;
        let (mut ep_in, mut ep_out) = (None, None);
        if let Some(desc) = interface.descriptor() {
            for ep in desc.endpoints() {
                if ep.transfer_type() != nusb::descriptors::TransferType::Bulk {
                    continue;
                }
                if ep.address() & 0x80 != 0 {
                    ep_in.get_or_insert(ep.address());
                } else {
                    ep_out.get_or_insert(ep.address());
                }
            }
        }
        let (Some(ep_in), Some(ep_out)) = (ep_in, ep_out) else {
            return Err("the FEL interface has no bulk endpoints".into());
        };
        let open_err = |e: nusb::Error| format!("opening a FEL endpoint: {e}");
        Ok(Self {
            out: interface.endpoint::<Bulk, Out>(ep_out).map_err(open_err)?,
            inp: interface.endpoint::<Bulk, In>(ep_in).map_err(open_err)?,
        })
    }

    fn bulk_send(&mut self, data: &[u8]) -> Result<()> {
        // 512 KiB at a time, as sunxi-tools does, so one transfer finishes
        // well within the timeout even at the boot ROM's slowest.
        for chunk in data.chunks(512 * 1024) {
            let completion = self
                .out
                .transfer_blocking(Buffer::from(chunk.to_vec()), USB_TIMEOUT);
            completion.status.map_err(|e| format!("USB send: {e}"))?;
        }
        Ok(())
    }

    fn bulk_recv(&mut self, len: usize) -> Result<Vec<u8>> {
        let mps = self.inp.max_packet_size();
        let mut data = Vec::with_capacity(len);
        while data.len() < len {
            // IN transfers must ask for whole packets; the device ends each
            // with a short packet.
            let want = (len - data.len()).div_ceil(mps) * mps;
            let completion = self.inp.transfer_blocking(Buffer::new(want), USB_TIMEOUT);
            completion.status.map_err(|e| format!("USB receive: {e}"))?;
            data.extend_from_slice(&completion.buffer[..completion.actual_len]);
        }
        data.truncate(len);
        Ok(data)
    }

    fn usb_request(&mut self, kind: u16, len: usize) -> Result<()> {
        let len = u32::try_from(len).map_err(|_| "transfer too large")?;
        let mut req = Vec::with_capacity(32);
        req.extend_from_slice(b"AWUC\0\0\0\0");
        req.extend_from_slice(&len.to_le_bytes());
        req.extend_from_slice(&0x0C00_0000u32.to_le_bytes());
        req.extend_from_slice(&kind.to_le_bytes());
        req.extend_from_slice(&len.to_le_bytes());
        req.resize(32, 0);
        self.bulk_send(&req)
    }

    fn usb_status(&mut self) -> Result<()> {
        let status = self.bulk_recv(13)?;
        if status.starts_with(b"AWUS") {
            Ok(())
        } else {
            Err(format!("bad USB status from the boot ROM: {status:02x?}"))
        }
    }

    fn usb_write(&mut self, data: &[u8]) -> Result<()> {
        self.usb_request(AW_USB_WRITE, data.len())?;
        self.bulk_send(data)?;
        self.usb_status()
    }

    fn usb_read(&mut self, len: usize) -> Result<Vec<u8>> {
        self.usb_request(AW_USB_READ, len)?;
        let data = self.bulk_recv(len)?;
        self.usb_status()?;
        Ok(data)
    }

    fn fel_request(&mut self, kind: u32, addr: u32, len: u32) -> Result<()> {
        let mut req = Vec::with_capacity(16);
        req.extend_from_slice(&kind.to_le_bytes());
        req.extend_from_slice(&addr.to_le_bytes());
        req.extend_from_slice(&len.to_le_bytes());
        req.resize(16, 0);
        self.usb_write(&req)
    }

    fn fel_status(&mut self) -> Result<()> {
        self.usb_read(8).map(drop)
    }

    /// The SoC id the boot ROM reports.
    pub fn soc_id(&mut self) -> Result<u16> {
        self.fel_request(FEL_VERSION, 0, 0)?;
        let version = self.usb_read(32)?;
        self.fel_status()?;
        let raw = u32::from_le_bytes(version[8..12].try_into().expect("4 bytes"));
        // The id sits in bits 23:8.
        Ok(u16::try_from((raw >> 8) & 0xFFFF).expect("masked to 16 bits"))
    }

    /// Writes `data` to memory at `addr`.
    pub fn write(&mut self, addr: u32, data: &[u8]) -> Result<()> {
        if data.is_empty() {
            return Ok(());
        }
        let len = u32::try_from(data.len()).map_err(|_| "write too large")?;
        self.fel_request(FEL_WRITE, addr, len)?;
        self.usb_write(data)?;
        self.fel_status()
    }

    /// Reads `len` bytes of memory at `addr`.
    pub fn read(&mut self, addr: u32, len: usize) -> Result<Vec<u8>> {
        let len32 = u32::try_from(len).map_err(|_| "read too large")?;
        self.fel_request(FEL_READ, addr, len32)?;
        let data = self.usb_read(len)?;
        self.fel_status()?;
        Ok(data)
    }

    /// Calls the 32-bit Arm code at `addr`, which returns with `bx lr`.
    pub fn exec(&mut self, addr: u32) -> Result<()> {
        self.fel_request(FEL_EXEC, addr, 0)?;
        self.fel_status()
    }

    /// Writes a 32-bit register with a word store.
    pub fn writel(&mut self, addr: u32, value: u32) -> Result<()> {
        let code = arm_words(&[
            0xE59F_0008, // ldr r0, [pc, #8]    @ the address, below
            0xE59F_1008, // ldr r1, [pc, #8]    @ the value, below
            0xE580_1000, // str r1, [r0]
            0xE12F_FF1E, // bx  lr
            addr,
            value,
        ]);
        self.write(SCRATCH, &code)?;
        self.exec(SCRATCH)
    }

    /// Sets the bits in `set` and clears those in `clear`.
    fn modify(&mut self, addr: u32, clear: u32, set: u32) -> Result<()> {
        let value = self.readl(addr)?;
        self.writel(addr, (value & !clear) | set)
    }

    /// Which of the H616's two die variants this is, as the low byte of the
    /// version register gives it: 0 or 2.
    fn die_variant(&mut self) -> Result<u32> {
        match self.readl(VER_REG)? & 0xFF {
            v @ (0 | 2) => Ok(v),
            v => Err(format!("unknown H616 die variant {v}")),
        }
    }

    /// Powers `core` (1 to 3) up in `AArch64` at EL3, starting at `entry`,
    /// while FEL goes on running on core 0. The sequence is TF-A's
    /// `sunxi_cpu_on` (`plat/allwinner/common/sunxi_cpu_ops.c`), whose two
    /// branches are the two die variants.
    pub fn start_core(&mut self, core: u32, entry: u32) -> Result<()> {
        assert!((1..=3).contains(&core), "core 0 runs FEL");
        let bit = 1 << core;
        if self.die_variant()? == 0 {
            self.writel(CPUCFG_RVBAR_LO + 8 * core, entry)?;
            self.writel(CPUCFG_RVBAR_LO + 8 * core + 4, 0)?;
            self.modify(CPUCFG_RST_CTRL, bit, 0)?; // core reset
            self.modify(R_CPUCFG_POWERON_RST, bit, 0)?; // power-on reset
            self.modify(CPUCFG_CLS_CTRL0, 0, 1 << (24 + core))?; // AArch64
            self.power_on(core)?;
            self.modify(R_CPUCFG_POWEROFF_GATING, bit, 0)?; // release the clamps
            self.modify(R_CPUCFG_POWERON_RST, 0, bit)?;
            self.modify(CPUCFG_RST_CTRL, 0, bit)?;
            self.modify(CPUCFG_DBG_REG0, 0, bit)
        } else {
            self.writel(CPUSUBSYS_RVBAR_LO + 8 * core, entry)?;
            self.writel(CPUSUBSYS_RVBAR_LO + 8 * core + 4, 0)?;
            let ctrl = C0_CPU_CTRL + 4 * core;
            let unk = R_CPUCFG_CPU_UNK + 4 * core;
            self.modify(ctrl, 1, 0)?; // core reset
            self.modify(unk, 1, 0)?; // power-on reset, TF-A thinks
            self.modify(CPUSUBSYS_CPU_CTRL + 4 * core, 0, 1)?; // AArch64
            self.power_on(core)?;
            self.modify(unk, 0b10, 0)?; // release the clamps, TF-A thinks
            self.modify(unk, 0, 1)?;
            self.modify(ctrl, 0, 1)?;
            self.modify(ctrl, 0, 1 << 8) // debug power-up
        }
    }

    /// Whether `core` (1 to 3) is out of reset: running a program from an
    /// earlier run, alongside FEL.
    pub fn core_running(&mut self, core: u32) -> Result<bool> {
        assert!((1..=3).contains(&core), "core 0 runs FEL");
        Ok(if self.die_variant()? == 0 {
            self.readl(CPUCFG_RST_CTRL)? & (1 << core) != 0
        } else {
            self.readl(C0_CPU_CTRL + 4 * core)? & 1 != 0
        })
    }

    /// Resets the whole board with the watchdog, half a second from now;
    /// with `fel-sdboot.sunxi` on the SD card it comes back in FEL.
    ///
    /// The way to stop a program on another core: holding that core in
    /// reset, or powering it off as TF-A's `sunxi_cpu_off` does, and
    /// starting it again hangs FEL on core 0 (die variant 2), even when the
    /// core was only running `b .`.
    pub fn reset_board(&mut self) -> Result<()> {
        // Hold the other cores in reset first, so that none of them goes on
        // feeding the watchdog. (Holding is fine; starting one again is not.)
        let variant = self.die_variant()?;
        for core in 1..=3 {
            if variant == 0 {
                self.modify(CPUCFG_RST_CTRL, 1 << core, 0)?;
            } else {
                self.modify(C0_CPU_CTRL + 4 * core, 1, 0)?;
            }
        }
        self.writel(WDOG_CFG, 1)?; // a timeout resets the system
        // Enabled with the shortest interval, 0.5 s. A count already past it
        // resets the board at once, so FEL may never answer this one.
        if let Err(e) = self.writel(WDOG_MODE, 1) {
            eprintln!("sunxi-run: the board reset before FEL answered ({e}); expected");
            return Ok(());
        }
        let _ = self.writel(WDOG_CTRL, (0xA57 << 1) | 1); // restart the count
        Ok(())
    }

    /// Ramps a core's power switch on in steps, as Allwinner's code does.
    fn power_on(&mut self, core: u32) -> Result<()> {
        let clamp = R_CPUCFG_POWER_CLAMP + 4 * core;
        if self.readl(clamp)? == 0 {
            return Ok(());
        }
        for step in [0xFE, 0xF8, 0xE0, 0x80, 0x00] {
            self.writel(clamp, step)?;
        }
        Ok(())
    }

    /// Reads a 32-bit register with a word load, which the boot ROM's own
    /// memory read does not promise.
    pub fn readl(&mut self, addr: u32) -> Result<u32> {
        let code = arm_words(&[
            0xE59F_0008, // ldr r0, [pc, #8]    @ the address, below
            0xE590_0000, // ldr r0, [r0]
            0xE58F_0004, // str r0, [pc, #4]    @ into the result word
            0xE12F_FF1E, // bx  lr
            addr,
            0, // the result
        ]);
        self.write(SCRATCH, &code)?;
        self.exec(SCRATCH)?;
        let result = self.read(SCRATCH + 20, 4)?;
        Ok(u32::from_le_bytes(result.try_into().expect("4 bytes")))
    }

    /// Runs a U-Boot SPL (an `eGON.BT0` image) the way the boot ROM would,
    /// and waits for it to return to FEL. U-Boot's SPL sets up DRAM, so
    /// programs can then be written there.
    pub fn run_spl(&mut self, spl: &[u8]) -> Result<()> {
        let len = check_egon(spl)?;
        // Without "eGON.BT0" in its header the SPL knows FEL started it, and
        // returns to FEL rather than loading U-Boot from the boot media the
        // header names. Only the boot ROM checks the checksum.
        let mut spl = spl[..len].to_vec();
        spl[4..12].copy_from_slice(SPL_FEL_MAGIC);
        let spl = &spl[..];
        // The boot ROM's MMU must be off, as sunxi-tools requires for the
        // H616; with it on, the SPL would run with the ROM's mappings.
        let sctlr = self
            .run_word(&[
                0xEE11_0F10, // mrc p15, 0, r0, c1, c0, 0   @ SCTLR
                0xE58F_0000, // str r0, [pc]                @ into the word below
                0xE12F_FF1E, // bx  lr
            ])
            .map_err(|e| format!("reading SCTLR: {e}"))?;
        if sctlr & 1 != 0 {
            return Err(format!(
                "the boot ROM's MMU is on (SCTLR {sctlr:#x}); not supported"
            ));
        }

        // Everything but FEL's own 4 KiB goes to its place; that part waits
        // in the swap buffer.
        let swap_start = (SCRATCH - SPL_ADDR) as usize;
        let swap_end = (swap_start + SWAP_SIZE as usize).min(len);
        self.write(SPL_ADDR, &spl[..swap_start.min(len)])?;
        if len > swap_start {
            self.write(SWAP_BUF, &spl[swap_start..swap_end])?;
        }
        if len > swap_end {
            self.write(SCRATCH + SWAP_SIZE, &spl[swap_end..])?;
        }

        // Swap the SPL's 4 KiB in, call the SPL, swap FEL's back. The SPL
        // returns by warm-resetting into AArch32 with only sp and lr
        // restored, so after the call the code reloads everything it needs.
        // Assembled from scratch; checked with llvm-objdump.
        let thunk = arm_words(&[
            0xE92D_4FF0, // push {r4-r11, lr}
            0xEB00_0004, // bl   swap
            0xE59F_0034, // ldr  r0, spl_addr
            0xE12F_FF30, // blx  r0
            0xEB00_0001, // bl   swap
            0xE8BD_4FF0, // pop  {r4-r11, lr}
            0xE12F_FF1E, // bx   lr
            // swap: exchange SWAP_SIZE bytes at SCRATCH and SWAP_BUF
            0xE59F_0024, // ldr  r0, buf1
            0xE59F_1024, // ldr  r1, buf2
            0xE59F_2024, // ldr  r2, size
            0xE590_3000, // 1: ldr r3, [r0]
            0xE591_C000, //    ldr r12, [r1]
            0xE480_C004, //    str r12, [r0], #4
            0xE481_3004, //    str r3, [r1], #4
            0xE252_2004, //    subs r2, r2, #4
            0x1AFF_FFF9, //    bne 1b
            0xE12F_FF1E, // bx   lr
            SPL_ADDR,
            SCRATCH,
            SWAP_BUF,
            SWAP_SIZE,
        ]);
        self.write(THUNK_ADDR, &thunk)
            .map_err(|e| format!("writing the thunk: {e}"))?;
        self.exec(THUNK_ADDR)
            .map_err(|e| format!("running the SPL: {e}"))?;
        // sunxi-tools waits here too, for reasons it does not know either.
        std::thread::sleep(Duration::from_millis(250));

        // On failure the SPL leaves an error code in place of the magic.
        let magic = self
            .read(SPL_ADDR + 4, 8)
            .map_err(|e| format!("the SPL did not return to FEL: {e}"))?;
        if magic != SPL_FEL_MAGIC {
            return Err(format!(
                "the SPL did not return to FEL (found {:?} at {:#x})",
                String::from_utf8_lossy(&magic),
                SPL_ADDR + 4
            ));
        }
        Ok(())
    }

    /// Runs 32-bit code that stores one word in the word after it, and
    /// returns that word.
    fn run_word(&mut self, code: &[u32]) -> Result<u32> {
        let mut words = code.to_vec();
        words.push(0);
        self.write(SCRATCH, &arm_words(&words))?;
        self.exec(SCRATCH)?;
        let at = SCRATCH + 4 * u32::try_from(code.len()).expect("a few words");
        let result = self.read(at, 4)?;
        Ok(u32::from_le_bytes(result.try_into().expect("4 bytes")))
    }

    /// Points core 0's reset vector at `entry` and requests a warm reset into
    /// `AArch64`, which starts the program there at EL3. FEL is gone after
    /// this.
    pub fn start_aarch64(&mut self, entry: u32) -> Result<()> {
        let die_variant = self.readl(VER_REG)? & 0xFF;
        let rvbar = if die_variant == 0 { RVBAR } else { RVBAR_ALT };
        // RMR: request a reset (RR, bit 1) into AArch64 (AA64, bit 0).
        let rmr_mode = 0b11;
        let code = arm_words(&[
            0xE59F_0028, // ldr r0, [rvbar]
            0xE59F_1028, // ldr r1, [entry]
            0xE580_1000, // str r1, [r0]
            0xF57F_F04F, // dsb sy
            0xF57F_F06F, // isb sy
            0xE59F_101C, // ldr r1, [rmr_mode]
            0xEE1C_0F50, // mrc p15, 0, r0, c12, c0, 2   @ RMR
            0xE180_0001, // orr r0, r0, r1
            0xEE0C_0F50, // mcr p15, 0, r0, c12, c0, 2
            0xF57F_F06F, // isb sy
            0xE320_F003, // 1: wfi                       @ the reset happens here
            0xEAFF_FFFD, // b 1b
            rvbar,
            entry,
            rmr_mode,
        ]);
        self.write(SCRATCH, &code)?;
        // The boot ROM runs the code only once the FEL status is read, as
        // sunxi-tools' aw_rmr_request does; without the read the core never
        // resets. The status may not arrive before the reset, so a failed
        // read is not an error: the console shows whether the program started.
        self.fel_request(FEL_EXEC, SCRATCH, 0)?;
        if let Err(e) = self.fel_status() {
            eprintln!("sunxi-run: no FEL status after the start request ({e}); expected");
        }
        Ok(())
    }
}

/// Checks an `eGON.BT0` header, as the boot ROM does before running an SPL,
/// and returns the length it gives.
fn check_egon(spl: &[u8]) -> Result<usize> {
    let word = |at: usize| u32::from_le_bytes(spl[at..at + 4].try_into().expect("4 bytes"));
    if spl.len() < 32 || &spl[4..12] != b"eGON.BT0" {
        return Err("the SPL has no eGON.BT0 header".into());
    }
    let len = word(0x10) as usize;
    if len > spl.len() || !len.is_multiple_of(4) {
        return Err(format!("the SPL's header gives a bad length, {len:#x}"));
    }
    if len > SPL_MAX {
        return Err(format!(
            "the SPL is {len:#x} bytes; at most {SPL_MAX:#x} fit"
        ));
    }
    // The sum of all words, with the checksum word counted as the seed
    // 0x5F0A6C39 instead, must equal the checksum.
    let sum = (0..len)
        .step_by(4)
        .map(|at| if at == 0xC { 0x5F0A_6C39 } else { word(at) })
        .fold(0u32, u32::wrapping_add);
    if sum != word(0xC) {
        return Err("the SPL's checksum is wrong".into());
    }
    Ok(len)
}

fn arm_words(words: &[u32]) -> Vec<u8> {
    words.iter().flat_map(|w| w.to_le_bytes()).collect()
}
