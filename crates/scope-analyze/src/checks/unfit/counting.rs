// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The numbers by which a placement is told (TOR-TXCAP-145): the long frames, those of the largest
//! BAG, the time S from one place to the next that is surely in range, the width W of the entry
//! distances that agree over that time, and the VLs that count, whose BAG is above W.

use std::cmp::Ordering;
use std::collections::{BTreeSet, VecDeque};

use scope_decode::table::{Table, VlDef};

use super::super::pauses::{Schedule, Seen};
use super::super::tolerances::Tolerances;
use crate::cli::Net;

/// The numbers of TOR-TXCAP-145 for the ES frames of a run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Numbers {
    /// The transmit VLs of the network with the largest BAG: their ES frames are the long frames.
    pub long: Vls,
    /// The transmit VLs of the network that count.
    pub counting: Vls,
    /// S, ns.
    pub s_ns: i64,
    /// W, ns.
    pub w_ns: i64,
}

/// Some transmit VLs of the network.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Vls {
    /// The indexes of their VL records.
    pub records: BTreeSet<usize>,
    /// The number of their TX entries in a period: m of the long frames, n of the VLs that count.
    pub entries: usize,
}

impl Vls {
    /// The transmit VLs of `table` on `net` with a BAG that is `wanted`, their entries those of
    /// `schedule`.
    fn of(table: &Table, net: Net, schedule: &Schedule, wanted: impl Fn(i64) -> bool) -> Vls {
        let vls = table.vls.iter().enumerate();
        let records: BTreeSet<usize> = vls
            .filter(|(_, vl)| vl.transmits_on(net.bit()) && wanted(vl.bag_ns()))
            .map(|(record, _)| record)
            .collect();
        let entries = schedule.entries().iter();
        Vls {
            entries: entries.filter(|e| records.contains(&e.vl)).count(),
            records,
        }
    }

    /// Whether a frame of `vl` is of one of these.
    pub(super) fn has(&self, vl: Option<usize>) -> bool {
        vl.is_some_and(|vl| self.records.contains(&vl))
    }

    /// The number of successive frames of these VLs of which more than half have to be in range:
    /// their TX entries of two periods and one more.
    pub(super) fn window(&self) -> usize {
        // At most twice the entries of a table: never saturates.
        self.entries.saturating_mul(2).saturating_add(1)
    }
}

impl Numbers {
    /// The numbers for `frames`, the ES frames of a capture in file order, and `schedule`, that of
    /// `table` on `net`; `None` when one is out of range.
    ///
    /// The list whose places S is taken from holds the long frames and the first and the last ES
    /// frame in file order. A long frame that is itself the first or the last ES frame has one
    /// place, not two. The first place stands with the smallest stamp of all ES frames and the last
    /// one with the largest, in place of their own.
    ///
    /// Implements: TOR-TXCAP-145
    pub(super) fn of(
        table: &Table,
        net: Net,
        schedule: &Schedule,
        frames: &[Seen],
        tolerances: &Tolerances,
    ) -> Option<Numbers> {
        let sent = table.vls.iter().filter(|vl| vl.transmits_on(net.bit()));
        let largest_ns = sent.map(VlDef::bag_ns).max();
        let long = Vls::of(table, net, schedule, |bag_ns| Some(bag_ns) == largest_ns);
        let s_ns = longest_step_ns(&stamps_of_places(frames, &long), long.window())?;
        let s_ns = s_ns.max(tolerances.ls_ns);
        let w_ns = width_ns(s_ns, tolerances)?;
        Some(Numbers {
            counting: Vls::of(table, net, schedule, |bag_ns| bag_ns > w_ns),
            long,
            s_ns,
            w_ns,
        })
    }
}

