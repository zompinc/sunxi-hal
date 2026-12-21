//! The MMU and the data cache.
//!
//! Programs start with the MMU off, so every data access goes to memory
//! uncached, as Device memory. [`enable`] turns the MMU on with an identity
//! map (each virtual address is the same physical address) and the data
//! cache with it:
//!
//! | Range                       | Holds                       | Mapped as                    |
//! | --------------------------- | --------------------------- | ---------------------------- |
//! | `0x0000_0000 - 0x0020_0000` | boot ROM, SRAM A1, SRAM A2  | Normal, write-back cached    |
//! | `0x0020_0000 - 0x4000_0000` | peripherals                 | Device-nGnRnE, never execute |
//! | `0x4000_0000 - 0x7FE0_0000` | DRAM                        | Normal, write-back cached    |
//! | `0x7FE0_0000 - 0x8000_0000` | DRAM: [`UNCACHED`]          | Normal, not cached           |
//! | `0x8000_0000 - 0x1_0000_0000` | DRAM (up to 2 GiB more)   | Normal, write-back cached    |
//!
//! Memory that something other than this core reads or writes while the
//! program runs must then be cleaned or invalidated by hand. Today that is
//! the [`memlog`](crate::memlog) buffer, which FEL reads from core 0 with
//! its caches off (`MemLog` cleans each write to memory itself), and the
//! [`rng`](crate::rng) task buffers, which the Crypto Engine reads and
//! writes by DMA.
//!
//! [`UNCACHED`] is for structures a DMA engine and this core both keep
//! changing, such as a USB host controller's descriptors, where cleaning
//! by hand would race the engine: the core reads and writes it straight
//! to memory. It is the top 2 MiB of the smallest board's 1 GiB, above
//! boot-select's stack, so nothing else is loaded there.

#![allow(unsafe_code)]

use core::cell::UnsafeCell;

/// One translation table: 512 descriptors, aligned to its size.
#[repr(C, align(4096))]
struct Table(UnsafeCell<[u64; 512]>);

// SAFETY: written once, by `enable`, before the MMU reads it; the program
// runs on one core.
unsafe impl Sync for Table {}

/// Level 1: four 1 GiB entries cover the 32-bit address space.
static LEVEL1: Table = Table(UnsafeCell::new([0; 512]));
/// Level 2 for the first GiB, in 2 MiB blocks.
static LEVEL2: Table = Table(UnsafeCell::new([0; 512]));
/// Level 2 for the second GiB (the first of DRAM), in 2 MiB blocks.
static LEVEL2_DRAM: Table = Table(UnsafeCell::new([0; 512]));

/// The start of DRAM that stays uncached with the MMU on: one 2 MiB block,
/// [`UNCACHED_LEN`] long. Without the MMU all memory is uncached anyway.
pub const UNCACHED: usize = 0x7FE0_0000;
/// Its length.
pub const UNCACHED_LEN: usize = 2 << 20;

/// MAIR: attribute 0 is Device-nGnRnE, attribute 1 Normal memory,
/// write-back with read and write allocation, inner and outer, and
/// attribute 2 Normal memory, not cached.
const MAIR: u64 = 0xFF << 8 | 0x44 << 16;

/// Descriptor bits: a block, and the access flag (without it the first
/// access faults).
const BLOCK: u64 = 0b01 | 1 << 10;
/// Normal memory (attribute 1), inner shareable.
const NORMAL: u64 = BLOCK | 1 << 2 | 0b11 << 8;
/// Normal memory, not cached (attribute 2), inner shareable.
const NORMAL_UNCACHED: u64 = BLOCK | 2 << 2 | 0b11 << 8;
/// Device memory (attribute 0), never executed: XN at EL3 and EL2, UXN and
/// PXN at EL1. Without it the core may fetch instructions from a
/// peripheral speculatively.
const DEVICE: u64 = BLOCK | 1 << 53 | 1 << 54;
/// A pointer to the next level's table.
const TABLE: u64 = 0b11;

