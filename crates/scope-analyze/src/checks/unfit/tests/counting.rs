// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The long frames, S, W and the VLs that count (145), on numbers worked by hand and against the
//! text over all pairs of places.

use std::collections::BTreeSet;

use scope_decode::table::{
    ACT_TX, DIR_RX, DIR_TX, Entry, NETWORK_A, NETWORK_B, PERIOD_US, Table, VlDef,
};

use super::super::super::pauses::{Schedule, Seen, tx_entries};
use super::super::counting::{Numbers, Vls};
use crate::checks::testkit::{Random, sample};
use crate::checks::tolerances::Tolerances;
use crate::cli::Net;

/// Nanoseconds in a millisecond.
const NS_PER_MS: i64 = 1_000_000;

/// Ls of the numbers worked by hand, ns.
const LS_NS: i64 = 100_000;

/// The limits of the numbers worked by hand: a clock of the stamps that is exact.
const TOLERANCES: Tolerances = Tolerances {
    j_ns: 96_000,
    ls_ns: LS_NS,
    acc_ns: 2000,
    t_ppb: 0,
};

/// The table of the VLs `vls`, each a BAG in ms, a direction and networks, with their entries.
fn table_of(vls: &[(u8, u8, u8)]) -> Table {
    let mut t = sample();
    let record = t.vls[0];
    let vl = |&(bag_ms, dir, networks): &(u8, u8, u8)| VlDef {
        bag_ms,
        dir,
        networks,
        ..record
    };
    t.vls = vls.iter().map(vl).collect();
    t.entries = Vec::new();
    for (vl, &(bag_ms, dir, _)) in (0..).zip(vls) {
        let bag_us = 1000 * u32::from(bag_ms);
        let sent = (0..PERIOD_US / bag_us).filter(|_| dir == DIR_TX);
        t.entries.extend(sent.map(|i| Entry {
            time_us: 7 * u32::from(vl) + i * bag_us,
            vl,
            action: ACT_TX,
        }));
    }
    t.entries.sort_by_key(|e| e.time_us);
    t
}

/// The table of transmit VLs of network A with the BAGs `bags_ms`.
fn on_a(bags_ms: &[u8]) -> Table {
    let vls: Vec<_> = bags_ms.iter().map(|&b| (b, DIR_TX, NETWORK_A)).collect();
    table_of(&vls)
}

/// The numbers for the frames `frames`, each the VL record and the stamp in ns, of `table` on
/// `net`.
fn counting(
    table: &Table,
    net: Net,
    frames: &[(Option<usize>, i64)],
    tolerances: &Tolerances,
) -> Numbers {
    let seen = |&(vl, stamp_ns): &(Option<usize>, i64)| Seen {
        vl,
        stamp_ns,
        losses_before: 0,
    };
    let frames: Vec<Seen> = frames.iter().map(seen).collect();
    let schedule = Schedule::new(tx_entries(table, net));
    Numbers::of(table, net, &schedule, &frames, tolerances).expect("numbers in range")
}

/// The VLs `records` with `entries` entries in a period.
fn vls(records: &[usize], entries: usize) -> Vls {
    Vls {
        records: records.iter().copied().collect(),
        entries,
    }
}

/// S for a table of VL 0 with a BAG of 128 ms, so that S reaches over 3 places, and VL 1 with one
/// of 32 ms, and `frames`, each the VL and the stamp in ns.
fn s_ns(frames: &[(usize, i64)]) -> i64 {
    let frames: Vec<_> = frames.iter().map(|&(vl, ns)| (Some(vl), ns)).collect();
    counting(&on_a(&[128, 32]), Net::A, &frames, &TOLERANCES).s_ns
}

/// Verifies TOR-TXCAP-145: the VLs of the network alone, sent there and with the largest BAG there.
#[test]
fn tor_txcap_145_the_long_frames_are_of_the_largest_bag_of_the_network() {
    let t = table_of(&[
        (32, DIR_TX, NETWORK_A),
        (8, DIR_TX, NETWORK_A | NETWORK_B),
        (32, DIR_TX, NETWORK_A),
        (1, DIR_TX, NETWORK_A),
        (128, DIR_RX, NETWORK_A),
        (64, DIR_TX, NETWORK_B),
    ]);
    let frames = [(Some(1), 0)];
    let on_a = counting(&t, Net::A, &frames, &TOLERANCES);
    // 2 x 4 entries; all four VLs count: 4 + 16 + 4 + 128 entries.
    assert_eq!(on_a.long, vls(&[0, 2], 8));
    assert_eq!(on_a.counting, vls(&[0, 1, 2, 3], 152));
    assert_eq!((on_a.long.window(), on_a.counting.window()), (17, 305));
    let on_b = counting(&t, Net::B, &frames, &TOLERANCES);
    assert_eq!(on_b.long, vls(&[5], 2));
    assert_eq!(on_b.counting, vls(&[1, 5], 18));
    let is_long = [Some(0), Some(1), Some(2), None].map(|vl| on_a.long.has(vl));
    assert_eq!(is_long, [true, false, true, false]);
}

