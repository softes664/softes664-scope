// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The delays of placed frames: which has the largest, and how far they spread, over the network
//! and per VL.

use std::cmp::Ordering;
use std::collections::BTreeMap;

use super::super::delays::{Delays, Extent};
use super::super::hull::{Slope, Spread};
use super::super::schedule::TxEntry;
use super::super::{PlacedFrame, Placement, place};
use super::hull::random_frames;
use super::kit::{bench, sent, seven};
use super::{Random, hull, oracle};

/// The rate 0: 1000 ns per us.
const NOMINAL: Slope = Slope { p: 1000, q: 1 };

/// Frames on entries, each given by the time of its entry, us, its stamp, ns, and the VL of its
/// entry.
fn frames(of: &[(i64, i64, usize)]) -> Vec<PlacedFrame> {
    let frame = |(index, &(e_us, s_ns, vl)): (usize, &(i64, i64, usize))| PlacedFrame {
        position: u64::try_from(index).unwrap(),
        entry: TxEntry {
            index,
            time_us: 0,
            vl,
        },
        e_us,
        s_ns,
    };
    of.iter().enumerate().map(frame).collect()
}

/// The latest frame of `extent` and its spread, a fraction of ns.
fn plain(extent: &Extent) -> (usize, i128, i64) {
    let Spread { width, q } = extent.spread;
    (extent.latest, width, q)
}

/// The latest frame of some frames and their spread, whole ns.
type Whole = (usize, i128);

/// The delays of all frames `of`, then those of each VL, under `slope`.
fn delays_of(of: &[(i64, i64, usize)], slope: Slope) -> (Whole, Vec<(usize, Whole)>) {
    let delays = Delays::of(&frames(of), slope).unwrap();
    let whole = |extent: &Extent| {
        let (latest, width, q) = plain(extent);
        assert_eq!((q, width % i128::from(q)), (slope.q, 0));
        (latest, width / i128::from(q))
    };
    let vls = delays.vls.iter().map(|(&vl, extent)| (vl, whole(extent)));
    (whole(&delays.network), vls.collect())
}

/// Verifies TOR-TXCAP-094: the frame counts at its entry, whatever VL it carries and also when it
/// carries none.
#[test]
fn tor_txcap_094_a_frame_counts_to_the_vl_of_its_entry() {
    let schedule = seven();
    let sent = sent(&schedule, &[(0, 15)]);
    let entry_vl = schedule.entry(8).unwrap().vl;
    for carried in [Some(2), None] {
        let mut frames = sent.clone();
        assert_ne!(frames[8].vl, carried);
        frames[8].vl = carried;
        frames[8].stamp_ns += 900;
        let Placement::Placed(placed) = place(schedule.clone(), &frames, &bench(), None).unwrap()
        else {
            panic!("no placement");
        };
        let delays = placed.delays;
        assert_eq!(delays.network.latest, 8);
        assert_eq!(delays.vls.len(), 3);
        for (&vl, extent) in &delays.vls {
            let want = if vl == entry_vl { 900 } else { 0 };
            assert_eq!(extent.spread.ceil_ns(), want, "{vl}");
        }
        assert_eq!(delays.vls[&entry_vl].latest, 8);
    }
}

/// Verifies TOR-TXCAP-094, 095: of equal largest delays the earliest frame is named.
#[test]
fn of_equal_largest_delays_the_earliest_counts() {
    // Delays 0, 5, 7, 7, 5, 7, 3.
    let of = [
        (0, 0, 1),
        (10, 10_005, 0),
        (20, 20_007, 1),
        (30, 30_007, 0),
        (40, 40_005, 4),
        (50, 50_007, 0),
        (60, 60_003, 4),
    ];
    let want = ((2, 7), vec![(0, (3, 2)), (1, (2, 7)), (4, (4, 2))]);
    assert_eq!(delays_of(&of, NOMINAL), want);
    // All of them equal: the first frame of each.
    let of = [(0, 4, 3), (1, 1004, 2), (2, 2004, 3), (3, 3004, 2)];
    let want = ((0, 0), vec![(2, (1, 0)), (3, (0, 0))]);
    assert_eq!(delays_of(&of, NOMINAL), want);
}

#[test]
fn one_frame_has_spread_0_and_no_frame_no_delays() {
    let want = ((0, 0), vec![(7, (0, 0))]);
    assert_eq!(delays_of(&[(0, 0, 7)], NOMINAL), want);
    assert_eq!(delays_of(&[(128_000, -9, 7)], NOMINAL), want);
    assert!(Delays::of(&[], NOMINAL).is_none());
}

/// Verifies TOR-TXCAP-094: a VL without a frame on its entries has no delays.
#[test]
fn tor_txcap_094_a_vl_without_a_frame_is_not_there() {
    let delays = Delays::of(&frames(&[(0, 0, 0), (1, 1000, 2)]), NOMINAL).unwrap();
    assert_eq!(delays.vls.keys().copied().collect::<Vec<_>>(), [0, 2]);
}

