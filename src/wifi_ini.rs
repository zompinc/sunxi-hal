//! Builds the UWE5622's Wi-Fi calibration payloads from the board's
//! `wifi_<chip id>_<antennas>ant.ini`, as docs/uwe5622-protocol.md section
//! 11.4.2 describes: three sections, each sent with `DOWNLOAD_INI`.
//!
//! The file is lines of `key = value, value ...`. A key alone decides where
//! its values go; keys this table does not know, `[...]` headers and keys
//! the file leaves out are ignored, leaving zeros.

/// Bytes in download section 1.
pub const SECTION1_LEN: usize = 328;
/// Bytes in download section 2.
pub const SECTION2_LEN: usize = 1464;
/// The most bytes download section 3 may have.
pub const SECTION3_MAX: usize = 1500;

/// Where a key's values go: section, byte offset, how many, bytes each.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Field {
    section: u8,
    offset: usize,
    count: usize,
    width: usize,
}

/// Section 1's keys with a fixed place.
const SECTION1: &[(&str, usize, usize, usize)] = &[
    ("Major", 0, 1, 2),
    ("Minor", 2, 1, 2),
    ("Calib_Bypass", 4, 1, 2),
    ("TxChain_Mask", 6, 1, 1),
    ("RxChain_Mask", 7, 1, 1),
    ("DPD_LUT_idx", 8, 8, 1),
    ("TPC_Goal_Chain0", 16, 8, 2),
    ("TPC_Goal_Chain1", 32, 8, 2),
    ("2G_Channel_Chain0", 112, 14, 1),
    ("2G_Channel_Chain1", 126, 14, 1),
    ("5G_Channel_Chain0", 140, 25, 1),
    ("5G_Channel_Chain1", 165, 25, 1),
    ("11b_Power", 192, 4, 1),
    ("11ag_Power", 196, 8, 1),
    ("11n_Power", 204, 17, 1),
    ("11ac_Power", 221, 20, 1),
    ("Green_WIFI_offset", 244, 1, 1),
    ("HT40_Power_offset", 245, 1, 1),
    ("VHT40_Power_offset", 246, 1, 1),
    ("VHT80_Power_offset", 247, 1, 1),
    ("SAR_Power_offset", 248, 1, 1),
    ("Mean_Power_offset", 249, 1, 1),
    ("TPC_mode", 250, 1, 1),
    ("MAGIC_word", 251, 1, 1),
    ("reg_domain1", 252, 1, 4),
    ("reg_domain2", 256, 1, 4),
    ("BW20M", 260, 39, 1),
    ("BW40M", 299, 21, 1),
    ("BW80M", 320, 6, 1),
];

/// Section 2's keys with a fixed place, before the coexistence words.
const SECTION2: &[(&str, usize, usize, usize)] = &[
    ("DFS_switch", 1248, 1, 1),
    ("power_save_switch", 1249, 1, 1),
    ("ex-Fem_and_ex-LNA_param_setup", 1250, 1, 1),
    ("rssi_report_diff", 1251, 1, 1),
    ("address", 1252, 16, 4),
    ("value", 1316, 16, 4),
];

/// Section 2's coexistence words, one u32 each from offset 1380.
const COEXISTENCE: &[&str] = &[
    "bt_performance_cfg0",
    "bt_performance_cfg1",
    "wifi_performance_cfg0",
    "wifi_performance_cfg2",
    "strategy_cfg0",
    "strategy_cfg1",
    "strategy_cfg2",
    "compatibility_cfg0",
    "compatibility_cfg1",
    "ant_cfg0",
    "ant_cfg1",
    "isolation_cfg0",
    "isolation_cfg1",
    "reserved_cfg0",
    "reserved_cfg1",
    "reserved_cfg2",
    "reserved_cfg3",
    "reserved_cfg4",
    "reserved_cfg5",
    "reserved_cfg6",
    "reserved_cfg7",
];

/// The channels of the TX scale rows `Chain0_<ch>` and `Chain1_<ch>`, in
/// row order.
const SCALE_CHANNELS: [u8; 39] = [
    1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 36, 40, 44, 48, 52, 56, 60, 64, 100, 104, 108,
    112, 116, 120, 124, 128, 132, 136, 140, 144, 149, 153, 157, 161, 165,
];

/// The three download sections.
pub struct Ini {
    /// Section 1: calibration and power.
    pub section1: [u8; SECTION1_LEN],
    /// Section 2: TX scale, switches and coexistence.
    pub section2: [u8; SECTION2_LEN],
    section3: [u8; SECTION3_MAX],
    section3_len: usize,
}

impl Ini {
    /// Section 3 (the `rf_config` values); empty if the file has none, in
    /// which case it is not sent.
    #[must_use]
    pub fn section3(&self) -> &[u8] {
        &self.section3[..self.section3_len]
    }
}