/// Verifies TOR-TXCAP-145: S reaches over 2 x m + 1 places, here 3, and one frame that is first or
/// last has one place.
#[test]
fn tor_txcap_145_s_is_the_longest_time_over_the_places_in_reach() {
    let ms = |at: &[i64]| -> Vec<(usize, i64)> { at.iter().map(|t| (0, t * NS_PER_MS)).collect() };
    assert_eq!(s_ns(&ms(&[0, 128, 256, 384])), 384 * NS_PER_MS);
    assert_eq!(s_ns(&ms(&[0, 128, 256, 384, 512])), 384 * NS_PER_MS);
    // A silence between the third and the fourth, and one before the last.
    let silence = [0, 128, 256, 5256, 5384, 5512, 5640];
    assert_eq!(s_ns(&ms(&silence)), 5256 * NS_PER_MS);
    let late = [0, 128, 256, 384, 512, 1512];
    assert_eq!(s_ns(&ms(&late)), 1256 * NS_PER_MS);
}

/// Verifies TOR-TXCAP-145: frames of other VLs have no place but the first and the last ES frame.
#[test]
fn tor_txcap_145_the_first_and_the_last_es_frame_have_a_place() {
    let long = [128, 256, 384, 512, 640].map(|ms| (0, ms * NS_PER_MS));
    let mut frames = long.to_vec();
    frames.splice(2..2, [(1, 257 * NS_PER_MS), (1, 289 * NS_PER_MS)]);
    assert_eq!(s_ns(&frames), 384 * NS_PER_MS);
    // From 0 to 384, then from 384 to 1000.
    frames.insert(0, (1, 0));
    assert_eq!(s_ns(&frames), 384 * NS_PER_MS);
    frames.push((1, 1000 * NS_PER_MS));
    assert_eq!(s_ns(&frames), 616 * NS_PER_MS);
    // No long frame at all: from the first to the last.
    let short = [1, 33, 65, 97, 129].map(|ms| (1, ms * NS_PER_MS));
    assert_eq!(s_ns(&short), 128 * NS_PER_MS);
}

/// Verifies TOR-TXCAP-145: the first place has the smallest and the last the largest stamp of all
/// ES frames, whatever frame that is of.
#[test]
fn tor_txcap_145_the_ends_have_the_smallest_and_the_largest_stamp() {
    let at = [128, 256, 384, 512].map(|ms| (0, ms * NS_PER_MS));
    let mut frames = at.to_vec();
    frames.insert(1, (1, 128 * NS_PER_MS - 3000));
    assert_eq!(s_ns(&frames), 384 * NS_PER_MS + 3000);
    frames.insert(4, (1, 512 * NS_PER_MS + 500));
    assert_eq!(s_ns(&frames), 384 * NS_PER_MS + 3500);
}

/// Verifies TOR-TXCAP-145: S is Ls at least.
#[test]
fn tor_txcap_145_s_is_not_below_ls() {
    assert_eq!(s_ns(&[(0, 5)]), LS_NS);
    assert_eq!(s_ns(&[(1, 0), (0, LS_NS)]), LS_NS);
    assert_eq!(s_ns(&[(1, 0), (0, LS_NS + 1)]), LS_NS + 1);
    assert_eq!(s_ns(&[(1, LS_NS + 1), (0, 0)]), LS_NS + 1);
}

/// Verifies TOR-TXCAP-145: a VL counts when its BAG is above W, rounded up. With an exact clock of
/// the stamps W is 0.0002 x S + 2 x Ls, here 10^6 ns at S = 4 x 10^9 ns.
#[test]
fn tor_txcap_145_a_vl_counts_with_a_bag_above_w() {
    let t = on_a(&[128, 1, 2]);
    // S and W, ns; whether the BAG of 1 ms counts.
    let cases = [
        (3_999_995_000, 999_999, true),
        (3_999_995_001, 1_000_000, false),
        (4_000_000_000, 1_000_000, false),
        (4_000_000_001, 1_000_001, false),
    ];
    for (s_ns, w_ns, counts) in cases {
        let found = counting(&t, Net::A, &[(Some(0), 0), (Some(0), s_ns)], &TOLERANCES);
        assert_eq!((found.s_ns, found.w_ns), (s_ns, w_ns));
        let want = if counts {
            vls(&[0, 1, 2], 193)
        } else {
            vls(&[0, 2], 65)
        };
        assert_eq!(found.counting, want, "{s_ns}");
    }
    // 128 ms at S = 6.39 x 10^11 ns: none counts, and the long frames are the same.
    let far = counting(
        &t,
        Net::A,
        &[(Some(0), 0), (Some(0), 639_000_000_000)],
        &TOLERANCES,
    );
    assert_eq!((far.w_ns, far.counting), (128_000_000, vls(&[], 0)));
    assert_eq!(far.long, vls(&[0], 1));
}