/// The stamps of the places S is taken from, as [`Numbers::of`] lists them, ns.
///
/// Implements: TOR-TXCAP-145
fn stamps_of_places(frames: &[Seen], long: &Vls) -> Vec<i64> {
    let last = frames.len().saturating_sub(1);
    let places = frames.iter().enumerate();
    let mut stamps_ns: Vec<i64> = places
        .filter(|&(i, frame)| i == 0 || i == last || long.has(frame.vl))
        .map(|(_, frame)| frame.stamp_ns)
        .collect();
    let all_ns = || frames.iter().map(|frame| frame.stamp_ns);
    if let Some((first, smallest)) = stamps_ns.first_mut().zip(all_ns().min()) {
        *first = smallest;
    }
    if let Some((last, largest)) = stamps_ns.last_mut().zip(all_ns().max()) {
        *last = largest;
    }
    stamps_ns
}

/// The longest time between two of `stamps_ns` at most `reach` places apart, whichever of them is
/// the later one, 0 without a stamp; `None` when it is out of range.
///
/// Implements: TOR-TXCAP-145
fn longest_step_ns(stamps_ns: &[i64], reach: usize) -> Option<i64> {
    let mut smallest = Extreme::new(Ordering::Less);
    let mut largest = Extreme::new(Ordering::Greater);
    let mut longest_ns = 0;
    for (place, &stamp_ns) in stamps_ns.iter().enumerate() {
        let from = place.saturating_sub(reach);
        let low_ns = smallest.with(place, stamp_ns, from);
        let high_ns = largest.with(place, stamp_ns, from);
        longest_ns = longest_ns.max(high_ns.checked_sub(low_ns)?);
    }
    Some(longest_ns)
}

/// The smallest or the largest stamp of the places in a window that moves on.
struct Extreme {
    /// The places that can still have it, with their stamps, ns: each is `beyond` the next one.
    held: VecDeque<(usize, i64)>,
    /// The order of a stamp held to that of a later place.
    beyond: Ordering,
}

impl Extreme {
    /// That of no place yet: the smallest for `Less`, the largest for `Greater`.
    fn new(beyond: Ordering) -> Extreme {
        Extreme {
            held: VecDeque::new(),
            beyond,
        }
    }

    /// Takes in the next `place` with its stamp and gives the stamp for the places from `from` to
    /// it.
    fn with(&mut self, place: usize, stamp_ns: i64, from: usize) -> i64 {
        while (self.held.back()).is_some_and(|(_, held)| held.cmp(&stamp_ns) != self.beyond) {
            self.held.pop_back();
        }
        self.held.push_back((place, stamp_ns));
        while self.held.front().is_some_and(|&(held, _)| held < from) {
            self.held.pop_front();
        }
        // The place itself is always held.
        self.held.front().map_or(stamp_ns, |&(_, held)| held)
    }
}

/// W for the time `s_ns`: how far apart the distances of two entries can be that both agree with it
/// (TOR-TXCAP-144), rounded up to whole ns; `None` when it is out of range.
///
/// Implements: TOR-TXCAP-145
fn width_ns(s_ns: i64, tolerances: &Tolerances) -> Option<i64> {
    let bounds = tolerances.rate_bounds();
    let ls_ns = i128::from(tolerances.ls_ns);
    let product = |time_ns: i128, one: i64, other: i64| {
        let factor = i128::from(one).checked_mul(i128::from(other))?;
        time_ns.checked_mul(factor)
    };
    // Both fractions over the product of their denominators.
    let longest_ns = i128::from(s_ns).checked_add(ls_ns)?;
    let shortest_ns = i128::from(s_ns).checked_sub(ls_ns)?;
    let above = product(longest_ns, bounds.es_fast, bounds.stamps_fast)?.checked_sub(product(
        shortest_ns,
        bounds.es_slow,
        bounds.stamps_slow,
    )?)?;
    let below = product(1, bounds.stamps_slow, bounds.stamps_fast)?;
    let up = above.checked_add(below)?.checked_sub(1)?;
    i64::try_from(up.checked_div_euclid(below)?).ok()
}
