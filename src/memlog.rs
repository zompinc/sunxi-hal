//! A console in memory, which `sunxi-run` reads over USB: no serial cable.
//!
//! The program writes its output into a ring buffer at the symbol
//! `SUNXI_LOG`. `sunxi-run` finds the symbol in the ELF, starts the program on
//! core 1 so the boot ROM's FEL code goes on running on core 0, and reads the
//! buffer over FEL several times a second. With the MMU off all memory is
//! uncached, so what core 1 writes is what FEL reads.
//!
//! The layout, which `sunxi-run` relies on: a 16-byte header of four
//! little-endian words (`MAGIC`, the data size, the count of bytes ever
//! written, zero), then the data. Byte `n` of the output sits at
//! `data[n % size]`; the count is written after the bytes it covers.

#![allow(unsafe_code)]

use core::{cell::UnsafeCell, fmt, ptr};

/// "SXLG": the header's first word once the program has set the buffer up.
pub const MAGIC: u32 = u32::from_le_bytes(*b"SXLG");
/// Bytes of output the buffer holds before the oldest are overwritten.
const SIZE: usize = 8192;
/// [`SIZE`] as the header stores it.
const SIZE_U32: u32 = 8192;

#[repr(C)]
struct Buffer {
    magic: u32,
    size: u32,
    head: u32,
    reserved: u32,
    data: [u8; SIZE],
}

/// The buffer, in `.bss`; `sunxi-run` looks this name up in the ELF.
#[repr(transparent)]
pub struct LogBuffer(UnsafeCell<Buffer>);

// SAFETY: only the one core that runs the program writes to it, through
// `MemLog`, and nothing on that core reads it.
unsafe impl Sync for LogBuffer {}

#[unsafe(no_mangle)]
static SUNXI_LOG: LogBuffer = LogBuffer(UnsafeCell::new(Buffer {
    magic: 0,
    size: 0,
    head: 0,
    reserved: 0,
    data: [0; SIZE],
}));

/// Writes to the memory console.
pub struct MemLog {
    buffer: *mut Buffer,
}

impl MemLog {
    /// Sets the buffer up, empty, and returns a writer for it.
    #[must_use]
    pub fn new() -> Self {
        let log = Self::steal();
        // SAFETY: the buffer is a static of this crate, so the pointer is
        // valid and aligned; the fields are written with volatile stores so
        // that FEL, reading from the other core, sees each one.
        unsafe {
            ptr::write_volatile(&raw mut (*log.buffer).head, 0);
            ptr::write_volatile(&raw mut (*log.buffer).size, SIZE_U32);
            ptr::write_volatile(&raw mut (*log.buffer).magic, MAGIC);
        }
        log
    }

    /// The writer as `new` left it, for a panic handler that cannot reach
    /// the program's own `MemLog`.
    #[must_use]
    pub fn steal() -> Self {
        Self {
            buffer: SUNXI_LOG.0.get(),
        }
    }

    fn write_bytes(&mut self, bytes: &[u8]) {
        // SAFETY: as in `new`; the index is reduced modulo the data size.
        unsafe {
            let mut head = ptr::read_volatile(&raw const (*self.buffer).head);
            let data = (&raw mut (*self.buffer).data).cast::<u8>();
            for &byte in bytes {
                ptr::write_volatile(data.add(head as usize % SIZE), byte);
                head = head.wrapping_add(1);
            }
            // The bytes first, then the count that makes them visible.
            core::arch::asm!("dmb sy", options(nostack, preserves_flags));
            ptr::write_volatile(&raw mut (*self.buffer).head, head);
        }
    }
}

impl Default for MemLog {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Write for MemLog {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        self.write_bytes(s.as_bytes());
        Ok(())
    }
}
