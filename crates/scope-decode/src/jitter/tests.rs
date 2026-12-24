// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! J on tables of a few VLs, on both sides of its bound (HLR-CFG-027).

use super::*;
use crate::table::{DIR_RX, DIR_TX, NETWORK_A, NETWORK_B, decode};

const TX100: &[u8] = include_bytes!("../../../../tests/data/tx_100.table.bin");

/// The networks of a VL on both.
const BOTH: u8 = NETWORK_A | NETWORK_B;

/// `tx_100`'s table at 100 Mb/s with the VLs `vls`, each its Lmax, direction and networks, in place
/// of its own.
fn table(vls: &[(u16, u8, u8)]) -> Table {
    let mut t = decode(TX100).unwrap().table;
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

#[test]
fn j_counts_the_transmit_vls_of_the_network() {
    let t = table(&[
        (100, DIR_TX, NETWORK_A),
        (200, DIR_TX, NETWORK_B),
        (300, DIR_TX, BOTH),
        (400, DIR_RX, BOTH),
        (500, 0, BOTH),
    ]);
    assert_eq!(jitter_ns(&t, NETWORK_A), Some(40_000 + (120 + 320) * 80));
    assert_eq!(jitter_ns(&t, NETWORK_B), Some(40_000 + (220 + 320) * 80));
}

#[test]
fn j_at_each_speed_is_rounded_down_once_after_the_sum() {
    let mut t = table(&[(64, DIR_TX, BOTH), (64, DIR_TX, BOTH)]);
    // 168 bytes; at 11 Mb/s 122 181.8 ns, where each VL alone has 61 090.9.
    for (speed_mbps, want) in [
        (10, Some(174_400)),
        (100, Some(53_440)),
        (1000, Some(41_344)),
        (11, Some(162_181)),
        (0, None),
    ] {
        t.speed_mbps = speed_mbps;
        assert_eq!(jitter_ns(&t, NETWORK_A), want, "{speed_mbps}");
    }
}

#[test]
fn j_is_at_most_500_us() {
    // 460 000 ns are 5750 bytes at 100 Mb/s: three VLs of 1518 + 20 and one of 1136.
    let with = |last| {
        let long = (1518, DIR_TX, NETWORK_A);
        let t = table(&[long, long, long, (last, DIR_TX, NETWORK_A)]);
        jitter_ns(&t, NETWORK_A)
    };
    assert_eq!(with(1115), Some(499_920));
    assert_eq!(with(1116), Some(500_000));
    assert_eq!(with(1117), Some(500_000));
    // The most a table can hold.
    let mut full = table(&vec![(u16::MAX, DIR_TX, BOTH); usize::from(u16::MAX)]);
    full.speed_mbps = 1;
    assert_eq!(jitter_ns(&full, NETWORK_A), Some(500_000));
}