/// Parses the `.ini` file's text into the three sections.
#[must_use]
pub fn parse(ini: &str) -> Ini {
    let mut out = Ini {
        section1: [0; SECTION1_LEN],
        section2: [0; SECTION2_LEN],
        section3: [0; SECTION3_MAX],
        section3_len: 0,
    };
    for line in ini.split(['\r', '\n', '\0']) {
        if line.len() < 5 {
            continue;
        }
        let line = line.split('#').next().unwrap_or_default();
        let Some((key, values)) = split_key(line) else {
            continue;
        };
        let values = values
            .split([',', ' ', '\t'])
            .filter(|v| !v.is_empty())
            .map(parse_c_integer);
        if key == "rf_config" {
            let mut n = 0;
            for value in values.take(SECTION3_MAX) {
                // Each value is one byte; C stores the low byte.
                out.section3[n] = value.unwrap_or(0).to_le_bytes()[0];
                n += 1;
            }
            out.section3_len = n;
            continue;
        }
        let Some(field) = field(key) else {
            continue;
        };
        let target: &mut [u8] = match field.section {
            1 => &mut out.section1,
            _ => &mut out.section2,
        };
        for (i, value) in values.take(field.count).enumerate() {
            let at = field.offset + i * field.width;
            let bytes = value.unwrap_or(0).to_le_bytes();
            target[at..at + field.width].copy_from_slice(&bytes[..field.width]);
        }
    }
    out
}

/// The key and the text after `=`, if the line starts with a key.
fn split_key(line: &str) -> Option<(&str, &str)> {
    let line = line.trim_start();
    let first = line.chars().next()?;
    if !(first.is_ascii_alphanumeric() || first == '_') {
        return None;
    }
    let end = line
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-'))
        .unwrap_or(line.len());
    let (key, rest) = line.split_at(end);
    let values = rest.trim_start().strip_prefix('=')?;
    Some((key, values))
}

fn field(key: &str) -> Option<Field> {
    let fixed = |section, table: &[(&str, usize, usize, usize)]| {
        table
            .iter()
            .find(|f| f.0 == key)
            .map(|&(_, offset, count, width)| Field {
                section,
                offset,
                count,
                width,
            })
    };
    if let Some(f) = fixed(1, SECTION1).or_else(|| fixed(2, SECTION2)) {
        return Some(f);
    }
    if let Some(i) = COEXISTENCE.iter().position(|&k| k == key) {
        return Some(Field {
            section: 2,
            offset: 1380 + 4 * i,
            count: 1,
            width: 4,
        });
    }
    for (chain, lut_base, scale_base) in [("Chain0_", 48, 0), ("Chain1_", 80, 624)] {
        let Some(rest) = key.strip_prefix(chain) else {
            continue;
        };
        if let Some(n) = rest.strip_prefix("LUT_") {
            let n: usize = n.parse().ok().filter(|&n| n < 8)?;
            return Some(Field {
                section: 1,
                offset: lut_base + 4 * n,
                count: 4,
                width: 1,
            });
        }
        let channel: u8 = rest.parse().ok()?;
        let row = SCALE_CHANNELS.iter().position(|&c| c == channel)?;
        return Some(Field {
            section: 2,
            offset: scale_base + 16 * row,
            count: 16,
            width: 1,
        });
    }
    None
}

/// A value as C's `strtol` with base 0 reads it: decimal, `0x` hex, or
/// octal after a leading `0`, with an optional sign.
fn parse_c_integer(s: &str) -> Option<i64> {
    let (negative, s) = match s.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, s.strip_prefix('+').unwrap_or(s)),
    };
    let value = if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        i64::from_str_radix(hex, 16).ok()?
    } else if s.len() > 1 && s.starts_with('0') {
        i64::from_str_radix(&s[1..], 8).ok()?
    } else {
        s.parse().ok()?
    };
    Some(if negative { -value } else { value })
}

/// CRC-16/MODBUS (reflected polynomial 0xA001, initial value 0xFFFF, no
/// final XOR), which `DOWNLOAD_INI` puts after each section.
#[must_use]
pub fn crc16(data: &[u8]) -> u16 {
    let mut crc = 0xFFFF_u16;
    for &byte in data {
        crc ^= u16::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xA001
            } else {
                crc >> 1
            };
        }
    }
    crc
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc_check_value() {
        assert_eq!(crc16(b"123456789"), 0x4B37);
    }

    #[test]
    fn fixed_tables_fit() {
        for &(key, offset, count, width) in SECTION1 {
            assert!(offset + count * width <= SECTION1_LEN, "{key}");
        }
        for &(key, offset, count, width) in SECTION2 {
            assert!(offset + count * width <= SECTION2_LEN, "{key}");
        }
        assert_eq!(1380 + 4 * COEXISTENCE.len(), SECTION2_LEN);
        assert_eq!(624 + 16 * SCALE_CHANNELS.len(), 1248);
    }

    #[test]
    fn values_land_where_the_spec_says() {
        let ini = "[Section 1: Version]\n\
                   Major = 0x0102\n\
                   Chain1_LUT_7 = 1,2,-3,4\n\
                   2G_Channel_Chain0 = -1, 010 # octal 8\n\
                   Chain1_165 = 9\n\
                   wifi_performance_cfg2 = 0x11223344\n\
                   ex-Fem_and_ex-LNA_param_setup = 7\n\
                   rf_config = 0xAA,0x55\n\
                   x=1\n";
        let out = parse(ini);
        assert_eq!(&out.section1[0..2], &[0x02, 0x01]);
        assert_eq!(&out.section1[108..112], &[1, 2, 0xFD, 4]);
        assert_eq!(&out.section1[112..114], &[0xFF, 8]);
        assert_eq!(out.section2[624 + 16 * 38], 9);
        assert_eq!(&out.section2[1392..1396], &[0x44, 0x33, 0x22, 0x11]);
        assert_eq!(out.section2[1250], 7);
        assert_eq!(out.section3(), &[0xAA, 0x55]);
    }
}