/// TCR: a 32-bit address space (`T0SZ` 32, so walks start at level 1), 4 KiB
/// pages, table walks cached write-back and inner shareable, 32-bit
/// physical addresses. Bits 23 and 31 are RES1 at EL3 and EL2; at EL1, bit
/// 23 turns off walks through `TTBR1` and bit 31 sets its granule, unused.
const TCR: u64 = 32 | 0b01 << 8 | 0b01 << 10 | 0b11 << 12 | 1 << 23 | 1 << 31;

/// Turns the MMU and the data cache on, mapping memory as the module docs
/// describe. Call it once, early; calling it again does nothing.
///
/// Fast memory is the point: with the cache, code that works on data in
/// DRAM runs several times faster.
pub fn enable() {
    let current = sctlr();
    if current & 1 != 0 {
        return;
    }
    // SAFETY: the tables are this module's statics and the MMU is off, so
    // nothing walks them while they are written.
    let (l1, l2, dram) = unsafe {
        (
            &mut *LEVEL1.0.get(),
            &mut *LEVEL2.0.get(),
            &mut *LEVEL2_DRAM.0.get(),
        )
    };
    l2[0] = NORMAL;
    for (i, entry) in l2.iter_mut().enumerate().skip(1) {
        *entry = (i as u64) << 21 | DEVICE;
    }
    for (i, entry) in dram.iter_mut().enumerate() {
        let at = 1 << 30 | (i as u64) << 21;
        *entry = at
            | if at == UNCACHED as u64 {
                NORMAL_UNCACHED
            } else {
                NORMAL
            };
    }
    l1[0] = l2.as_ptr() as u64 | TABLE;
    l1[1] = dram.as_ptr() as u64 | TABLE;
    for (i, entry) in l1.iter_mut().enumerate().take(4).skip(2) {
        *entry = (i as u64) << 30 | NORMAL;
    }
    let ttbr = l1.as_ptr() as u64;
    // SAFETY: the tables map all memory and peripherals the program uses
    // at their own addresses, so execution continues unchanged once the
    // MMU is on. The data cache is invalidated before it is turned on:
    // earlier code may have left stale lines, while memory itself is
    // current, as every access so far was uncached.
    unsafe {
        set_smpen();
        by_set_way(None);
        match current_el() {
            3 => core::arch::asm!(
                "msr mair_el3, {mair}",
                "msr tcr_el3, {tcr}",
                "msr ttbr0_el3, {ttbr}",
                "dsb sy",
                "isb",
                "tlbi alle3",
                "dsb sy",
                "isb",
                "msr sctlr_el3, {sctlr}",
                "isb",
                mair = in(reg) MAIR, tcr = in(reg) TCR, ttbr = in(reg) ttbr,
                sctlr = in(reg) current | SCTLR_ON,
                options(nostack)
            ),
            2 => core::arch::asm!(
                "msr mair_el2, {mair}",
                "msr tcr_el2, {tcr}",
                "msr ttbr0_el2, {ttbr}",
                "dsb sy",
                "isb",
                "tlbi alle2",
                "dsb sy",
                "isb",
                "msr sctlr_el2, {sctlr}",
                "isb",
                mair = in(reg) MAIR, tcr = in(reg) TCR, ttbr = in(reg) ttbr,
                sctlr = in(reg) current | SCTLR_ON,
                options(nostack)
            ),
            _ => core::arch::asm!(
                "msr mair_el1, {mair}",
                "msr tcr_el1, {tcr}",
                "msr ttbr0_el1, {ttbr}",
                "dsb sy",
                "isb",
                "tlbi vmalle1",
                "dsb sy",
                "isb",
                "msr sctlr_el1, {sctlr}",
                "isb",
                mair = in(reg) MAIR, tcr = in(reg) TCR, ttbr = in(reg) ttbr,
                sctlr = in(reg) current | SCTLR_ON,
                options(nostack)
            ),
        }
    }
}

/// Whether [`enable`] has turned the MMU on.
#[must_use]
pub fn enabled() -> bool {
    sctlr() & 1 != 0
}

