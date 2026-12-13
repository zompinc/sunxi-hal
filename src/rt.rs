//! Boot code: the program's entry point and the `entry!` macro.
//!
//! `sunxi-run` writes the program into SRAM A1 over FEL, points the reset
//! vector (RVBAR) at `_start` and asks for a warm reset into `AArch64`, so
//! `_start` runs on core 0 at EL3 with the MMU and caches off. With
//! `--core N`, `sunxi-run` powers that core up at `_start` instead, while FEL
//! goes on running on core 0. Either way one core arrives: it sets the stack,
//! zeroes `.bss`, turns the instruction cache on, keeps what was in `x0` for
//! [`boot_arg`] and calls the function named in `entry!`.
//!
//! The instruction cache works with the MMU off: instruction fetches are then
//! cacheable, while data accesses stay uncached (Device memory). Nothing here
//! writes code after it starts, so the cache needs no maintenance later.

// `global_asm!` takes no attributes of its own, so the module opts in.
#![allow(unsafe_code)]

use core::sync::atomic::{AtomicU64, Ordering};

// SAFETY: the warm reset starts here with the MMU off and nothing else
// running; the code only touches the stack and `.bss` the linker script
// reserves, then hands over to Rust.
core::arch::global_asm!(
    r#"
.section .text._start, "ax"
.global _start
_start:
    mov     x19, x0
    adrp    x0, __stack_top
    add     x0, x0, :lo12:__stack_top
    mov     sp, x0

    adrp    x0, __bss_start
    add     x0, x0, :lo12:__bss_start
    adrp    x1, __bss_end
    add     x1, x1, :lo12:__bss_end
1:  cmp     x0, x1
    b.hs    2f
    stp     xzr, xzr, [x0], #16
    b       1b

2:  adrp    x0, __sunxi_hal_vectors
    add     x0, x0, :lo12:__sunxi_hal_vectors
    mrs     x1, CurrentEL
    cmp     x1, #(3 << 2)
    b.ne    3f
    msr     vbar_el3, x0
    ic      iallu
    dsb     sy
    isb
    mrs     x2, sctlr_el3
    orr     x2, x2, #(1 << 12)
    msr     sctlr_el3, x2
    b       5f
3:  cmp     x1, #(2 << 2)
    b.ne    4f
    msr     vbar_el2, x0
    ic      iallu
    dsb     sy
    isb
    mrs     x2, sctlr_el2
    orr     x2, x2, #(1 << 12)
    msr     sctlr_el2, x2
    b       5f
4:  msr     vbar_el1, x0
    ic      iallu
    dsb     sy
    isb
    mrs     x2, sctlr_el1
    orr     x2, x2, #(1 << 12)
    msr     sctlr_el1, x2
5:  isb
    adrp    x0, __sunxi_hal_boot_arg
    add     x0, x0, :lo12:__sunxi_hal_boot_arg
    str     x19, [x0]
    bl      __sunxi_hal_main

// Sixteen entries of 0x80 bytes: current EL with SP0, current EL with
// SPx, lower EL in AArch64, lower EL in AArch32; each synchronous, IRQ,
// FIQ, SError. Every one but the IRQ one (5, see `irq`) passes its index
// to the Rust handler, which reports it.
.section .text.__sunxi_hal_vectors, "ax"
.balign 2048
.global __sunxi_hal_vectors
__sunxi_hal_vectors:
.balign 0x80
    mov     x0, #0
    b       __sunxi_hal_exception
.balign 0x80
    mov     x0, #1
    b       __sunxi_hal_exception
.balign 0x80
    mov     x0, #2
    b       __sunxi_hal_exception
.balign 0x80
    mov     x0, #3
    b       __sunxi_hal_exception
.balign 0x80
    mov     x0, #4
    b       __sunxi_hal_exception
.balign 0x80
    b       __sunxi_hal_irq_entry
.balign 0x80
    mov     x0, #6
    b       __sunxi_hal_exception
.balign 0x80
    mov     x0, #7
    b       __sunxi_hal_exception
.balign 0x80
    mov     x0, #8
    b       __sunxi_hal_exception
.balign 0x80
    mov     x0, #9
    b       __sunxi_hal_exception
.balign 0x80
    mov     x0, #10
    b       __sunxi_hal_exception
.balign 0x80
    mov     x0, #11
    b       __sunxi_hal_exception
.balign 0x80
    mov     x0, #12
    b       __sunxi_hal_exception
.balign 0x80
    mov     x0, #13
    b       __sunxi_hal_exception
.balign 0x80
    mov     x0, #14
    b       __sunxi_hal_exception
.balign 0x80
    mov     x0, #15
    b       __sunxi_hal_exception

// An IRQ at the current level, with SPx: the only exception that returns.
// Saves the registers a Rust call may clobber (x0-x18, the frame pointer
// and the link register), calls the dispatcher in `irq`, restores them and
// returns. The dispatcher runs with IRQs masked and causes no other
// exception, so ELR and SPSR stay as they were; the target is soft-float,
// so there are no FP/SIMD registers to save.
__sunxi_hal_irq_entry:
    sub     sp, sp, #176
    stp     x0, x1, [sp, #0]
    stp     x2, x3, [sp, #16]
    stp     x4, x5, [sp, #32]
    stp     x6, x7, [sp, #48]
    stp     x8, x9, [sp, #64]
    stp     x10, x11, [sp, #80]
    stp     x12, x13, [sp, #96]
    stp     x14, x15, [sp, #112]
    stp     x16, x17, [sp, #128]
    stp     x18, x29, [sp, #144]
    str     x30, [sp, #160]
    bl      __sunxi_hal_irq
    ldr     x30, [sp, #160]
    ldp     x18, x29, [sp, #144]
    ldp     x16, x17, [sp, #128]
    ldp     x14, x15, [sp, #112]
    ldp     x12, x13, [sp, #96]
    ldp     x10, x11, [sp, #80]
    ldp     x8, x9, [sp, #64]
    ldp     x6, x7, [sp, #48]
    ldp     x4, x5, [sp, #32]
    ldp     x2, x3, [sp, #16]
    ldp     x0, x1, [sp, #0]
    add     sp, sp, #176
    eret
"#
);

/// `x0` as the program started, which `_start` keeps here once `.bss` is
/// zeroed.
#[unsafe(export_name = "__sunxi_hal_boot_arg")]
static BOOT_ARG: AtomicU64 = AtomicU64::new(0);

/// What was in `x0` when the program started: what boot-select passes a
/// program it starts from a flash slot
/// ([`flash_boot::running_slot`](crate::flash_boot::running_slot) reads it).
/// Started any other way, it is whatever the core held.
#[must_use]
pub fn boot_arg() -> u64 {
    BOOT_ARG.load(Ordering::Relaxed)
}

/// Where an unexpected exception lands: names it and panics, so the
/// program's panic handler reports it instead of the core hanging silently.
#[unsafe(no_mangle)]
extern "C" fn __sunxi_hal_exception(entry: u64) -> ! {
    let el: u64;
    // SAFETY: reads the current exception level; no side effects.
    unsafe { core::arch::asm!("mrs {}, CurrentEL", out(reg) el, options(nomem, nostack)) };
    let (esr, elr, far): (u64, u64, u64);
    // SAFETY: reads the syndrome, return address and fault address of the
    // level the exception was taken to; no side effects.
    unsafe {
        match (el >> 2) & 3 {
            3 => core::arch::asm!(
                "mrs {}, esr_el3", "mrs {}, elr_el3", "mrs {}, far_el3",
                out(reg) esr, out(reg) elr, out(reg) far, options(nomem, nostack)
            ),
            2 => core::arch::asm!(
                "mrs {}, esr_el2", "mrs {}, elr_el2", "mrs {}, far_el2",
                out(reg) esr, out(reg) elr, out(reg) far, options(nomem, nostack)
            ),
            _ => core::arch::asm!(
                "mrs {}, esr_el1", "mrs {}, elr_el1", "mrs {}, far_el1",
                out(reg) esr, out(reg) elr, out(reg) far, options(nomem, nostack)
            ),
        }
    }
    let kind = ["synchronous", "IRQ", "FIQ", "SError"][(entry & 3) as usize];
    panic!(
        "{kind} exception (vector {entry}): ESR {esr:#010x} (class {:#04x}), ELR {elr:#x}, FAR {far:#x}",
        (esr >> 26) & 0x3f
    );
}

/// Names the program's entry function, of type `fn() -> !`.
///
/// ```ignore
/// sunxi_hal::entry!(main);
///
/// fn main() -> ! {
///     loop {}
/// }
/// ```
#[macro_export]
macro_rules! entry {
    ($path:path) => {
        // SAFETY: `_start` calls this symbol, and only this crate's macro
        // defines it, once per program.
        #[allow(unsafe_code)]
        #[doc(hidden)]
        #[unsafe(export_name = "__sunxi_hal_main")]
        pub extern "C" fn __sunxi_hal_main() -> ! {
            let f: fn() -> ! = $path;
            f()
        }
    };
}
