//! Volatile access to 32-bit peripheral registers.

use core::ptr;

#[inline]
#[allow(unsafe_code)]
pub(crate) fn read(addr: usize) -> u32 {
    // SAFETY: callers pass addresses of H616 peripheral registers, which are
    // always mapped (the MMU is off) and 4-byte aligned.
    unsafe { ptr::read_volatile(addr as *const u32) }
}

#[inline]
#[allow(unsafe_code)]
pub(crate) fn write(addr: usize, value: u32) {
    // SAFETY: as for `read`.
    unsafe { ptr::write_volatile(addr as *mut u32, value) }
}

/// Sets the bits in `set` and clears those in `clear`.
#[inline]
pub(crate) fn modify(addr: usize, clear: u32, set: u32) {
    write(addr, (read(addr) & !clear) | set);
}

#[inline]
#[allow(unsafe_code)]
pub(crate) fn read8(addr: usize) -> u8 {
    // SAFETY: as for `read`; byte registers (FIFO ports) need no alignment.
    unsafe { ptr::read_volatile(addr as *const u8) }
}

#[inline]
#[allow(unsafe_code)]
pub(crate) fn write8(addr: usize, value: u8) {
    // SAFETY: as for `read8`.
    unsafe { ptr::write_volatile(addr as *mut u8, value) }
}
