// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Time a frame takes on the wire.
//!
//! On the wire a frame takes preamble + SFD (8 B), the captured bytes (no FCS), the FCS (4 B)
//! and the inter-frame gap (12 B). At 10/100/1000 Mb/s one byte takes 800/80/8 ns, so the
//! result is exact.

/// Preamble and start-of-frame delimiter, bytes.
pub const PREAMBLE_BYTES: i64 = 8;
/// Frame check sequence, bytes (not in the capture).
#[expect(
    clippy::cast_possible_wrap,
    reason = "the decoder's FCS length, 4, as the i64 of the wire arithmetic"
)]
pub const FCS_BYTES: i64 = scope_decode::frame::FCS_BYTES as i64;
/// Inter-frame gap, bytes.
pub const IFG_BYTES: i64 = 12;

/// Bytes on the wire for a frame with `captured` bytes: preamble + captured + FCS + IFG.
#[must_use]
pub fn wire_bytes(captured: u16) -> i64 {
    PREAMBLE_BYTES + i64::from(captured) + FCS_BYTES + IFG_BYTES
}

/// Wire time in ns of a frame with `captured` bytes at `speed_mbps`; `None` when the speed is
/// unknown (or 0).
#[must_use]
pub fn wire_ns(captured: u16, speed_mbps: Option<u32>) -> Option<i64> {
    match speed_mbps {
        Some(s) if s > 0 => Some(wire_bytes(captured) * 8_000 / i64::from(s)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wire_bytes_adds_preamble_fcs_ifg() {
        assert_eq!(wire_bytes(60), 84);
        assert_eq!(wire_bytes(1514), 1538);
    }

    #[test]
    fn wire_ns_at_100_mbps() {
        assert_eq!(wire_ns(60, Some(100)), Some(6_720));
        assert_eq!(wire_ns(1514, Some(100)), Some(123_040));
    }

    #[test]
    fn wire_ns_at_10_mbps_is_ten_times() {
        assert_eq!(wire_ns(60, Some(10)), Some(67_200));
        assert_eq!(wire_ns(1514, Some(10)), Some(1_230_400));
    }

    #[test]
    fn wire_ns_at_1000_mbps() {
        assert_eq!(wire_ns(60, Some(1000)), Some(672));
    }

    #[test]
    fn wire_ns_unknown_speed_is_none() {
        assert_eq!(wire_ns(60, None), None);
        assert_eq!(wire_ns(60, Some(0)), None);
    }
}
