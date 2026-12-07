//! Interrupts through the GIC-400 (an Arm `GICv2`), taken at EL3.
//!
//! Programs run in the Secure state at EL3, so every interrupt here is in
//! group 0 (Secure) and signalled as an IRQ. [`init`] sets up the
//! distributor and this core's CPU interface, routes IRQs to EL3
//! (`SCR_EL3.IRQ`) and unmasks them. [`set_handler`] and [`enable`] connect
//! an interrupt to a function, which runs with interrupts masked and must
//! clear or mask its source before returning.
//!
//! The IRQ vector in [`rt`](crate::rt) saves the registers a call may
//! clobber and calls the dispatcher here, which acknowledges the interrupt
//! at the CPU interface, runs its handler and signals the end of it.

// The registers are reached through raw pointers and system-register
// instructions.
#![allow(unsafe_code)]

use core::sync::atomic::{AtomicPtr, Ordering};

use crate::mmio;

/// The distributor: one for the whole chip.
const GICD: usize = 0x0302_1000;
/// The CPU interface, banked per core at the same address.
const GICC: usize = 0x0302_2000;

const GICD_CTLR: usize = GICD;
const GICD_TYPER: usize = GICD + 0x004;
const GICD_IGROUPR: usize = GICD + 0x080;
const GICD_ISENABLER: usize = GICD + 0x100;
const GICD_ICENABLER: usize = GICD + 0x180;
const GICD_ICPENDR: usize = GICD + 0x280;
const GICD_IPRIORITYR: usize = GICD + 0x400;
const GICD_ITARGETSR: usize = GICD + 0x800;

const GICC_CTLR: usize = GICC;
const GICC_PMR: usize = GICC + 0x004;
const GICC_IAR: usize = GICC + 0x00C;
const GICC_EOIR: usize = GICC + 0x010;

/// The priority every interrupt gets: all equal, so none preempts another
/// (handlers run with interrupts masked anyway).
const PRIORITY: u8 = 0xA0;
/// The interrupt IDs this module dispatches: SGIs 0-15, PPIs 16-31 and SPIs
/// from 32. One at or above it that arrives anyway is disabled.
const MAX_IRQS: usize = 256;
/// The ID `GICC_IAR` returns when nothing is pending.
const SPURIOUS: u32 = 1023;

/// `SCR_EL3.IRQ`: take physical IRQs to EL3. Without it an IRQ is aimed at
/// a lower level, which is never taken while the core runs at EL3.
const SCR_IRQ: u64 = 1 << 1;

/// An interrupt, by its GIC ID: a PPI (16-31, one per core) or an SPI (from
/// 32, the peripherals).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u16)]
#[non_exhaustive]
pub enum Interrupt {
    /// The Secure physical timer (`CNTPS`), PPI 13.
    SecurePhysicalTimer = 29,
    /// The USB0 OTG controller in device mode (MUSB), SPI 25.
    UsbOtg = 57,
}

/// Handlers by interrupt ID.
static HANDLERS: [AtomicPtr<()>; MAX_IRQS] =
    [const { AtomicPtr::new(core::ptr::null_mut()) }; MAX_IRQS];

/// Connects `interrupt` to `handler`, which runs with interrupts masked and
/// must clear or mask its source. Takes effect once [`enable`]d.
pub fn set_handler(interrupt: Interrupt, handler: fn()) {
    HANDLERS[interrupt as usize].store(handler as *mut (), Ordering::Release);
}

/// Lets `interrupt` through the distributor: group 0, the common priority
/// and, for an SPI, this core as its target. Leaves the trigger mode as the
/// chip resets it (level for the peripherals, fixed for PPIs).
pub fn enable(interrupt: Interrupt) {
    let id = interrupt as usize;
    let (word, bit) = (id / 32, 1u32 << (id % 32));
    mmio::write(
        GICD_IGROUPR + 4 * word,
        mmio::read(GICD_IGROUPR + 4 * word) & !bit,
    );
    write_byte(GICD_IPRIORITYR + id, PRIORITY);
    if id >= 32 {
        // ITARGETSR0 reads back the mask of the core reading it.
        let me = mmio::read(GICD_ITARGETSR).to_le_bytes()[0];
        write_byte(GICD_ITARGETSR + id, me);
    }
    mmio::write(GICD_ICPENDR + 4 * word, bit);
    mmio::write(GICD_ISENABLER + 4 * word, bit);
}

/// Stops `interrupt` at the distributor.
pub fn disable(interrupt: Interrupt) {
    let id = interrupt as usize;
    mmio::write(GICD_ICENABLER + 4 * (id / 32), 1 << (id % 32));
}

/// Enables the distributor and this core's CPU interface for group 0,
/// routes IRQs to EL3 and unmasks them. Call once on the core that takes
/// the interrupts, at EL3, before enabling any.
///
/// # Panics
///
/// If the core does not run at EL3.
pub fn init() {
    assert_eq!(crate::timer::current_el(), 3, "irq::init needs EL3");
    // Group 0 forwarding on: the boot ROM leaves the GIC off.
    mmio::write(GICD_CTLR, mmio::read(GICD_CTLR) | 1);
    // Group 0 on, signalled as IRQ (FIQEn clear); every priority passes.
    mmio::write(GICC_PMR, 0xFF);
    mmio::write(GICC_CTLR, 1);
    // SAFETY: sets SCR_EL3.IRQ so IRQs are taken here, then clears
    // PSTATE.I; the vector table `rt` installed handles them.
    unsafe {
        core::arch::asm!(
            "mrs {t}, scr_el3",
            "orr {t}, {t}, {irq}",
            "msr scr_el3, {t}",
            "isb",
            "msr daifclr, #2",
            t = out(reg) _,
            irq = const SCR_IRQ,
            options(nostack),
        );
    }
}

/// How many interrupt lines the distributor has (`GICD_TYPER`).
#[must_use]
pub fn lines() -> u32 {
    32 * ((mmio::read(GICD_TYPER) & 0x1F) + 1)
}

/// Writes one byte of a byte-addressable distributor register.
fn write_byte(addr: usize, value: u8) {
    // SAFETY: the priority and target registers take byte writes (GICv2
    // spec, 4.3.11 and 4.3.12); `addr` is inside them.
    unsafe { core::ptr::write_volatile(addr as *mut u8, value) };
}

/// Called from the IRQ vector: acknowledges the interrupt, runs its handler
/// and signals the end of it.
#[unsafe(no_mangle)]
extern "C" fn __sunxi_hal_irq() {
    let iar = mmio::read(GICC_IAR);
    let id = iar & 0x3FF;
    if id == SPURIOUS {
        return;
    }
    let handler = HANDLERS
        .get(id as usize)
        .map_or(core::ptr::null_mut(), |h| h.load(Ordering::Acquire));
    if handler.is_null() {
        // Enabled without a handler: stop it, or it fires forever.
        mmio::write(GICD_ICENABLER + 4 * (id as usize / 32), 1 << (id % 32));
    } else {
        // SAFETY: only `set_handler` stores here, and it stores a `fn()`.
        let handler: fn() = unsafe { core::mem::transmute::<*mut (), fn()>(handler) };
        handler();
    }
    mmio::write(GICC_EOIR, iar);
}
