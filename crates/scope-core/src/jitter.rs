// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The allowed jitter of an End System: how long after its slot a frame may start.
//!
//! ARINC 664 P7, 3.2.4.3: at most 40 us plus the time that one frame of every transmit VL, each of
//! its Lmax and 20 bytes more, takes at the speed of the link, and at most 500 us.

use scope_decode::jitter::jitter_ns;

use crate::frame::Net;
use crate::table::Table;

/// The allowed jitter of `table`'s End System on `net`, ns; `None` when the table gives no speed.
///
/// The VLs that count are those it transmits on `net`.
#[must_use]
pub fn allowed_jitter_ns(table: &Table, net: Net) -> Option<i64> {
    jitter_ns(table, net.bit())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::table::{DIR_TX, NETWORK_A, NETWORK_B, VlDef, parse};

    const TX100: &[u8] = include_bytes!("../../../tests/data/tx_100.table.bin");
    const BOTH: u8 = NETWORK_A | NETWORK_B;

    /// `tx_100`'s table with the VLs `(lmax, dir, networks)` in place of its own.
    fn table(vls: &[(u16, u8, u8)]) -> Table {
        let mut t = parse(TX100).unwrap();
        let vl = t.vls[0];
        t.vls = vls
            .iter()
            .map(|&(lmax, dir, networks)| VlDef {
                lmax,
                dir,
                networks,
                ..vl
            })
            .collect();
        t
    }

    /// The limits of A and B.
    fn limits(t: &Table) -> [Option<i64>; 2] {
        [Net::A, Net::B].map(|net| allowed_jitter_ns(t, net))
    }

    #[test]
    fn tx_100() {
        let t = parse(TX100).unwrap();
        // 40 us and (148 + 276 + 1538) bytes of 80 ns
        assert_eq!(allowed_jitter_ns(&t, Net::A), Some(196_960));
    }

    #[test]
    fn a_vl_counts_on_each_network_it_is_sent_on() {
        let vls = [
            (100, DIR_TX, NETWORK_A),
            (200, DIR_TX, NETWORK_B),
            (300, DIR_TX, BOTH),
        ];
        let want = [40_000 + 440 * 80, 40_000 + 540 * 80].map(Some);
        assert_eq!(limits(&table(&vls)), want);
        assert_eq!(limits(&table(&vls[..1])), [Some(49_600), Some(40_000)]);
    }
}
