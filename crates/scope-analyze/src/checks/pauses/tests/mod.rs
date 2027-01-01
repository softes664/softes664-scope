// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The placement on plain values: the random numbers, schedules and frames the themed files share.

use scope_decode::table::PERIOD_US;

use super::Pauses;
use super::hull::{Hull, Point};
use super::region::Region;
use super::schedule::{Schedule, TxEntry};
use crate::checks::testkit::{PERIOD_NS, Random};

mod captures;
mod delays;
mod doubt;
mod grid;
mod hull;
mod kinds;
mod kit;
mod long;
mod nearest;
mod not_taken;
pub(in crate::checks) mod oracle;
mod passed;
mod pauses;
mod reach;
mod region;
mod schedule;
mod search;
mod segments;
mod sizes;

/// The largest stamp and the time bound of the numbers of a run.
const LAST_NS: i64 = i64::MAX;
const LAST_US: i64 = 1 << 55;

/// Frames by the time of their entry, us, and their stamp, ns.
type Frames = Vec<(i64, i64)>;

/// Frames whose stamps are as far apart as they can be, or `step_back` back: some up to the entry
/// at `last` and some of a segment after them, its entries less than 128 000 us apart.
fn extreme_frames(last: i64, step_back: i64) -> ([Frames; 6], [Frames; 3]) {
    let before = [
        vec![(0, 0)],
        vec![(0, 0), (1, step_back)],
        vec![(0, 0), (1, step_back), (last, LAST_NS - 9)],
        vec![(0, 0), (1, LAST_NS)],
        vec![(0, 0), (last, step_back)],
        vec![(0, 0), (last - 1, LAST_NS), (last, LAST_NS + step_back)],
    ];
    let segments = [
        vec![(0, LAST_NS)],
        vec![(0, LAST_NS + step_back), (1, LAST_NS), (127_999, LAST_NS)],
        vec![(5, step_back), (127_999, 0)],
    ];
    (before, segments)
}

/// The points of `frames`, each (e, s) in us and ns.
fn points(frames: &[(i64, i64)]) -> Vec<Point> {
    let point = |&(e_us, s_ns): &(i64, i64)| Point { e_us, s_ns };
    frames.iter().map(point).collect()
}

/// The hull of `frames`, each (e, s) in us and ns.
fn hull(frames: &[(i64, i64)]) -> Hull {
    let mut hull = Hull::new();
    for point in points(frames) {
        hull.push(point).unwrap();
    }
    hull
}

/// The region of `frames`, each (e, s) in us and ns, for slopes from 0 to `steepest`.
fn region(frames: &[(i64, i64)], ls_ns: i64, steepest: i128) -> Region {
    Region::of_hull(&hull(frames), ls_ns, steepest).unwrap()
}

/// The sizes of the pauses of `placed`.
fn sizes(placed: &Pauses) -> Vec<u64> {
    placed.pauses.iter().map(|p| p.size.unwrap()).collect()
}

/// The TX entries of the VLs `vls`, each given by its BAG and the time of its first entry, us; VL
/// record i is the i-th. `None` when two entries have one time, which no table may have.
fn entries_of(vls: &[(u32, u32)]) -> Option<Vec<TxEntry>> {
    let mut times: Vec<(u32, usize)> = Vec::new();
    for (vl, &(bag_us, first_us)) in vls.iter().enumerate() {
        assert!(first_us < bag_us && PERIOD_US.is_multiple_of(bag_us));
        times.extend((0..PERIOD_US / bag_us).map(|i| (first_us + i * bag_us, vl)));
    }
    times.sort_unstable();
    let apart = times.windows(2).all(|w| w[0].0 < w[1].0);
    let entry = |(index, (time_us, vl))| TxEntry { index, time_us, vl };
    apart.then(|| times.into_iter().enumerate().map(entry).collect())
}

/// The VLs of a random schedule as [`entries_of`] takes them: 1 to 5, of BAGs of 1 to 128 ms.
fn random_vls(random: &mut Random) -> Vec<(u32, u32)> {
    random_vls_from(random, 0, 5)
}

/// Such VLs, 1 to `most`, of BAGs of 2^`least` to 128 ms.
fn random_vls_from(random: &mut Random, least: u32, most: u32) -> Vec<(u32, u32)> {
    loop {
        let count = 1 + random.below(most);
        let vls: Vec<(u32, u32)> = (0..count)
            .map(|_| {
                let bag_us = 1000 << (least + random.below(8 - least));
                (bag_us, random.below(bag_us))
            })
            .collect();
        if entries_of(&vls).is_some() {
            return vls;
        }
    }
}
