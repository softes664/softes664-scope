// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Display text shared by the CLI and the GUI.

/// The minus sign of a negative value (U+2212).
pub const MINUS: &str = "\u{2212}";

/// The sign in front of a value: [`MINUS`] when `negative`, else nothing. Only a negative value
/// carries a sign.
#[must_use]
pub fn sign(negative: bool) -> &'static str {
    if negative { MINUS } else { "" }
}

/// Drift with 2 decimals and a U+2212 minus: `−0.16`.
#[must_use]
pub fn fmt_ppm(ppm: f64) -> String {
    let s = format!("{ppm:.2}");
    match s.strip_prefix('-') {
        Some(rest) if rest.chars().any(|c| c != '0' && c != '.') => format!("{MINUS}{rest}"),
        Some(rest) => rest.to_owned(),
        None => s,
    }
}

/// A MAC address as `02:00:00:01:02:20`.
#[must_use]
pub fn fmt_mac(mac: [u8; 6]) -> String {
    mac.map(|b| format!("{b:02x}")).join(":")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sign_is_u2212_for_negative_only() {
        assert_eq!(sign(true), "\u{2212}");
        assert_eq!(sign(false), "");
    }

    #[test]
    fn drift_with_u2212_and_no_negative_zero() {
        assert_eq!(fmt_ppm(-0.16), "\u{2212}0.16");
        assert_eq!(fmt_ppm(0.004), "0.00");
        assert_eq!(fmt_ppm(-0.004), "0.00");
        assert_eq!(fmt_ppm(50.0), "50.00");
    }

    #[test]
    fn mac_is_six_lower_case_hex_pairs() {
        assert_eq!(fmt_mac([0x02, 0, 0, 0x1B, 0xC2, 0x20]), "02:00:00:1b:c2:20");
    }
}
