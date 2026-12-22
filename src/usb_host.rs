//! USB1, the board's host-only USB-C port, for a USB host driver: the
//! clocks, resets and PHY of HCI1, and what its controllers need from the
//! board ([`Registers`], [`Uncached`] memory for their descriptors and
//! buffers, and a [`Clock`]). The drivers are `usb-host`'s: with the
//! `usb-host` feature these implement its traits, so
//! `usb_host::ehci::Controller::start` and `usb_host::ohci::Controller::start`
//! take them as their `Parts`.
//!
//! HCI1 is an EHCI (high speed) and an OHCI (full and low speed) sharing
//! one port and one PHY (H616 manual, 9.5). [`power_up`] leaves the port
//! with the OHCI (`CONFIGFLAG` 0); a started EHCI takes it, and hands a
//! full- or low-speed device back to the OHCI. The port's 5 V is always on,
//! from the board's supply.

#![allow(unsafe_code)]

use core::ptr;
use core::sync::atomic::{AtomicBool, Ordering};

use crate::{ccu, mmio, mmu, timer};

/// HCI1's EHCI registers (EHCI 1.0); the OHCI's, the HCI interface and
/// the PHY control follow in the same block.
pub const EHCI1: usize = 0x0520_0000;
/// HCI1's OHCI registers (OHCI 1.0a).
pub const OHCI1: usize = EHCI1 + 0x400;
/// The EHCI's Configured Flag: 0 routes the port to the OHCI.
const CONFIGFLAG: usize = EHCI1 + 0x50;
/// HCI interface register (`USB_CTRL`, 9.5.6.1).
const USB_CTRL: usize = EHCI1 + 0x800;
/// UTMI rather than ULPI to the PHY.
const ULPI_BYPASS: u32 = 1;
/// AHB bursts: INCR16, INCR8 and INCR4, started on aligned addresses.
const BURSTS: u32 = 0b1111 << 8;
/// PHY control register (9.5.6.2).
const PHY_CTRL: usize = EHCI1 + 0x810;
/// Powers the PHY down while set, as it is from reset.
const SIDDQ: u32 = 1 << 3;

/// USB1 clocks (3.3.5.101): the OHCI's 12 MHz, the PHY's reset and its
/// clock, and the 12 MHz source.
const USB1_CLK_REG: usize = ccu::BASE + 0xA74;
const OHCI_12M: u32 = 1 << 31;
const PHY_RESET: u32 = 1 << 30;
const PHY_CLOCK: u32 = 1 << 29;
/// The OHCI's 12 MHz divided from the 24 MHz crystal (01), which needs no
/// PLL.
const OHCI_12M_SOURCE: u32 = 0b11 << 24;
const OHCI_12M_FROM_24M: u32 = 0b01 << 24;
/// USB2 clocks (3.3.5.102), laid out as USB1's. HCI1's EHCI never runs
/// its schedules (`USBSTS` stays clear) unless PHY2 is out of reset,
/// clocked and out of power-down as well: found on the board, not in the
/// manual. FEL leaves PHY2 on, a boot from SPI flash doesn't.
const USB2_CLK_REG: usize = ccu::BASE + 0xA78;
/// PHY2's control, in HCI2's block; it takes writes only while HCI2's
/// EHCI bus clock is on, and reads back 0.
const PHY2_CTRL: usize = 0x0531_0810;
/// The USB bus gates and resets (3.3.5.104): HCI1's EHCI and OHCI.
const USB_BGR_REG: usize = ccu::BASE + 0xA8C;
const EHCI1_RESET: u32 = 1 << 21;
const OHCI1_RESET: u32 = 1 << 17;
const EHCI1_GATE: u32 = 1 << 5;
const OHCI1_GATE: u32 = 1 << 1;
const EHCI2_GATE: u32 = 1 << 6;

