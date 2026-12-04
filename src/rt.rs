//! Boot code: the program's entry point and the `entry!` macro.
//!
//! `sunxi-run` writes the program into SRAM A1 over FEL, points the reset
//! vector (RVBAR) at `_start` and asks for a warm reset into `AArch64`, so
//! `_start` runs on core 0 at EL3 with the MMU and caches off. It sets the
//! stack, zeroes `.bss` and calls the function named in `entry!`. Any other
//! core that arrives here waits forever.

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
    mrs     x0, mpidr_el1
    and     x0, x0, #3
    cbnz    x0, 3f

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

2:  bl      __sunxi_hal_main

3:  wfe
    b       3b
"#
);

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
