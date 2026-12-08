//! Files that `sunxi-run --data ADDR=FILE` put in DRAM before the program
//! started.

/// The file sunxi-run put at `addr`: a 32-bit little-endian length, then
/// that many bytes.
///
/// # Safety
///
/// sunxi-run's `--data` must have written a file at `addr` (in DRAM that
/// U-Boot's SPL set up), and nothing may write to those bytes while the
/// returned slice is in use.
#[must_use]
#[allow(unsafe_code)]
pub unsafe fn data(addr: usize) -> &'static [u8] {
    // SAFETY: the caller guarantees a length word and that many bytes at
    // `addr` that nothing changes.
    unsafe {
        let len = core::ptr::read_volatile(addr as *const u32) as usize;
        core::slice::from_raw_parts((addr + 4) as *const u8, len)
    }
}
