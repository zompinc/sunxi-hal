//! Dumps the USB0 (MUSB) controller as the boot ROM's FEL mode leaves it:
//! its clocks and resets in the CCU, the controller's common and endpoint
//! registers, and the port (PHY) registers after them. FEL runs USB0 as a
//! device the PC has enumerated, so this shows a working device setup.
//! Skips 0x00-0x3F: the endpoint FIFOs, where a read takes data out.

#![no_std]
#![no_main]

use core::fmt::Write;
use sunxi_hal::uart::Uart0;

sunxi_hal::entry!(main);

const CCU: usize = 0x0300_1000;
const USB0: usize = 0x0510_0000;

#[allow(unsafe_code)]
fn read(addr: usize) -> u32 {
    // SAFETY: a register read of the CCU or USB0, outside the FIFOs.
    unsafe { core::ptr::read_volatile(addr as *const u32) }
}

fn dump(uart: &mut Uart0, from: usize, to: usize) {
    let mut addr = from;
    while addr < to {
        write!(uart, "{addr:08x}:").ok();
        for i in 0..4 {
            write!(uart, " {:08x}", read(addr + 4 * i)).ok();
        }
        writeln!(uart).ok();
        addr += 16;
    }
}

fn main() -> ! {
    let mut uart = Uart0::new(115_200);
    writeln!(uart, "\nsunxi-hal {} musb-probe", env!("FIRMWARE_VERSION")).ok();
    writeln!(
        uart,
        "USB0_CLK_REG {:08x}  USB_BGR_REG {:08x}",
        read(CCU + 0xA70),
        read(CCU + 0xA8C)
    )
    .ok();
    dump(&mut uart, USB0 + 0x40, USB0 + 0x100);
    dump(&mut uart, USB0 + 0x400, USB0 + 0x480);
    // Each endpoint's indexed registers: INDEX is the byte at 0x42.
    for ep in 0..6u8 {
        #[allow(unsafe_code)]
        // SAFETY: selects which endpoint the indexed registers show.
        unsafe {
            core::ptr::write_volatile((USB0 + 0x42) as *mut u8, ep);
        }
        write!(uart, "ep{ep} ").ok();
        dump(&mut uart, USB0 + 0x80, USB0 + 0xA0);
    }
    writeln!(uart, "musb-probe done").ok();
    loop {
        uart.poll_reset_request();
    }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    loop {
        core::hint::spin_loop();
    }
}
