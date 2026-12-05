//! Builds the UWE5622's Bluetooth vendor-init payloads from its `.ini`
//! files (`bt_configure_pskey.ini` and `bt_configure_rf.ini`), as
//! docs/uwe5622-protocol.md sections 8.7 to 8.9 describe.
//!
//! Each line is `key = value, value, ...`, values decimal or `0x` hex;
//! lines starting with `#` are comments. The payload order and the width
//! of each value come from the tables here, not from the file.

/// One field of a payload: its key, how many values, and bytes per value.
#[derive(Clone, Copy, Debug)]
struct Field {
    key: &'static str,
    count: usize,
    width: usize,
    /// The fewest values the file may give; the rest are zero.
    min: usize,
}

const fn field(key: &'static str, count: usize, width: usize) -> Field {
    Field {
        key,
        count,
        width,
        min: count,
    }
}

/// Bytes in the PSKEY payload (vendor command 0xFCA0).
pub const PSKEY_LEN: usize = 176;
/// Bytes in the RF payload (vendor command 0xFCA2).
pub const RF_LEN: usize = 252;
/// Where the BD address goes in the PSKEY payload.
const PSKEY_BD_ADDR: usize = 20;
/// A stand-in key for the BD address, which comes from the caller.
const BD_ADDR: &str = "";

const PSKEY: &[Field] = &[
    field("device_class", 1, 4),
    field("feature_set", 16, 1),
    field(BD_ADDR, 6, 1),
    field("comp_id", 1, 2),
    field("g_sys_uart0_communication_supported", 1, 1),
    field("cp2_log_mode", 1, 1),
    field("LogLevel", 1, 1),
    field("g_central_or_perpheral", 1, 1),
    field("Log_BitMask", 1, 2),
    field("super_ssp_enable", 1, 1),
    field("common_rfu_b3", 1, 1),
    field("common_rfu_w", 2, 4),
    field("le_rfu_w", 2, 4),
    field("lmp_rfu_w", 2, 4),
    field("lc_rfu_w", 2, 4),
    field("g_wbs_nv_117", 1, 2),
    field("g_wbs_nv_118", 1, 2),
    field("g_nbv_nv_117", 1, 2),
    field("g_nbv_nv_118", 1, 2),
    field("g_sys_sco_transmit_mode", 1, 1),
    field("audio_rfu_b1", 1, 1),
    field("audio_rfu_b2", 1, 1),
    field("audio_rfu_b3", 1, 1),
    field("audio_rfu_w", 2, 4),
    field("g_sys_sleep_in_standby_supported", 1, 1),
    field("g_sys_sleep_master_supported", 1, 1),
    field("g_sys_sleep_slave_supported", 1, 1),
    field("power_rfu_b1", 1, 1),
    field("power_rfu_w", 2, 4),
    field("win_ext", 1, 4),
    field("edr_tx_edr_delay", 1, 1),
    field("edr_rx_edr_delay", 1, 1),
    field("tx_delay", 1, 1),
    field("rx_delay", 1, 1),
    field("bb_rfu_w", 2, 4),
    field("agc_mode", 1, 1),
    field("diff_or_eq", 1, 1),
    field("ramp_mode", 1, 1),
    field("modem_rfu_b1", 1, 1),
    field("modem_rfu_w", 2, 4),
    field("BQB_BitMask_1", 1, 4),
    field("BQB_BitMask_2", 1, 4),
    field("bt_coex_threshold", 8, 2),
    Field {
        key: "other_rfu_w",
        count: 6,
        width: 4,
        min: 2,
    },
];

const RF: &[Field] = &[
    field("g_GainValue_A", 6, 2),
    field("g_ClassicPowerValue_A", 10, 2),
    field("g_LEPowerValue_A", 16, 2),
    field("g_BRChannelpwrvalue_A", 8, 2),
    field("g_EDRChannelpwrvalue_A", 8, 2),
    field("g_LEChannelpwrvalue_A", 8, 2),
    field("g_GainValue_B", 6, 2),
    field("g_ClassicPowerValue_B", 10, 2),
    field("g_LEPowerValue_B", 16, 2),
    field("g_BRChannelpwrvalue_B", 8, 2),
    field("g_EDRChannelpwrvalue_B", 8, 2),
    field("g_LEChannelpwrvalue_B", 8, 2),
    field("LE_fix_powerword", 1, 2),
    field("Classic_pc_by_channel", 1, 1),
    field("LE_pc_by_channel", 1, 1),
    field("RF_switch_mode", 1, 1),
    field("Data_Capture_Mode", 1, 1),
    field("Analog_IQ_Debug_Mode", 1, 1),
    field("RF_common_rfu_b3", 1, 1),
    field("RF_common_rfu_w", 5, 4),
];

