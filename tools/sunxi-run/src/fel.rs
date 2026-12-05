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
/// The register that holds the reset vector (RVBAR) for core 0, and its
/// address on the second H616 die variant.
const RVBAR: u32 = 0x0901_0040;
const RVBAR_ALT: u32 = 0x0810_0040;
/// The SoC version register: a nonzero low byte means the second die variant.
const VER_REG: u32 = 0x0300_0024;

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

fn arm_words(words: &[u32]) -> Vec<u8> {
    words.iter().flat_map(|w| w.to_le_bytes()).collect()
}
