//! What the host learns from events and received data: TX credits and the
//! firmware's station table.

use super::Wifi;
use super::protocol::{Message, RX_DESCRIPTOR, event, kind};

/// The most stations the host keeps track of.
const MAX_STATIONS: usize = 16;

/// A joined station, from `STA_LUT_INDEX`.
#[derive(Clone, Copy)]
pub(super) struct Station {
    pub(super) mac: [u8; 6],
    pub(super) lut: u8,
    pub(super) ht: bool,
    /// Unicast frames sent on the data channel since the station was added.
    pub(super) sent: u32,
    /// The TIDs a transmit Block Ack session was asked for, one bit each.
    pub(super) tx_ba: u8,
}

/// What the host learns from events and received data: TX credits and the
/// firmware's station table.
pub(super) struct Link {
    pub(super) credits: [u32; 4],
    /// The last ADDBA request not yet answered: TID and LUT index.
    pub(super) addba: Option<(u8, u8)>,
    pub(super) stations: [Option<Station>; MAX_STATIONS],
}

impl Link {
    pub(super) fn note(&mut self, m: &Message<'_>) {
        let p = m.payload();
        match (m.kind, m.id) {
            (kind::EVENT, event::SDIO_FLOWCON) if p.len() >= 4 => {
                if p[..4] == [0; 4] {
                    self.credits = [0; 4];
                } else {
                    self.add_credits(&p[..4]);
                }
            }
            (kind::EVENT, event::STA_LUT_INDEX) if p.len() >= 9 => {
                let lut = p[2];
                let mut mac = [0u8; 6];
                mac.copy_from_slice(&p[3..9]);
                self.stations.iter_mut().for_each(|s| {
                    if s.is_some_and(|s| s.mac == mac || s.lut == lut) {
                        *s = None;
                    }
                });
                // 1 add, 2 update; 0 delete. Either restarts the count of
                // frames sent (docs/uwe5622-protocol.md section 11.8.8).
                if p[1] != 0
                    && let Some(free) = self.stations.iter_mut().find(|s| s.is_none())
                {
                    *free = Some(Station {
                        mac,
                        lut,
                        ht: p.get(9) == Some(&1),
                        sent: 0,
                        tx_ba: 0,
                    });
                }
            }
            (kind::EVENT, event::BA) if p.len() >= 3 && p[0] == 0 => {
                self.addba = Some((p[1], p[2]));
            }
            // Once per bus packet, from the first descriptor only, on any
            // Wi-Fi channel (section 11.8.4).
            (kind::RX_DATA, _) if m.bytes.len() >= RX_DESCRIPTOR => {
                self.add_credits(&m.bytes[24..28]);
            }
            _ => {}
        }
    }

    fn add_credits(&mut self, added: &[u8]) {
        for (count, &n) in self.credits.iter_mut().zip(added) {
            *count += u32::from(n);
        }
    }
}

impl Link {
    pub(super) const fn new() -> Self {
        Self {
            credits: [0; 4],
            addba: None,
            stations: [None; MAX_STATIONS],
        }
    }
}

impl Wifi {
    /// The LUT index of the station with address `mac`, if it is joined.
    #[must_use]
    pub fn station_lut(&self, mac: [u8; 6]) -> Option<u8> {
        self.link
            .stations
            .iter()
            .flatten()
            .find(|s| s.mac == mac)
            .map(|s| s.lut)
    }

    /// The address of the station with LUT index `lut`, if it is joined.
    #[must_use]
    pub fn station_mac(&self, lut: u8) -> Option<[u8; 6]> {
        self.link
            .stations
            .iter()
            .flatten()
            .find(|s| s.lut == lut)
            .map(|s| s.mac)
    }

    /// TX credits left in each color.
    #[must_use]
    pub fn credits(&self) -> [u32; 4] {
        self.link.credits
    }
}
