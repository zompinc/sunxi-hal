//! Time from the Arm generic timer, which counts at 24 MHz on the H616.
//!
//! Firmware normally writes the frequency to `CNTFRQ_EL0` at EL3; a program
//! that `sunxi-run` starts is that firmware, so [`init`] does it.

use core::arch::asm;

/// The system counter's frequency: the 24 MHz oscillator.
pub const COUNTER_HZ: u64 = 24_000_000;

/// Records the counter frequency in `CNTFRQ_EL0`. Call once at EL3, before
/// anything reads the frequency from it.
#[allow(unsafe_code)]
pub fn init() {
    // SAFETY: writes only the frequency register, which changes nothing but
    // what later reads of it return; the program runs at EL3, where it is
    // writable.
    unsafe { asm!("msr cntfrq_el0, {}", in(reg) COUNTER_HZ, options(nomem, nostack)) };
}

/// The counter's value: ticks of [`COUNTER_HZ`] since power-on.
#[must_use]
#[allow(unsafe_code)]
pub fn ticks() -> u64 {
    let value: u64;
    // SAFETY: reads a system register, with an `isb` so the read is not
    // taken early.
    unsafe {
        asm!("isb", "mrs {}, cntpct_el0", out(reg) value, options(nomem, nostack));
    }
    value
}

/// Microseconds since power-on.
#[must_use]
pub fn now_us() -> u64 {
    ticks() / (COUNTER_HZ / 1_000_000)
}

/// Delays with the counter; `embedded-hal`'s `DelayNs` will come with it.
pub fn delay_us(us: u64) {
    let end = ticks() + us * (COUNTER_HZ / 1_000_000);
    while ticks() < end {}
}

/// The exception level the core runs at.
#[must_use]
#[allow(unsafe_code)]
pub fn current_el() -> u8 {
    let value: u64;
    // SAFETY: reads a system register.
    unsafe { asm!("mrs {}, currentel", out(reg) value, options(nomem, nostack)) };
    // CurrentEL keeps the level in bits 3:2.
    ((value >> 2) & 0b11) as u8
}

/// The core this code runs on, 0 to 3.
#[must_use]
#[allow(unsafe_code)]
pub fn core_id() -> u8 {
    let value: u64;
    // SAFETY: reads a system register.
    unsafe { asm!("mrs {}, mpidr_el1", out(reg) value, options(nomem, nostack)) };
    // Affinity level 0, the core within the cluster.
    (value & 0b11) as u8
}

/// `CNTPS_CTL_EL1.ENABLE`: the Secure physical timer compares.
const CTL_ENABLE: u64 = 1;

/// Arms the Secure physical timer (`CNTPS`) to raise its interrupt,
/// [`Interrupt::SecurePhysicalTimer`](crate::irq::Interrupt), once the
/// counter reaches `at_us` microseconds since power-on; a time already past
/// raises it at once. Replaces any earlier alarm. Needs EL3, where the
/// program runs.
#[allow(unsafe_code)]
pub fn set_alarm(at_us: u64) {
    let at = at_us.saturating_mul(COUNTER_HZ / 1_000_000);
    // SAFETY: writes the Secure physical timer's compare value and control,
    // which only decide when its interrupt is raised; EL3 may access them.
    unsafe {
        asm!(
            "msr cntps_cval_el1, {at}",
            "msr cntps_ctl_el1, {ctl}",
            "isb",
            at = in(reg) at,
            ctl = in(reg) CTL_ENABLE,
            options(nomem, nostack),
        );
    }
}

/// Disarms the alarm, which also drops its interrupt: the timer's output
/// is a level that stays up until then.
#[allow(unsafe_code)]
pub fn clear_alarm() {
    // SAFETY: as for `set_alarm`.
    unsafe {
        asm!("msr cntps_ctl_el1, xzr", "isb", options(nomem, nostack));
    }
}
