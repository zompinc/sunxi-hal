//! The UWE5622's Wi-Fi access point through embassy-net, as the Android
//! Auto app will use it: the access point and throughput ports of
//! `sunxi_hal_firmware::net_test`, with the driver's counters on the
//! console.
//!
//! sunxi-run must put the firmware and the Wi-Fi `.ini` file in DRAM:
//!
//! ```text
//! cargo run --release --bin wifi-net -- \
//!     --data 0x41000000=artifacts/uwe5622/wcnmodem.bin \
//!     --data 0x41200000=artifacts/uwe5622/wifi_2355b001_1ant.ini
//! ```

#![no_std]
#![no_main]

use core::fmt::Write;

use embassy_executor::Spawner;
use sunxi_hal::{embassy, uart::Uart0, uwe5622_net, watchdog};
use sunxi_hal_firmware::net_test;

sunxi_hal::entry!(main);

fn main() -> ! {
    let mut uart = Uart0::new(115_200);
    writeln!(
        uart,
        "
sunxi-hal {} wifi-net",
        env!("FIRMWARE_VERSION")
    )
    .ok();
    net_test::load_flash_files(&mut uart);
    watchdog::start(16_000);
    embassy::run(|spawner| {
        spawner.spawn(console().unwrap());
        spawner.spawn(start(spawner).unwrap());
    })
}

/// Logs the driver's counters and how idle the core was.
#[embassy_executor::task]
async fn console() -> ! {
    net_test::console(|uart, idle| {
        let s = uwe5622_net::stats();
        writeln!(
            uart,
            "rx {} (dropped {}) tx {} (dropped {}) handshakes {} rejected {} failures {} polls {} ({} us) idle {}%",
            s.rx,
            s.rx_dropped,
            s.tx,
            s.tx_dropped,
            s.handshakes,
            s.rejected,
            s.failures,
            s.polls,
            s.poll_us,
            idle
        )
        .ok();
    })
    .await
}

#[embassy_executor::task]
async fn start(spawner: Spawner) {
    let (device, runner) = uwe5622_net::new(net_test::state(), net_test::config());
    net_test::serve(spawner, device, runner).await;
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    let mut uart = Uart0::steal();
    writeln!(uart, "PANIC: {info}").ok();
    loop {
        uart.poll_reset_request();
    }
}
