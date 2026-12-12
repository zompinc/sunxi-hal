//! The SID: the SoC's eFuse block, and what is derived from its chip ID.

use sha2::{Digest as _, Sha256};

/// The 16-byte chip ID, at the start of the SID's eFuse area.
const CHIP_ID: usize = 0x0300_6200;

/// The SoC's 16-byte chip ID, unique to each chip.
#[must_use]
pub fn chip_id() -> [u8; 16] {
    let mut id = [0u8; 16];
    for (i, word) in id.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        *word = crate::mmio::read(CHIP_ID + 4 * i).to_le_bytes();
    }
    id
}

/// The Bluetooth address Linux gives this board: SHA-256 of the chip ID,
/// digest bytes 6 to 11 as the printed address. Returned least significant
/// byte first, as HCI wants it.
#[must_use]
pub fn bd_addr() -> [u8; 6] {
    let digest = Sha256::digest(chip_id());
    core::array::from_fn(|i| digest[11 - i])
}