/// SCTLR bits: M (the MMU), C (the data cache), I (the instruction cache).
const SCTLR_ON: u64 = 1 | 1 << 2 | 1 << 12;

/// Writes the data cache lines that hold `len` bytes from `addr` back to
/// memory, so that an observer with its caches off (FEL on core 0) or a
/// DMA engine reads what this core wrote. Harmless with the cache off.
pub fn clean(addr: usize, len: usize) {
    if len == 0 {
        return;
    }
    let line = line_size();
    let mut a = addr & !(line - 1);
    let end = addr + len;
    while a < end {
        // SAFETY: cleaning a line has no effect but the write back, and an
        // address with no mapping is not a fault for this instruction when
        // the MMU is off; with it on, `addr` is memory the caller owns.
        unsafe { core::arch::asm!("dc cvac, {}", in(reg) a, options(nostack, preserves_flags)) };
        a += line;
    }
    // SAFETY: a barrier; no other effect.
    unsafe { core::arch::asm!("dsb sy", options(nostack, preserves_flags)) };
}

/// Writes back and then drops the data cache lines that hold `len` bytes
/// from `addr`: what this core wrote reaches memory for a DMA engine to
/// read, and the next read of them comes from memory, where the engine may
/// have written. Harmless with the cache off.
pub fn clean_invalidate(addr: usize, len: usize) {
    if len == 0 {
        return;
    }
    let line = line_size();
    let mut a = addr & !(line - 1);
    let end = addr + len;
    while a < end {
        // SAFETY: as for `clean`; the caller owns the memory, so no other
        // code needs what the lines held beyond what reaches memory.
        unsafe { core::arch::asm!("dc civac, {}", in(reg) a, options(nostack, preserves_flags)) };
        a += line;
    }
    // SAFETY: a barrier; no other effect.
    unsafe { core::arch::asm!("dsb sy", options(nostack, preserves_flags)) };
}

/// The smallest data cache line, from `CTR_EL0`.
fn line_size() -> usize {
    let ctr: u64;
    // SAFETY: reads a read-only ID register.
    unsafe { core::arch::asm!("mrs {}, ctr_el0", out(reg) ctr, options(nomem, nostack)) };
    4 << ((ctr >> 16) & 0xF)
}

/// The current exception level, 1 - 3.
fn current_el() -> u64 {
    let el: u64;
    // SAFETY: reads the current exception level; no side effects.
    unsafe { core::arch::asm!("mrs {}, CurrentEL", out(reg) el, options(nomem, nostack)) };
    (el >> 2) & 3
}

/// The current level's SCTLR.
fn sctlr() -> u64 {
    let v: u64;
    // SAFETY: reads the system control register of the current level.
    unsafe {
        match current_el() {
            3 => core::arch::asm!("mrs {}, sctlr_el3", out(reg) v, options(nomem, nostack)),
            2 => core::arch::asm!("mrs {}, sctlr_el2", out(reg) v, options(nomem, nostack)),
            _ => core::arch::asm!("mrs {}, sctlr_el1", out(reg) v, options(nomem, nostack)),
        }
    }
    v
}

/// Sets `CPUECTLR_EL1.SMPEN`, which the Cortex-A53 needs before its data
/// cache or MMU is turned on. Only EL3 may write it here; below EL3 the
/// firmware that dropped there is expected to have set it.
///
/// # Safety
///
/// Call before the data cache is turned on.
unsafe fn set_smpen() {
    if current_el() != 3 {
        return;
    }
    // SAFETY: an implementation-defined register of the Cortex-A53, which
    // the H618 has; the caller guarantees the cache is off.
    unsafe {
        core::arch::asm!(
            "mrs {t}, s3_1_c15_c2_1",
            "orr {t}, {t}, #(1 << 6)",
            "msr s3_1_c15_c2_1, {t}",
            "isb",
            t = out(reg) _,
            options(nostack)
        );
    }
}