/// Turns HCI1 on: clocks, resets, the PHY, and the port routed to the
/// OHCI. The OHCI then reads `HcRevision` 0x10, in its reset state, for a
/// driver to start.
pub fn power_up() {
    mmio::modify(USB_BGR_REG, EHCI1_RESET | OHCI1_RESET, 0);
    mmio::modify(
        USB1_CLK_REG,
        OHCI_12M_SOURCE,
        OHCI_12M | PHY_CLOCK | OHCI_12M_FROM_24M,
    );
    mmio::modify(USB1_CLK_REG, 0, PHY_RESET);
    mmio::modify(USB2_CLK_REG, 0, PHY_CLOCK | PHY_RESET);
    // HCI2's bus clock only long enough to write PHY2's control; FEL may
    // have it on already.
    let hci2 = mmio::read(USB_BGR_REG) & EHCI2_GATE;
    mmio::modify(USB_BGR_REG, 0, EHCI2_GATE);
    mmio::modify(PHY2_CTRL, SIDDQ, 0);
    mmio::modify(USB_BGR_REG, EHCI2_GATE, hci2);
    mmio::modify(USB_BGR_REG, 0, EHCI1_GATE | OHCI1_GATE);
    timer::delay_us(10);
    mmio::modify(USB_BGR_REG, 0, EHCI1_RESET | OHCI1_RESET);
    mmio::modify(USB_CTRL, 0, ULPI_BYPASS | BURSTS);
    mmio::modify(PHY_CTRL, SIDDQ, 0);
    mmio::write(CONFIGFLAG, 0);
    timer::delay_us(10);
}

/// Turns HCI1 off again, PHY first: the port loses its device. Leaves
/// PHY2 on, which FEL may be relying on.
pub fn power_down() {
    mmio::modify(PHY_CTRL, 0, SIDDQ);
    mmio::modify(USB_BGR_REG, EHCI1_RESET | OHCI1_RESET, 0);
    mmio::modify(USB_BGR_REG, EHCI1_GATE | OHCI1_GATE, 0);
    mmio::modify(USB1_CLK_REG, OHCI_12M | PHY_CLOCK | PHY_RESET, 0);
}

/// One of HCI1's controllers' registers, by byte offset from its base.
#[derive(Debug)]
pub struct Registers {
    base: usize,
}

impl Registers {
    /// The EHCI's, after [`power_up`].
    #[must_use]
    pub const fn ehci() -> Self {
        Self { base: EHCI1 }
    }

    /// The OHCI's, after [`power_up`].
    #[must_use]
    pub const fn ohci() -> Self {
        Self { base: OHCI1 }
    }

    /// The register at `offset`.
    #[must_use]
    pub fn read32(&self, offset: u32) -> u32 {
        mmio::read(self.base + offset as usize)
    }

    /// Writes the register at `offset`.
    pub fn write32(&mut self, offset: u32, value: u32) {
        mmio::write(self.base + offset as usize, value);
    }
}

/// Whether [`Uncached::take`] has handed out the window.
static TAKEN: AtomicBool = AtomicBool::new(false);

/// Memory a DMA engine and this core share: [`mmu::UNCACHED`], which is
/// never cached, so neither side needs the other to clean or invalidate.
/// Offsets count from its start, which is 2 MiB aligned. Device addresses
/// are physical, the same as this core's.
#[derive(Debug)]
pub struct Uncached {
    len: usize,
}

impl Uncached {
    /// The first `len` bytes of the window (at most
    /// [`mmu::UNCACHED_LEN`]), zeroed; `None` once taken, until dropped.
    #[must_use]
    pub fn take(len: usize) -> Option<Self> {
        if len > mmu::UNCACHED_LEN || TAKEN.swap(true, Ordering::Acquire) {
            return None;
        }
        let mut area = Self { len };
        for offset in (0..len).step_by(4) {
            area.write32(offset, 0);
        }
        Some(area)
    }

