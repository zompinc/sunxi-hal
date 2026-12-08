//! Random numbers from the Crypto Engine's true random number generator
//! (TRNG), for keys, nonces and seeds.
//!
//! The Crypto Engine (CE) takes work as a task descriptor in memory: the
//! algorithm, and where its input and output are. For the TRNG there is no
//! input; each task writes a multiple of 32 bytes (8 words) of noise to its
//! output. This module runs one task at a time on channel 0 and waits for it
//! by polling, so it needs neither interrupts nor an executor.
//!
//! Programs here run in the secure world (EL3), so they use the CE's secure
//! interface, `CE_S`. The engine reads the descriptor and writes the output
//! by DMA, so both are cleaned from and invalidated in the data cache around
//! each task (see [`mmu`]).

#![allow(unsafe_code)]

use crate::{ccu, mmio, mmu, timer};

/// The CE's secure interface.
const BASE: usize = 0x0190_4800;
/// Task descriptor address.
const TDA: usize = BASE;
/// Interrupt enable, one bit per channel.
const ICR: usize = BASE + 0x08;
/// Task end, one bit per channel; write 1 to clear.
const ISR: usize = BASE + 0x0C;
/// Task load: the algorithm in bits 14:8, and bit 0 to start.
const TLR: usize = BASE + 0x10;
/// Errors, a byte per channel; write 1 to clear.
const ESR: usize = BASE + 0x18;

/// The TRNG's algorithm number, in the descriptor and in `TLR`.
const TRNG: u32 = 0x1C;
/// The descriptor's "interrupt enable" bit, which also makes the task set
/// its bit in `ISR`.
const TASK_IRQ: u32 = 1 << 31;
/// Bytes each task writes: a multiple of the TRNG's 32-byte output.
const LENGTH: u32 = 64;
const CHUNK: usize = LENGTH as usize;
/// How long a task may take; one takes about 0.93 ms.
const TIMEOUT_US: u64 = 10_000;

/// A task descriptor, as the CE reads it: 44 words.
#[repr(C)]
struct Descriptor {
    /// The channel, 0 - 3.
    channel: u32,
    common: u32,
    symmetric: u32,
    asymmetric: u32,
    key: u32,
    iv: u32,
    ctr: u32,
    /// For the TRNG, the number of bytes to write.
    length: u32,
    /// Eight (address, size in words) pairs each.
    src: [[u32; 2]; 8],
    dst: [[u32; 2]; 8],
    next: u32,
    reserved: [u32; 3],
}

/// The memory the CE reads and writes for one task, aligned to cache lines
/// so that cleaning and invalidating it touches nothing else.
#[repr(C, align(64))]
struct Task {
    descriptor: Descriptor,
    output: Output,
}

#[repr(C, align(64))]
struct Output([u8; CHUNK]);

/// A failed TRNG task.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// The engine reported an error: channel 0's byte of `CE_ESR`.
    Engine(u8),
    /// The task did not finish in time.
    Timeout,
}

/// The Crypto Engine's TRNG.
pub struct Trng {
    _private: (),
}

impl Trng {
    /// Turns the Crypto Engine's clocks on and takes it out of reset.
    #[must_use]
    pub fn new() -> Self {
        ccu::enable_ce();
        mmio::write(ICR, 1);
        Self { _private: () }
    }

    /// Fills `dest` with random bytes.
    ///
    /// # Errors
    ///
    /// If the engine reports an error or a task does not finish.
    pub fn fill_bytes(&mut self, dest: &mut [u8]) -> Result<(), Error> {
        let mut task = Task {
            descriptor: Descriptor {
                channel: 0,
                common: TASK_IRQ | TRNG,
                symmetric: 0,
                asymmetric: 0,
                key: 0,
                iv: 0,
                ctr: 0,
                length: 0,
                src: [[0; 2]; 8],
                dst: [[0; 2]; 8],
                next: 0,
                reserved: [0; 3],
            },
            output: Output([0; CHUNK]),
        };
        for chunk in dest.chunks_mut(CHUNK) {
            run(&mut task)?;
            chunk.copy_from_slice(&task.output.0[..chunk.len()]);
        }
        // Leave no copy of the bytes behind on the stack.
        for b in &mut task.output.0 {
            // SAFETY: a valid, aligned reference to a byte of `task`.
            unsafe { core::ptr::write_volatile(b, 0) };
        }
        Ok(())
    }

    /// 32 random bytes, as a seed for another generator or a key.
    ///
    /// # Errors
    ///
    /// As for [`fill_bytes`](Self::fill_bytes).
    pub fn seed(&mut self) -> Result<[u8; 32], Error> {
        let mut seed = [0; 32];
        self.fill_bytes(&mut seed)?;
        Ok(seed)
    }
}

impl Default for Trng {
    fn default() -> Self {
        Self::new()
    }
}

/// Runs one TRNG task, filling `task.output`.
fn run(task: &mut Task) -> Result<(), Error> {
    let out = task.output.0.as_ptr() as usize;
    let d = &mut task.descriptor;
    d.length = LENGTH;
    d.dst[0] = [address(out), LENGTH / 4];
    let at = core::ptr::from_ref(task) as usize;
    // Write the descriptor to memory, and drop any lines of the output
    // so that later reads come from what the engine wrote.
    mmu::clean_invalidate(at, size_of::<Task>());

    mmio::write(ISR, 1);
    mmio::write(ESR, 0xFF);
    mmio::write(TDA, address(at));
    let start = timer::now_us();
    while mmio::read(TLR) & 1 != 0 {
        if timer::now_us() - start > TIMEOUT_US {
            return Err(Error::Timeout);
        }
    }
    mmio::write(TLR, TRNG << 8 | 1);
    let result = loop {
        let errors = mmio::read(ESR).to_le_bytes()[0];
        if errors != 0 {
            break Err(Error::Engine(errors));
        }
        if mmio::read(ISR) & 1 != 0 {
            break Ok(());
        }
        if timer::now_us() - start > TIMEOUT_US {
            break Err(Error::Timeout);
        }
    };
    mmio::write(ISR, 1);
    mmio::write(ESR, 0xFF);
    // The core may have fetched lines of the output speculatively while
    // the engine wrote it.
    mmu::clean_invalidate(out, CHUNK);
    result
}

/// `addr` as the CE takes it, in descriptors and in `CE_TDA`: in words, the
/// physical address divided by 4 (the manual's "word address"; the byte
/// address leaves the task hanging). With the identity map the physical
/// address is `addr`.
fn address(addr: usize) -> u32 {
    debug_assert!(addr.is_multiple_of(4));
    u32::try_from(addr >> 2).expect("the CE reaches only the low 16 GiB")
}
