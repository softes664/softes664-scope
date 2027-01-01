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

/// A signed difference, exact to the ns: `640 ns`, `−12.345 us`, `4.000 120 ms`, `0 ns`. Only
/// a negative value carries a sign.
#[must_use]
pub fn fmt_diff(d_ns: i64) -> String {
    fmt_diff_wide(i128::from(d_ns))
}

/// [`fmt_diff`] of an i128, for the difference of two markers anywhere on the i64 axis.
#[must_use]
pub fn fmt_diff_wide(d_ns: i128) -> String {
    let sign = sign(d_ns < 0);
    let a = d_ns.unsigned_abs();
    if a < 1_000 {
        format!("{sign}{a} ns")
    } else if a < 1_000_000 {
        format!("{sign}{}.{:03} us", a / 1_000, a % 1_000)
    } else {
        let frac = a % 1_000_000;
        format!(
            "{sign}{}.{:03} {:03} ms",
            a / 1_000_000,
            frac / 1_000,
            frac % 1_000
        )
    }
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
    fn diff_formatting_ns_us_ms() {
        assert_eq!(fmt_diff(0), "0 ns");
        assert_eq!(fmt_diff(640), "640 ns");
        assert_eq!(fmt_diff(-999), "\u{2212}999 ns");
        assert_eq!(fmt_diff(1_000), "1.000 us");
        assert_eq!(fmt_diff(-12_345), "\u{2212}12.345 us");
        assert_eq!(fmt_diff(999_999), "999.999 us");
        assert_eq!(fmt_diff(1_000_000), "1.000 000 ms");
        assert_eq!(fmt_diff(4_000_120), "4.000 120 ms");
        assert_eq!(fmt_diff(-5_123_456_789), "\u{2212}5123.456 789 ms");
    }
}