/// The largest stamps there are have their numbers.
#[test]
fn the_longest_silence_there_is_has_its_numbers() {
    let far = counting(
        &on_a(&[128]),
        Net::A,
        &[(Some(0), 0), (Some(0), i64::MAX)],
        &Tolerances {
            t_ppb: 100_000,
            ..TOLERANCES
        },
    );
    assert_eq!((far.s_ns, far.counting), (i64::MAX, vls(&[], 0)));
}

/// S by the text: the longest time by the stamps of any two places at most `reach` apart, or Ls;
/// whether a longer one lies farther apart, and whether an end has the stamp of another frame.
fn s_by_text(
    frames: &[(Option<usize>, i64)],
    long: &BTreeSet<usize>,
    reach: usize,
    ls_ns: i64,
) -> (i64, bool, bool) {
    let mut listed: BTreeSet<usize> = (0..frames.len())
        .filter(|&i| frames[i].0.is_some_and(|vl| long.contains(&vl)))
        .collect();
    listed.extend([0, frames.len() - 1]);
    let mut stamps: Vec<i64> = listed.iter().map(|&i| frames[i].1).collect();
    let own = stamps.clone();
    let all = || frames.iter().map(|f| f.1);
    *stamps.first_mut().unwrap() = all().min().unwrap();
    *stamps.last_mut().unwrap() = all().max().unwrap();
    let (mut s_ns, mut beyond) = (ls_ns, ls_ns);
    for (i, a) in stamps.iter().enumerate() {
        for (j, b) in stamps.iter().enumerate().skip(i) {
            let apart = (b - a).abs();
            beyond = beyond.max(apart);
            if j - i <= reach {
                s_ns = s_ns.max(apart);
            }
        }
    }
    (s_ns, beyond > s_ns, own != stamps)
}

/// Verifies TOR-TXCAP-145 against its text on random tables and stamps, some of them going back.
#[test]
fn tor_txcap_145_random_captures_have_the_numbers_of_the_text() {
    let (mut farther, mut moved, mut some, mut none) = (0, 0, 0, 0);
    for seed in 0..5000 {
        let mut random = Random(seed);
        let bags: Vec<u8> = (0..=random.below(4))
            .map(|_| 128 >> random.below(4).min(random.below(8)))
            .collect();
        let t = on_a(&bags);
        let tolerances = Tolerances {
            ls_ns: i64::from(random.below(1_000_000)),
            t_ppb: i64::from(random.below(100_001)),
            ..TOLERANCES
        };
        let apart = 1 << (17 + random.below(20));
        let mut at_ns = 10_000_000_000_000;
        let frames: Vec<(Option<usize>, i64)> = (0..=random.below(30))
            .map(|_| {
                at_ns += i64::try_from(random.next() % apart).unwrap();
                let back = i64::try_from(random.next() % apart).unwrap();
                let back = i64::from(random.below(5) == 0) * back;
                let vl = usize::try_from(random.below(6)).unwrap();
                (Some(vl).filter(|&vl| vl < bags.len()), at_ns - back)
            })
            .collect();
        let found = counting(&t, Net::A, &frames, &tolerances);
        let largest = *bags.iter().max().unwrap();
        // The records of the VLs with a BAG that is wanted, and their entries.
        let of = |wanted: &dyn Fn(u8) -> bool| {
            let records: Vec<usize> = (0..bags.len()).filter(|&i| wanted(bags[i])).collect();
            let entries = records.iter().map(|&i| 128 / usize::from(bags[i])).sum();
            vls(&records, entries)
        };
        let long = of(&|bag| bag == largest);
        assert_eq!(found.long, long, "{seed}");
        let reach = 2 * long.entries + 1;
        let (s_ns, is_beyond, is_moved) =
            s_by_text(&frames, &long.records, reach, tolerances.ls_ns);
        assert_eq!(found.s_ns, s_ns, "{seed}: {bags:?} {frames:?}");
        // W is the first whole number not below the difference of the two fractions.
        let [s, ls, t_ppb] = [s_ns, tolerances.ls_ns, tolerances.t_ppb].map(i128::from);
        let (slow, fast) = (1_000_000_000 - t_ppb, 1_000_000_000 + t_ppb);
        let exact = (s + ls) * 1_000_100_000 * fast - (s - ls) * 999_900_000 * slow;
        let w = i128::from(found.w_ns);
        assert!(
            (w - 1) * slow * fast < exact && exact <= w * slow * fast,
            "{seed}: {w}"
        );
        let above_w = |bag: u8| i64::from(bag) * NS_PER_MS > found.w_ns;
        assert_eq!(found.counting, of(&above_w), "{seed}: {bags:?} {w}");
        farther += u32::from(is_beyond);
        moved += u32::from(is_moved);
        none += u32::from(found.counting.records.is_empty());
        let counted = found.counting.records.len();
        some += u32::from((1..bags.len()).contains(&counted));
    }
    let seen = [farther, moved, some, none];
    assert!(seen.iter().all(|&times| times > 200), "{seen:?}");
}
