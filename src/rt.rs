//! Boot code: the program's entry point and the `entry!` macro.
//!
//! `sunxi-run` writes the program into SRAM A1 over FEL, points the reset
//! vector (RVBAR) at `_start` and asks for a warm reset into `AArch64`, so
//! `_start` runs on core 0 at EL3 with the MMU and caches off. With
//! `--core N`, `sunxi-run` powers that core up at `_start` instead, while FEL
//! goes on running on core 0. Either way one core arrives: it sets the stack,
//! zeroes `.bss`, turns the instruction cache on and calls the function named
//! in `entry!`.
//!
//! The instruction cache works with the MMU off: instruction fetches are then
//! cacheable, while data accesses stay uncached (Device memory). Nothing here
//! writes code after it starts, so the cache needs no maintenance later.

// `global_asm!` takes no attributes of its own, so the module opts in.
#![allow(unsafe_code)]

// SAFETY: the warm reset starts here with the MMU off and nothing else
// running; the code only touches the stack and `.bss` the linker script
// reserves, then hands over to Rust.
core::arch::global_asm!(
    r#"
.section .text._start, "ax"
.global _start
_start:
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
    bl      __sunxi_hal_main

// Sixteen entries of 0x80 bytes: current EL with SP0, current EL with
// SPx, lower EL in AArch64, lower EL in AArch32; each synchronous, IRQ,
// FIQ, SError. Every one passes its index to the Rust handler.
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
    mov     x0, #5
    b       __sunxi_hal_exception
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
"#
);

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
