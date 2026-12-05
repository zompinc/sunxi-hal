//! Checks that an unexpected exception is reported rather than hanging the
//! core: an unaligned load, which faults with the MMU off, should end in a
//! panic naming a synchronous exception with class 0x25 (data abort) and
//! the load's address.

#![no_std]
#![no_main]

use core::fmt::Write;
use sunxi_hal::memlog::MemLog;

sunxi_hal::entry!(main);

fn main() -> ! {
    let mut log = MemLog::new();
    writeln!(log, "\nsunxi-hal {} fault-check", env!("FIRMWARE_VERSION")).ok();
    writeln!(log, "unaligned load from 0x20001").ok();
    #[allow(unsafe_code)]
    // SAFETY: deliberately faults; the exception handler never returns.
    unsafe {
        core::arch::asm!("ldr {0:w}, [{1}]", out(reg) _, in(reg) 0x2_0001_u64, options(nostack));
    }
    panic!("FAULT CHECK FAILED: the load did not fault");
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    writeln!(MemLog::steal(), "\npanic: {info}").ok();
    loop {}
}