/// Verifies TOR-TXCAP-052: under the slope 0 the delay is the stamp; below 0 it grows with the time
/// of the entry.
#[test]
fn tor_txcap_052_a_slope_of_0_and_below_0() {
    let of = [(0, 3, 0), (10, 8, 1), (20, 8, 0), (30, -4, 1)];
    let want = ((1, 12), vec![(0, (2, 5)), (1, (1, 12))]);
    assert_eq!(delays_of(&of, Slope { p: 0, q: 1 }), want);
    // The delays s + e / 2, in halves: 6, 26, 36 and 22.
    let delays = Delays::of(&frames(&of), Slope { p: -1, q: 2 }).unwrap();
    assert_eq!(plain(&delays.network), (2, 30, 2));
    assert_eq!(plain(&delays.vls[&0]), (2, 30, 2));
    assert_eq!(plain(&delays.vls[&1]), (1, 4, 2));
}

/// A product, a delay or a spread out of range gives none, which ends a run with an input error.
#[test]
fn a_step_out_of_range_gives_no_delays() {
    let steep = Slope { p: i128::MAX, q: 1 };
    let has = |of: &[(i64, i64, usize)]| Delays::of(&frames(of), steep).is_some();
    assert!(has(&[(0, 0, 0), (1, 0, 0)]));
    assert!(!has(&[(0, 0, 0), (2, 0, 0)]), "the product");
    assert!(!has(&[(0, 0, 0), (1, -2, 0)]), "the delay");
    assert!(!has(&[(-1, 0, 0), (1, 0, 0)]), "the spread");
}

/// A frame by its index, the time of its entry, us, and its stamp, ns.
type Numbered = (usize, (i64, i64));

/// The delays of `frames` by the text of TOR-TXCAP-052 under the slope p / q: the earliest frame of
/// the largest and the spread as a fraction of ns.
fn by_text(frames: &[Numbered], (p, q): (i128, i64)) -> (usize, (i128, i64)) {
    let delay = |(e, s): (i64, i64)| i128::from(s) * i128::from(q) - p * i128::from(e);
    let delays: Vec<i128> = frames.iter().map(|&(_, frame)| delay(frame)).collect();
    let largest = *delays.iter().max().unwrap();
    let at = delays.iter().position(|&d| d == largest).unwrap();
    (frames[at].0, (largest - delays.iter().min().unwrap(), q))
}

/// Verifies TOR-TXCAP-052, 094, 095 against their text: under the slope of the pair of frames that
/// gives the smallest spread, the latest frame and the spread of all and of each VL; and no VL
/// spread is above a limit that the network spread keeps.
#[test]
fn random_frames_have_the_delays_of_the_text() {
    let (mut ties, mut fractional) = (0, 0);
    for seed in 0..5000 {
        let mut random = Random(seed);
        let drawn = random_frames(&mut random, 12);
        let vls = 1 + random.below(4);
        let of: Vec<(i64, i64, usize)> = drawn
            .iter()
            .map(|&(e, s)| (e, s, usize::try_from(random.below(vls)).unwrap()))
            .collect();
        let map = hull(&drawn).clock_map().unwrap();
        let delays = Delays::of(&frames(&of), map.slope).unwrap();
        let smallest = oracle::smallest(&drawn);
        let is_same = |extent: &Extent, (latest, spread): (usize, (i128, i64))| {
            let (found, width, q) = plain(extent);
            assert_eq!(found, latest, "{seed}: {of:?}");
            assert!(oracle::order((width, q), spread).is_eq(), "{seed}: {of:?}");
        };
        let slope = smallest.slopes[0];
        let all: Vec<_> = drawn.iter().copied().enumerate().collect();
        is_same(&delays.network, by_text(&all, slope));
        let network = delays.network.spread;
        assert_eq!(network.order(map.spread), Some(Ordering::Equal), "{seed}");
        assert!(oracle::order(by_text(&all, slope).1, smallest.spread).is_eq());
        let mut groups: BTreeMap<usize, Vec<Numbered>> = BTreeMap::new();
        for &(index, frame) in &all {
            groups.entry(of[index].2).or_default().push((index, frame));
        }
        assert!(delays.vls.keys().eq(groups.keys()), "{seed}");
        for (vl, group) in &groups {
            let extent = &delays.vls[vl];
            is_same(extent, by_text(group, slope));
            let whole = i64::try_from(extent.spread.ceil_ns()).unwrap();
            for limit_ns in [whole - 1, whole] {
                assert!(!extent.spread.above(limit_ns) || network.above(limit_ns));
            }
        }
        let by_nominal = by_text(&all, slope);
        let last = all.iter().rev().copied().collect::<Vec<_>>();
        ties += u32::from(by_text(&last, slope).0 != by_nominal.0);
        fractional += u32::from(by_nominal.1.0 % i128::from(by_nominal.1.1) != 0);
    }
    assert!(ties > 500 && fractional > 1000, "{ties} {fractional}");
}
