//! Running embassy on the H618: a time driver on the Arm generic timer and
//! an executor that sleeps between wakes. The critical section comes from
//! the `critical-section` feature, which this one turns on.
//!
//! ```ignore
//! sunxi_hal::entry!(main);
//!
//! fn main() -> ! {
//!     sunxi_hal::embassy::run(|spawner| spawner.spawn(app().unwrap()))
//! }
//!
//! #[embassy_executor::task]
//! async fn app() {
//!     embassy_time::Timer::after_millis(500).await;
//! }
//! ```
//!
//! The executor polls ready tasks, wakes the timers that have expired, and
//! if nothing woke meanwhile, arms the Secure physical timer for the next
//! one and waits for an interrupt (`wfi`). Any interrupt wakes it: the
//! timer's, or a driver's whose handler wakes a task. Time runs in
//! microseconds (`embassy-time`'s 1 MHz tick), as on the Raspberry Pi in
//! rpi-hal, so a program builds for both boards with the same tick rate.
//!
//! The same shape as rpi-hal's `embassy` module, which has the Pi's system
//! timer where this has the generic timer and the GIC.

use crate::{irq, mmu, timer};
use core::{
    arch::asm,
    cell::RefCell,
    sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering},
    task::Waker,
};
use critical_section::Mutex;
use embassy_executor::{Spawner, raw};
use embassy_time_queue_utils::Queue;

/// Set when a task is woken, from a task or an interrupt handler; cleared
/// before each poll.
static PENDED: AtomicBool = AtomicBool::new(false);

struct WfiPender;

embassy_executor::pender_impl!(WfiPender);

impl embassy_executor::pender::Pender for WfiPender {
    fn pend(_context: *mut ()) {
        // An interrupt handler that pends has already ended `wfi`; a task
        // that pends runs before the loop sleeps, which sees the flag.
        PENDED.store(true, Ordering::Release);
    }
}

/// Times the executor went to sleep, and the microseconds it spent asleep.
static SLEEPS: AtomicU32 = AtomicU32::new(0);
static ASLEEP_US: AtomicU64 = AtomicU64::new(0);

/// How many times the executor has slept, and for how many microseconds in
/// all: idle time, as a share of [`timer::now_us`] elapsed.
#[must_use]
pub fn idle_stats() -> (u32, u64) {
    (
        SLEEPS.load(Ordering::Relaxed),
        ASLEEP_US.load(Ordering::Relaxed),
    )
}

/// Runs the embassy executor on this core. `init` spawns the first tasks.
/// Turns the MMU and caches on ([`mmu::enable`]): the executor's atomics
/// are exclusive loads and stores, which fault on the Device memory the
/// core sees with the MMU off. Sets up the timer ([`timer::init`]) and
/// interrupts ([`irq::init`]), and takes the Secure physical timer.
#[allow(unsafe_code)]
pub fn run(init: impl FnOnce(Spawner)) -> ! {
    static mut EXECUTOR: Option<raw::Executor> = None;
    mmu::enable();
    let slot = &raw mut EXECUTOR;
    // SAFETY: `run` never returns, so it is entered once and the executor
    // lives as long as the program; nothing else names `EXECUTOR`.
    let slot = unsafe { &mut *slot };
    let executor = slot.insert(raw::Executor::new(core::ptr::null_mut()));

    timer::init();
    timer::clear_alarm();
    irq::set_handler(irq::Interrupt::SecurePhysicalTimer, timer::clear_alarm);
    irq::enable(irq::Interrupt::SecurePhysicalTimer);
    irq::init();

    init(executor.spawner());
    loop {
        PENDED.store(false, Ordering::Release);
        // SAFETY: polled from this one place, never reentrantly.
        unsafe { executor.poll() };
        let next = DRIVER.wake_expired();

        // Sleep unless something woke: with interrupts masked, so a wake
        // between the check and `wfi` still ends it (`wfi` returns for a
        // pending interrupt even while masked), then unmasked to run the
        // handler.
        // SAFETY: masks and unmasks IRQs on this core only.
        unsafe { asm!("msr daifset, #2", options(nostack, preserves_flags)) };
        if !PENDED.load(Ordering::Acquire) {
            if next != u64::MAX {
                timer::set_alarm(next);
            }
            let start = timer::now_us();
            // SAFETY: waits for an interrupt; changes no state.
            unsafe { asm!("wfi", options(nostack, preserves_flags)) };
            SLEEPS.fetch_add(1, Ordering::Relaxed);
            ASLEEP_US.fetch_add(timer::now_us() - start, Ordering::Relaxed);
        }
        // SAFETY: as above.
        unsafe { asm!("msr daifclr, #2", options(nostack, preserves_flags)) };
    }
}

struct TimeDriver {
    queue: Mutex<RefCell<Queue>>,
}

impl TimeDriver {
    /// Wakes the timers that have expired, and returns when the next one is
    /// due (`u64::MAX`: none).
    fn wake_expired(&self) -> u64 {
        critical_section::with(|cs| {
            self.queue
                .borrow_ref_mut(cs)
                .next_expiration(timer::now_us())
        })
    }
}

impl embassy_time_driver::Driver for TimeDriver {
    fn now(&self) -> u64 {
        timer::now_us()
    }

    fn schedule_wake(&self, at: u64, waker: &Waker) {
        critical_section::with(|cs| {
            self.queue.borrow_ref_mut(cs).schedule_wake(at, waker);
        });
    }
}

embassy_time_driver::time_driver_impl!(static DRIVER: TimeDriver = TimeDriver {
    queue: Mutex::new(RefCell::new(Queue::new())),
});
