// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! J, Ls and the entry distance (TOR-TXCAP-098, HLR-CFG-027) on the `tx_100` table and on tables of
//! a few VLs, on both sides of each bound.

use scope_decode::table::{ACT_TX, DIR_RX, DIR_TX, Entry, NETWORK_A, NETWORK_B, VlDef, decode};

use super::*;

const TX100: &[u8] = include_bytes!("../../../../tests/data/tx_100.table.bin");

/// The networks of a VL on both.
const BOTH: u8 = NETWORK_A | NETWORK_B;

/// A VL of a test table: its Lmax, direction, networks and the times of its TX entries, us.
struct Sends(u16, u8, u8, &'static [u32]);

/// `tx_100`'s table at 100 Mb/s with the VLs `vls` and their entries in place of its own.
fn table(vls: &[Sends]) -> Table {
    let mut t = decode(TX100).unwrap().table;
    let vl = t.vls[0];
    t.vls = vls
        .iter()
        .map(|&Sends(lmax, dir, networks, _)| VlDef {
            lmax,
            dir,
            networks,
            ..vl
        })
        .collect();
    t.entries = (0..)
        .zip(vls)
        .flat_map(|(vl, v)| {
            v.3.iter().map(move |&time_us| Entry {
                time_us,
                vl,
                action: ACT_TX,
            })
        })
        .collect();
    t.entries.sort_by_key(|e| e.time_us);
    t
}

/// One VL of lmax 105 on network A with entries at `times`: J is 40 000 + 125 x 80 = 50 000 ns.
fn j_50_us(times: &'static [u32]) -> Table {
    table(&[Sends(105, DIR_TX, NETWORK_A, times)])
}

/// Entries 1 ms apart, but for the 127 ms to the next period.
const TWO_AT_1_MS: &[u32] = &[0, 1000];

#[test]
fn tor_txcap_098_the_limits_of_tx_100() {
    let t = decode(TX100).unwrap().table;
    // 40 us and (148 + 276 + 1538) bytes of 80 ns; 3.9 ns of the clock and 2 x 2 us of the stamps.
    let want = Limits {
        j_ns: 196_960,
        ls_ns: 200_964,
    };
    assert_eq!(limits(&t, NETWORK_A, 2_000, 20_000), Ok(want));
}

/// Ls of the table of J = 50 000 ns with these clock data.
fn ls(stamp_acc_ns: u32, timebase_ppb: u32) -> i64 {
    let t = j_50_us(&[0]);
    let l = limits(&t, NETWORK_A, stamp_acc_ns, timebase_ppb).unwrap();
    assert_eq!(l.j_ns, 50_000);
    l.ls_ns
}

#[test]
fn tor_txcap_098_the_clock_error_over_j_is_rounded_up() {
    // 50 000 ns x 20 000 ppb is 1 ns.
    let cases = [
        (0, 0),
        (1, 1),
        (19_999, 1),
        (20_000, 1),
        (20_001, 2),
        (40_000, 2),
    ];
    for (timebase_ppb, more) in cases {
        assert_eq!(ls(0, timebase_ppb), 50_000 + more, "{timebase_ppb}");
    }
    assert_eq!(ls(1, 0), 50_002);
    assert_eq!(ls(1_000_000, 100_000), 50_000 + 5 + 2_000_000);
}

#[test]
fn tor_txcap_098_ls_is_below_the_entry_distance() {
    let t = j_50_us(TWO_AT_1_MS);
    // 50 000 + 1 + 2 x 474 999, then one ns more.
    let below = limits(&t, NETWORK_A, 474_999, 20_000);
    assert_eq!(below.map(|l| l.ls_ns), Ok(999_999));
    let refused = |ls_ns| {
        Err(LimitsError::NotBelowEntryDistance {
            ls_ns,
            d_ns: 1_000_000,
        })
    };
    assert_eq!(limits(&t, NETWORK_A, 474_999, 20_001), refused(1_000_000));
    assert_eq!(limits(&t, NETWORK_A, 475_000, 1), refused(1_000_001));
}

#[test]
fn tor_txcap_098_one_entry_per_period_is_a_period_after_itself() {
    let t = j_50_us(&[70_000]);
    let below = limits(&t, NETWORK_A, 63_974_999, 1);
    assert_eq!(below.map(|l| l.ls_ns), Ok(127_999_999));
    let refused = LimitsError::NotBelowEntryDistance {
        ls_ns: 128_000_000,
        d_ns: 128_000_000,
    };
    assert_eq!(limits(&t, NETWORK_A, 63_975_000, 0), Err(refused));
}

/// The entry distance of `t` on `network`, from the refusal of the largest clock data.
fn distance(t: &Table, network: u8) -> i64 {
    match limits(t, network, u32::MAX, u32::MAX) {
        Err(LimitsError::NotBelowEntryDistance { d_ns, .. }) => d_ns,
        other => panic!("{other:?}"),
    }
}

#[test]
fn tor_txcap_098_the_distance_is_the_smallest_of_a_transmit_vl_of_the_network() {
    // Inside the period and over its end.
    assert_eq!(distance(&j_50_us(&[1000, 64_999]), NETWORK_A), 63_999_000);
    assert_eq!(distance(&j_50_us(&[1000, 65_001]), NETWORK_A), 63_999_000);
    // Between entries of one VL only, the smallest of the VLs, without those of the other
    // network alone.
    let t = table(&[
        Sends(100, DIR_TX, NETWORK_A, &[0, 64_000]),
        Sends(100, DIR_TX, BOTH, &[10, 32_010, 64_010, 96_010]),
        Sends(100, DIR_TX, NETWORK_B, &[20, 1020]),
        Sends(100, DIR_RX, BOTH, &[30, 530]),
    ]);
    assert_eq!(distance(&t, NETWORK_A), 32_000_000);
    assert_eq!(distance(&t, NETWORK_B), 1_000_000);
}

#[test]
fn tor_txcap_098_a_table_without_a_transmit_vl_on_the_network_is_refused() {
    let t = table(&[
        Sends(100, DIR_TX, NETWORK_B, &[0]),
        Sends(100, DIR_RX, NETWORK_A, &[]),
    ]);
    let got = limits(&t, NETWORK_A, 0, 0);
    assert_eq!(got, Err(LimitsError::NoTransmitVl));
    assert!(limits(&t, NETWORK_B, 0, 0).is_ok());
}

#[test]
fn tor_txcap_098_a_table_without_a_speed_has_no_limits() {
    let mut t = j_50_us(&[0]);
    t.speed_mbps = 0;
    assert_eq!(limits(&t, NETWORK_A, 0, 0), Err(LimitsError::NoSpeed));
}
