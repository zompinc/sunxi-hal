//! Bringing the Wi-Fi side up and starting an access point
//! (docs/uwe5622-protocol.md sections 11.4 and 11.5).

use super::protocol::{HEADER_LEN, MAX_COMMAND, Message, command, mode};
use super::{Error, Wifi};
use crate::wifi_ini;

/// What `GET_INFO` reports that the AP path needs.
#[derive(Clone, Copy, Debug, Default)]
pub struct Info {
    /// Chip model.
    pub chip_model: u32,
    /// Chip version.
    pub chip_version: u32,
    /// Firmware version.
    pub fw_version: u32,
    /// Supported standards; bit 0 is 802.11d.
    pub fw_std: u32,
    /// Capabilities; bit 3 is AP SME.
    pub fw_capa: u32,
    /// The most stations an AP takes.
    pub max_ap_assoc_sta: u8,
    /// HT Capabilities Info.
    pub ht_cap_info: u16,
    /// A-MPDU parameters.
    pub ampdu_para: u16,
    /// Supported MCS set.
    pub ht_mcs_set: [u8; 16],
    /// The chip's MAC address.
    pub mac: [u8; 6],
    /// 0 if TX data needs credits.
    pub credit_capa: u8,
}

impl Info {
    /// True if the firmware handles authentication and association itself.
    #[must_use]
    pub fn ap_sme(&self) -> bool {
        self.fw_capa & (1 << 3) != 0
    }
}

