// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The jitter an End System may add to its frames on a network, from the configuration table: J,
//! how late a frame may start after its schedule entry (HLR-CFG-027).

use crate::table::{Table, VlDef};

/// The part of J that does not depend on the VLs, ns (HLR-CFG-027).
const JITTER_FIXED_NS: i64 = 40_000;
/// The largest J, ns (HLR-CFG-027).
pub const JITTER_MOST_NS: i64 = 500_000;
/// Bytes a frame takes on the wire beyond its Lmax (HLR-CFG-027).
const WIRE_OVERHEAD_BYTES: i64 = 20;
/// ns a byte takes at 1 Mb/s (HLR-CFG-027).
const NS_PER_BYTE_AT_1_MBPS: i64 = 8_000;

/// J of `table`'s End System on `network` ([`NETWORK_A`](crate::table::NETWORK_A) or
/// [`NETWORK_B`](crate::table::NETWORK_B)), ns (HLR-CFG-027): 40 000 plus the time of one frame of
/// every transmit VL of the network, each of its Lmax and 20 bytes more, rounded down after the
/// sum, and at most 500 000. `None` when the table gives the speed 0.
#[must_use]
pub fn jitter_ns(table: &Table, network: u8) -> Option<i64> {
    // A table counts its VLs in 16 bits: the sum stays below 2^33, its product below 2^46.
    let bytes = transmit_vls(table, network).fold(0_i64, |sum, v| {
        sum.saturating_add(i64::from(v.lmax))
            .saturating_add(WIRE_OVERHEAD_BYTES)
    });
    let frames_ns = bytes
        .saturating_mul(NS_PER_BYTE_AT_1_MBPS)
        .checked_div(i64::from(table.speed_mbps))?;
    Some(
        JITTER_FIXED_NS
            .saturating_add(frames_ns)
            .min(JITTER_MOST_NS),
    )
}

/// The transmit VLs of `table` on `network`.
fn transmit_vls(table: &Table, network: u8) -> impl Iterator<Item = &VlDef> {
    table.vls.iter().filter(move |v| v.transmits_on(network))
}

#[cfg(test)]
mod tests;