/// Turns the MMU and the data cache off again, first writing back every
/// dirty line, so memory holds what the program wrote: for a program that
/// starts another with the caches off, as boot-select does. The
/// instruction cache stays on. Does nothing if the MMU is off.
pub fn disable() {
    let current = sctlr();
    if current & 1 == 0 {
        return;
    }
    let off = current & !(1 | 1 << 2);
    // SAFETY: the identity map means execution continues unchanged with
    // the MMU off; `by_set_way` turns the cache off and cleans it in one
    // go, so memory is current again before the next memory access.
    unsafe { by_set_way(Some(off)) };
}

/// Walks every data and unified cache, level by level, by set and way.
/// With `None`, invalidates each line, discarding what it holds. With
/// `Some(sctlr)`, first writes `sctlr` (with the data cache off) to the
/// current level's SCTLR, then cleans and invalidates each line, all in
/// one block of registers-only code: once the cache is off, memory may lag
/// behind it until the clean, so no memory access may come in between.
///
/// # Safety
///
/// With `None`, call only with the data cache off and memory current, as
/// a dirty line is lost. With `Some`, `sctlr` must keep the program
/// running (an identity map makes turning the MMU off safe).
unsafe fn by_set_way(disable: Option<u64>) {
    // SAFETY: the caller guarantees the cache is off or turned off here,
    // and, when the lines are only invalidated, that nothing in them is
    // needed. SCTLR is written only at the level the core is at.
    unsafe {
        core::arch::asm!(
            "cbz {off}, 9f",
            "mrs {t}, CurrentEL",
            "cmp {t}, #(3 << 2)",
            "b.ne 10f",
            "msr sctlr_el3, {off}",
            "b 12f",
            "10:",
            "cmp {t}, #(2 << 2)",
            "b.ne 11f",
            "msr sctlr_el2, {off}",
            "b 12f",
            "11:",
            "msr sctlr_el1, {off}",
            "12:",
            "isb",
            "9:",
            "mrs {clidr}, clidr_el1",
            // Twice the level of coherence: the levels to walk.
            "ubfx {loc}, {clidr}, #24, #3",
            "lsl {loc}, {loc}, #1",
            "cbz {loc}, 5f",
            // Twice the level, as CSSELR and DC ISW want it.
            "mov {level}, #0",
            "6:",
            "add {t}, {level}, {level}, lsr #1",
            "lsr {t}, {clidr}, {t}",
            "and {t}, {t}, #7",
            // 2 and above have data: data only, separate, unified.
            "cmp {t}, #2",
            "b.lt 4f",
            "msr csselr_el1, {level}",
            "isb",
            "mrs {ccsidr}, ccsidr_el1",
            // log2 of the line size in bytes.
            "and {shift}, {ccsidr}, #7",
            "add {shift}, {shift}, #4",
            "ubfx {ways}, {ccsidr}, #3, #10",
            // The way index sits in the top bits of a 32-bit operand.
            "clz {wshift}, {ways}",
            "sub {wshift}, {wshift}, #32",
            "ubfx {set}, {ccsidr}, #13, #15",
            "2:",
            "mov {way}, {ways}",
            "3:",
            "lsl {t}, {way}, {wshift}",
            "orr {t}, {t}, {level}",
            "lsl {t2}, {set}, {shift}",
            "orr {t}, {t}, {t2}",
            "cbz {off}, 7f",
            "dc cisw, {t}",
            "b 8f",
            "7:",
            "dc isw, {t}",
            "8:",
            "subs {way}, {way}, #1",
            "b.ge 3b",
            "subs {set}, {set}, #1",
            "b.ge 2b",
            "4:",
            "add {level}, {level}, #2",
            "cmp {loc}, {level}",
            "b.gt 6b",
            "5:",
            "dsb sy",
            "isb",
            clidr = out(reg) _, loc = out(reg) _, level = out(reg) _,
            ccsidr = out(reg) _, shift = out(reg) _, ways = out(reg) _,
            wshift = out(reg) _, set = out(reg) _, way = out(reg) _,
            t = out(reg) _, t2 = out(reg) _, off = in(reg) disable.unwrap_or(0),
            options(nostack)
        );
    }
}