    /// Its length.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.len
    }

    /// Whether it is empty.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    fn at(&self, offset: usize, size: usize) -> usize {
        assert!(
            offset + size <= self.len && offset.is_multiple_of(size),
            "outside the uncached area, or misaligned"
        );
        mmu::UNCACHED + offset
    }

    /// The word at `offset`.
    #[must_use]
    pub fn read32(&self, offset: usize) -> u32 {
        // SAFETY: `at` keeps the address inside the window, aligned, and
        // the window is DRAM this value owns (`TAKEN`).
        unsafe { ptr::read_volatile(self.at(offset, 4) as *const u32) }
    }

    /// Writes the word at `offset`.
    pub fn write32(&mut self, offset: usize, value: u32) {
        // SAFETY: as for `read32`.
        unsafe { ptr::write_volatile(self.at(offset, 4) as *mut u32, value) }
    }

    /// The byte at `offset`.
    #[must_use]
    pub fn read8(&self, offset: usize) -> u8 {
        // SAFETY: as for `read32`.
        unsafe { ptr::read_volatile(self.at(offset, 1) as *const u8) }
    }

    /// Writes the byte at `offset`.
    pub fn write8(&mut self, offset: usize, value: u8) {
        // SAFETY: as for `read32`.
        unsafe { ptr::write_volatile(self.at(offset, 1) as *mut u8, value) }
    }

    /// The address a DMA engine uses for `offset`.
    #[must_use]
    pub fn device_address(&self, offset: usize) -> Option<u32> {
        (offset < self.len)
            .then(|| u32::try_from(mmu::UNCACHED + offset).ok())
            .flatten()
    }

    /// Orders this core's accesses before and after: what it wrote
    /// reaches memory before a register write tells the engine to look.
    pub fn barrier(&self) {
        // SAFETY: a barrier; no other effect.
        unsafe {
            core::arch::asm!("dsb sy", options(nostack, preserves_flags));
        }
    }
}

impl Drop for Uncached {
    fn drop(&mut self) {
        TAKEN.store(false, Ordering::Release);
    }
}

/// Time for a driver, from the system timer.
#[derive(Debug, Default)]
pub struct Clock;

impl Clock {
    /// Nanoseconds since boot.
    #[must_use]
    pub fn now_nanos(&self) -> u64 {
        timer::now_us() * 1000
    }

    /// Waits at least `nanos`.
    pub fn sleep_nanos(&mut self, nanos: u64) {
        timer::delay_us(nanos.div_ceil(1000));
    }
}

#[cfg(feature = "usb-host")]
impl ::usb_host::Registers for Registers {
    fn read32(&self, offset: u32) -> u32 {
        Registers::read32(self, offset)
    }

    fn write32(&mut self, offset: u32, value: u32) {
        Registers::write32(self, offset, value);
    }
}

#[cfg(feature = "usb-host")]
impl ::usb_host::Dma for Uncached {
    fn len(&self) -> usize {
        Uncached::len(self)
    }

    fn read32(&self, offset: usize) -> u32 {
        Uncached::read32(self, offset)
    }

    fn write32(&mut self, offset: usize, value: u32) {
        Uncached::write32(self, offset, value);
    }

    fn read8(&self, offset: usize) -> u8 {
        Uncached::read8(self, offset)
    }

    fn write8(&mut self, offset: usize, value: u8) {
        Uncached::write8(self, offset, value);
    }

    fn device_address(&self, offset: usize) -> Option<u32> {
        Uncached::device_address(self, offset)
    }

    fn barrier(&self) {
        Uncached::barrier(self);
    }
}

#[cfg(feature = "usb-host")]
impl ::usb_host::Clock for Clock {
    fn now_nanos(&self) -> u64 {
        Clock::now_nanos(self)
    }

    fn sleep_nanos(&mut self, nanos: u64) {
        Clock::sleep_nanos(self, nanos);
    }
}