/// Why a payload could not be built.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// A key the payload needs is not in the file.
    Missing(&'static str),
    /// A key has too few or too many values.
    Count(&'static str),
    /// A value is not a number, or too large for its field.
    Value(&'static str),
}

/// The PSKEY payload from `bt_configure_pskey.ini`'s text, with `bd_addr`
/// (least significant byte first) in place of the file's address.
///
/// # Errors
///
/// See [`Error`].
pub fn pskey(ini: &str, bd_addr: [u8; 6]) -> Result<[u8; PSKEY_LEN], Error> {
    let mut out = [0u8; PSKEY_LEN];
    build(ini, PSKEY, &mut out)?;
    out[PSKEY_BD_ADDR..PSKEY_BD_ADDR + 6].copy_from_slice(&bd_addr);
    Ok(out)
}

/// The RF payload from `bt_configure_rf.ini`'s text.
///
/// # Errors
///
/// See [`Error`].
pub fn rf(ini: &str) -> Result<[u8; RF_LEN], Error> {
    let mut out = [0u8; RF_LEN];
    build(ini, RF, &mut out)?;
    Ok(out)
}

fn build(ini: &str, fields: &[Field], out: &mut [u8]) -> Result<(), Error> {
    let mut at = 0;
    for field in fields {
        let size = field.count * field.width;
        if field.key != BD_ADDR {
            let values = find(ini, field.key).ok_or(Error::Missing(field.key))?;
            let mut n = 0;
            for value in values.split(',') {
                if n == field.count {
                    return Err(Error::Count(field.key));
                }
                let value = parse(value.trim()).ok_or(Error::Value(field.key))?;
                let bytes = value.to_le_bytes();
                if bytes[field.width..].iter().any(|&b| b != 0) {
                    return Err(Error::Value(field.key));
                }
                let start = at + n * field.width;
                out[start..start + field.width].copy_from_slice(&bytes[..field.width]);
                n += 1;
            }
            if n < field.min {
                return Err(Error::Count(field.key));
            }
        }
        at += size;
    }
    debug_assert_eq!(at, out.len());
    Ok(())
}

/// The text after `=` on the line for `key`.
fn find<'a>(ini: &'a str, key: &str) -> Option<&'a str> {
    ini.lines().find_map(|line| {
        let line = line.trim();
        if line.starts_with('#') {
            return None;
        }
        let (k, values) = line.split_once('=')?;
        (k.trim() == key).then_some(values)
    })
}

fn parse(s: &str) -> Option<u64> {
    match s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        Some(hex) => u64::from_str_radix(hex, 16).ok(),
        None => s.parse().ok(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tables_add_up() {
        let total = |fields: &[Field]| fields.iter().map(|f| f.count * f.width).sum::<usize>();
        assert_eq!(total(PSKEY), PSKEY_LEN);
        assert_eq!(total(RF), RF_LEN);
    }

    #[test]
    fn values_land_little_endian() {
        let ini = "# comment\nRF_common_rfu_w = 0x01020304, 5,6 ,7,8\n";
        let mut out = [0u8; 20];
        build(ini, &[field("RF_common_rfu_w", 5, 4)], &mut out).unwrap();
        assert_eq!(&out[..8], &[4, 3, 2, 1, 5, 0, 0, 0]);
    }

    #[test]
    fn checks_counts_and_widths() {
        let one = |ini: &str| build(ini, &[field("k", 2, 1)], &mut [0u8; 2]);
        assert_eq!(one("k = 1"), Err(Error::Count("k")));
        assert_eq!(one("k = 1, 2, 3"), Err(Error::Count("k")));
        assert_eq!(one("k = 1, 256"), Err(Error::Value("k")));
        assert_eq!(one("x = 1, 2"), Err(Error::Missing("k")));
        assert_eq!(one("k= 1,0xff"), Ok(()));
    }
}
