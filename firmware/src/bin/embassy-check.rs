//! Checks embassy on the board: interrupts through the GIC, the time driver
//! on the generic timer, and the executor sleeping between wakes. Two tasks
//! wait on timers side by side; each wake prints how late it came, and the
//! summary prints the worst lateness and the share of time spent asleep.

#![no_std]
#![no_main]

use core::fmt::Write;
use embassy_time::{Duration, Instant, Timer};
use sunxi_hal::{embassy, timer, uart::Uart0, watchdog};

sunxi_hal::entry!(main);

/// How long the check runs.
const RUN: Duration = Duration::from_secs(3);

fn main() -> ! {
    let mut uart = Uart0::new(115_200);
    writeln!(
        uart,
        "\nsunxi-hal {} embassy-check: EL{}, {} GIC lines",
        env!("FIRMWARE_VERSION"),
        timer::current_el(),
        sunxi_hal::irq::lines()
    )
    .ok();
    embassy::run(|spawner| {
        spawner.spawn(ticker(100).unwrap());
        spawner.spawn(ticker(37).unwrap());
        spawner.spawn(summary().unwrap());
    })
}

/// Waits `period_ms` at a time and records how late each wake is.
#[embassy_executor::task(pool_size = 2)]
async fn ticker(period_ms: u64) {
    let start = Instant::now();
    let mut due = start;
    let mut worst_us = 0;
    let mut wakes = 0u32;
    while due - start < RUN {
        due += Duration::from_millis(period_ms);
        Timer::at(due).await;
        worst_us = worst_us.max((Instant::now() - due).as_micros());
        wakes += 1;
    }
    let mut uart = Uart0::steal();
    writeln!(
        uart,
        "ticker {period_ms} ms: {wakes} wakes, latest {worst_us} us late"
    )
    .ok();
}

/// Prints how much of the run the executor slept, then resets into FEL.
#[embassy_executor::task]
async fn summary() {
    let start = Instant::now();
    Timer::after(RUN + Duration::from_millis(200)).await;
    let (sleeps, asleep_us) = embassy::idle_stats();
    let elapsed = (Instant::now() - start).as_micros();
    let mut uart = Uart0::steal();
    writeln!(
        uart,
        "slept {sleeps} times, {}% of {elapsed} us\nembassy-check done",
        asleep_us * 100 / elapsed
    )
    .ok();
    watchdog::reset();
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    let mut uart = Uart0::steal();
    writeln!(uart, "PANIC: {info}").ok();
    loop {
        uart.poll_reset_request();
    }
}