impl Wifi {
    /// `SYNC_VERSION` with the version table Linux sends. Returns the
    /// firmware's main version and its table.
    ///
    /// # Errors
    ///
    /// See [`Wifi::command`].
    pub async fn sync_version(
        &mut self,
        on_other: impl FnMut(Message<'_>),
    ) -> Result<(u32, [u8; 256]), Error> {
        let mut payload = [0u8; 260];
        payload[..4].copy_from_slice(&1u32.to_le_bytes());
        let table = &mut payload[4..];
        let known = [
            0..=41,
            56..=80,
            84..=84,
            0x80..=0x86,
            0x88..=0x89,
            0xA0..=0xA1,
            0xB0..=0xB3,
            0xE0..=0xE0,
            0xF2..=0xF8,
        ];
        for range in known {
            for id in range {
                table[id] = 1;
            }
        }
        let mut reply = [0u8; 260];
        let (_, body) = self
            .command(0, command::SYNC_VERSION, &payload, &mut reply, on_other)
            .await?;
        if body.len() < 260 {
            return Err(Error::Short(command::SYNC_VERSION));
        }
        let main = u32::from_le_bytes([body[0], body[1], body[2], body[3]]);
        let mut theirs = [0u8; 256];
        theirs.copy_from_slice(&body[4..260]);
        Ok((main, theirs))
    }

    /// `DOWNLOAD_INI` for each section of `ini`; section 3 only if it has
    /// values.
    ///
    /// # Errors
    ///
    /// See [`Wifi::command`], and [`Error::Status`] if the firmware rejected
    /// a section's CRC, number or length (status -9, -10 or -11).
    pub async fn download_ini(
        &mut self,
        ini: &wifi_ini::Ini,
        mut on_other: impl FnMut(Message<'_>),
    ) -> Result<(), Error> {
        let sections: [(u8, &[u8]); 3] =
            [(1, &ini.section1), (2, &ini.section2), (3, ini.section3())];
        for (number, data) in sections {
            if data.is_empty() {
                continue;
            }
            let mut payload = [0u8; 4 + wifi_ini::SECTION3_MAX + 2];
            let n = data.len();
            payload[0] = number;
            payload[4..4 + n].copy_from_slice(data);
            payload[4 + n..6 + n].copy_from_slice(&wifi_ini::crc16(data).to_le_bytes());
            let mut reply = [0u8; 16];
            self.command(
                0,
                command::DOWNLOAD_INI,
                &payload[..6 + n],
                &mut reply,
                &mut on_other,
            )
            .await?;
            if matches!(self.last_status, -11..=-9) {
                return Err(Error::Status(command::DOWNLOAD_INI, self.last_status));
            }
        }
        Ok(())
    }

    /// `GET_INFO`, telling the firmware the host pads TX data descriptors.
    ///
    /// # Errors
    ///
    /// See [`Wifi::command`], or [`Error::Short`] if the reply lacks the
    /// MAC address and credit mode.
    pub async fn get_info(&mut self, on_other: impl FnMut(Message<'_>)) -> Result<Info, Error> {
        // TLV type 1 (4-byte alignment) 1, and a zero byte, exactly as
        // Armbian's Linux sends it on this board (docs/uwe5622-protocol.md
        // section 11.4.3).
        let payload = [1, 0, 1, 0, 1, 0];
        let mut reply = [0u8; 256];
        let (_, b) = self
            .command(0, command::GET_INFO, &payload, &mut reply, on_other)
            .await?;
        if b.len() < 83 {
            return Err(Error::Short(command::GET_INFO));
        }
        let word = |at: usize| u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]);
        let mut info = Info {
            chip_model: word(0),
            chip_version: word(4),
            fw_version: word(8),
            fw_std: word(12),
            fw_capa: word(16),
            max_ap_assoc_sta: b[20],
            ht_cap_info: u16::from_le_bytes([b[24], b[25]]),
            ampdu_para: u16::from_le_bytes([b[26], b[27]]),
            credit_capa: b[82],
            ..Info::default()
        };
        info.ht_mcs_set.copy_from_slice(&b[28..44]);
        info.mac.copy_from_slice(&b[76..82]);
        Ok(info)
    }

    /// `SET_REGDOM` with `country` and `rules`, each (start kHz, end kHz,
    /// maximum bandwidth kHz, antenna gain mBi, EIRP mBm, flags, CAC ms).
    ///
    /// # Errors
    ///
    /// See [`Wifi::command`].
    pub async fn set_regdom(
        &mut self,
        country: [u8; 2],
        rules: &[[u32; 7]],
        on_other: impl FnMut(Message<'_>),
    ) -> Result<(), Error> {
        let mut payload = [0u8; 8 + 28 * 16];
        if rules.len() > 16 {
            return Err(Error::TooLong);
        }
        let count = u32::try_from(rules.len()).map_err(|_| Error::TooLong)?;
        payload[..4].copy_from_slice(&count.to_le_bytes());
        payload[4..6].copy_from_slice(&country);
        for (i, rule) in rules.iter().enumerate() {
            for (j, word) in rule.iter().enumerate() {
                let at = 8 + 28 * i + 4 * j;
                payload[at..at + 4].copy_from_slice(&word.to_le_bytes());
            }
        }
        let mut reply = [0u8; 16];
        self.command(
            0,
            command::SET_REGDOM,
            &payload[..8 + 28 * rules.len()],
            &mut reply,
            on_other,
        )
        .await?;
        Ok(())
    }

    /// `OPEN` an interface of `mode` with address `mac`; returns the context
    /// ID the firmware gave it.
    ///
    /// # Errors
    ///
    /// See [`Wifi::command`].
    pub async fn open(
        &mut self,
        mode: u8,
        mac: [u8; 6],
        on_other: impl FnMut(Message<'_>),
    ) -> Result<u8, Error> {
        let mut payload = [0u8; 8];
        payload[0] = mode;
        payload[2..8].copy_from_slice(&mac);
        let mut reply = [0u8; 16];
        let (ctx, _) = self
            .command(0, command::OPEN, &payload, &mut reply, on_other)
            .await?;
        Ok(ctx)
    }

    /// Opens the access point interface with address `mac`; returns its
    /// context ID. Like Linux, it first opens a station interface and closes
    /// it again: without that the firmware faults (MPU fault) after some
    /// dozens of frames on the data channel (docs/uwe5622-protocol.md
    /// section 11.4.5).
    ///
    /// # Errors
    ///
    /// See [`Wifi::command`].
    pub async fn open_ap(
        &mut self,
        mac: [u8; 6],
        mut on_other: impl FnMut(Message<'_>),
    ) -> Result<u8, Error> {
        let station = self.open(mode::STATION, mac, &mut on_other).await?;
        self.close(station, mode::STATION, &mut on_other).await?;
        self.open(mode::AP, mac, on_other).await
    }

    /// `CLOSE` interface `ctx`, opened in `mode`. The reply is ignored, as
    /// Linux does.
    ///
    /// # Errors
    ///
    /// See [`Wifi::command`].
    pub async fn close(
        &mut self,
        ctx: u8,
        mode: u8,
        on_other: impl FnMut(Message<'_>),
    ) -> Result<(), Error> {
        let mut reply = [0u8; 16];
        self.command(ctx, command::CLOSE, &[mode], &mut reply, on_other)
            .await?;
        Ok(())
    }

    /// `START_AP` on interface `ctx` from a beacon `template` (see
    /// [`beacon`]).
    ///
    /// # Errors
    ///
    /// See [`Wifi::command`].
    pub async fn start_ap(
        &mut self,
        ctx: u8,
        template: &[u8],
        on_other: impl FnMut(Message<'_>),
    ) -> Result<(), Error> {
        let mut payload = [0u8; MAX_COMMAND - HEADER_LEN];
        let n = template.len();
        if 2 + n > payload.len() {
            return Err(Error::TooLong);
        }
        payload[..2].copy_from_slice(&u16::try_from(n).map_err(|_| Error::TooLong)?.to_le_bytes());
        payload[2..2 + n].copy_from_slice(template);
        let mut reply = [0u8; 16];
        self.command(
            ctx,
            command::START_AP,
            &payload[..2 + n],
            &mut reply,
            on_other,
        )
        .await?;
        Ok(())
    }

    /// Runs the bring-up of docs/uwe5622-protocol.md section 11.4 up to an
    /// interface: `SYNC_VERSION`, `DOWNLOAD_INI` with `ini`, `GET_INFO`, then
    /// `SET_REGDOM` with `rules` for `country` if the firmware does 802.11d.
    ///
    /// # Errors
    ///
    /// See [`Wifi::command`] and [`Wifi::download_ini`].
    pub async fn bring_up(
        &mut self,
        ini: &wifi_ini::Ini,
        country: [u8; 2],
        rules: &[[u32; 7]],
        mut on_other: impl FnMut(Message<'_>),
    ) -> Result<Info, Error> {
        self.sync_version(&mut on_other).await?;
        self.download_ini(ini, &mut on_other).await?;
        let info = self.get_info(&mut on_other).await?;
        if info.fw_std & 1 != 0 {
            self.set_regdom(country, rules, &mut on_other).await?;
        }
        Ok(info)
    }
}

/// Builds an AP's beacon template for `START_AP`: SSID `ssid` (visible),
/// address `mac`, `channel`, beacon interval 100 TU. On 2.4 GHz (channels
/// 1 - 14) it offers 802.11b and 802.11g rates; on 5 GHz (36 and up) the
/// OFDM rates, with no ERP element. The firmware adds 802.11n and 802.11ac
/// itself: stations join at HT or VHT rates. With an `rsn` element (such as
/// [`wpa2::RSN_ELEMENT`](crate::wpa2::RSN_ELEMENT)) the network is
/// protected: the Privacy bit is set and the element goes in the tail;
/// without one it is open. Returns the template's length in `out`.
///
/// # Panics
///
/// If `ssid` is longer than 32 bytes, `rsn` longer than 64, or `out`
/// shorter than 192 bytes.
pub fn beacon(out: &mut [u8], mac: [u8; 6], ssid: &[u8], channel: u8, rsn: Option<&[u8]>) -> usize {
    assert!(ssid.len() <= 32 && rsn.is_none_or(|r| r.len() <= 64) && out.len() >= 192);
    let mut n = 0;
    let mut put = |bytes: &[u8]| {
        out[n..n + bytes.len()].copy_from_slice(bytes);
        n += bytes.len();
    };
    // Frame control (beacon), duration, DA, SA, BSSID, sequence control.
    put(&[0x80, 0x00, 0x00, 0x00]);
    put(&[0xFF; 6]);
    put(&mac);
    put(&mac);
    put(&[0, 0]);
    // Timestamp (the firmware fills it in), interval 100 TU, capability:
    // ESS, short preamble, short slot time, and Privacy with RSN.
    put(&[0; 8]);
    put(&100u16.to_le_bytes());
    let five = channel >= 36;
    let privacy = if rsn.is_some() { 0x0010 } else { 0 };
    // Short preamble only on 2.4 GHz, where 802.11b stations may be.
    let preamble = if five { 0 } else { 0x0020 };
    put(&(0x0401u16 | preamble | privacy).to_le_bytes());
    // SSID, with the hidden-SSID byte (0: visible) counted in its length.
    #[expect(clippy::cast_possible_truncation, reason = "at most 32, checked")]
    put(&[0, ssid.len() as u8 + 1]);
    put(ssid);
    put(&[0]);
    if five {
        // Supported rates: 6, 12 and 24 Mb/s basic; 9, 18, 36, 48, 54.
        put(&[1, 8, 0x8C, 0x12, 0x98, 0x24, 0xB0, 0x48, 0x60, 0x6C]);
    } else {
        // Supported rates: 1, 2, 5.5 and 11 Mb/s basic; 6, 9, 12, 18.
        put(&[1, 8, 0x82, 0x84, 0x8B, 0x96, 0x0C, 0x12, 0x18, 0x24]);
    }
    // DS Parameter Set, TIM (DTIM count 0, period 1), and on 2.4 GHz ERP.
    put(&[3, 1, channel]);
    put(&[5, 4, 0, 1, 0, 0]);
    if !five {
        put(&[42, 1, 0]);
    }
    // RSN, in element ID order.
    if let Some(rsn) = rsn {
        put(rsn);
    }
    if !five {
        // Extended supported rates: 24, 36, 48, 54.
        put(&[50, 4, 0x30, 0x48, 0x60, 0x6C]);
    }
    n
}
