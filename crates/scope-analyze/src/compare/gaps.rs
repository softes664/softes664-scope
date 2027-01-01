// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The gaps of a capture in which its link was lost, and which frames of the other capture lie
//! beside one (TOR-TXCAP-122, 132): the copy of such a frame may be lost with the link.
//!
//! Gaps and frames stay in file order. The ends of the gaps need not rise in it, as two stamps may
//! step back within their accuracy, so what lies beside what is found in lists sorted by time.

use std::collections::BTreeMap;

use super::frames::{Frame, MOST_APART_NS};
use crate::host::{HostClock, Interval};
use crate::pcapng::{Capture, Record};

/// A place of a capture without a frame of the ES, in which the link was lost.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Gap {
    /// The frame of the ES before it; `None` at the start of the capture.
    pub before: Option<Edge>,
    /// The frame of the ES after it; `None` at the end of the capture.
    pub after: Option<Edge>,
    /// The losses in it; 0 only at the start, with the link down at the first reading.
    pub losses: u64,
}

/// A frame of the ES beside a gap.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Edge {
    /// Its record number.
    pub record: u64,
    /// Its host times.
    pub interval: Interval,
}

impl Gap {
    /// The least high end of the host times of a frame beside it, ns.
    ///
    /// Implements: TOR-TXCAP-132
    fn earliest_ns(&self) -> i128 {
        // Host times are far from the ends of 128 bits: nothing saturates here and below.
        self.before.map_or(i128::MIN, |g| {
            g.interval.low_ns.saturating_sub(MOST_APART_NS)
        })
    }

    /// The greatest low end of the host times of a frame beside it, ns.
    ///
    /// Implements: TOR-TXCAP-132
    fn latest_ns(&self) -> i128 {
        self.after.map_or(i128::MAX, |h| {
            h.interval.high_ns.saturating_add(MOST_APART_NS)
        })
    }
}

/// The gaps of `capture` with its link lost, in file order: those between the records `is_es`
/// takes as frames of the ES, before the first and after the last of them.
///
/// Implements: TOR-TXCAP-122
pub(super) fn gaps(
    capture: &Capture<'_>,
    clock: &HostClock<'_>,
    is_es: impl Fn(&Record<'_>) -> bool,
) -> Vec<Gap> {
    let is_down_at_start = capture.readings.first().is_some_and(|r| !r.link_up);
    let mut gaps = Vec::new();
    let mut look_at = |before: Option<&Record<'_>>, after: Option<&Record<'_>>, losses: u64| {
        if losses > 0 || (before.is_none() && is_down_at_start) {
            let edge = |r: &Record<'_>| Edge {
                record: r.number,
                interval: clock.interval(r.stamp_ns),
            };
            gaps.push(Gap {
                before: before.map(edge),
                after: after.map(edge),
                losses,
            });
        }
    };
    let mut before = None;
    // The losses marked up to the record looked at, and those of them up to `before`. The decoder
    // takes no capture that marks more than it lost.
    let (mut marked, mut settled) = (0_u64, 0_u64);
    for record in &capture.records {
        marked = marked.saturating_add(record.losses.into());
        if is_es(record) {
            look_at(before, Some(record), marked.saturating_sub(settled));
            settled = marked;
            before = Some(record);
        }
    }
    look_at(
        before,
        None,
        u64::from(capture.losses).saturating_sub(settled),
    );
    gaps
}

/// For each of `frames` of one capture the index of the first one of `gaps`, those of the other
/// capture, that it lies beside.
///
/// Implements: TOR-TXCAP-132
pub(super) fn first_beside(frames: &[Frame<'_>], gaps: &[Gap]) -> Vec<Option<usize>> {
    let mut by_high: Vec<(usize, &Frame<'_>)> = frames.iter().enumerate().collect();
    by_high.sort_unstable_by_key(|(_, f)| f.interval.high_ns);
    let mut by_start: Vec<(usize, &Gap)> = gaps.iter().enumerate().collect();
    by_start.sort_unstable_by_key(|(_, g)| g.earliest_ns());
    let mut to_begin = by_start.into_iter().peekable();
    let mut begun = BTreeMap::new();
    let mut first = vec![None; frames.len()];
    for (at, frame) in by_high {
        while let Some((gap, g)) =
            to_begin.next_if(|(_, g)| g.earliest_ns() <= frame.interval.high_ns)
        {
            add(&mut begun, g.latest_ns(), gap);
        }
        if let Some(first) = first.get_mut(at) {
            let ending_later = begun.range(frame.interval.low_ns..).next();
            *first = ending_later.map(|(_, gap)| *gap);
        }
    }
    first
}

/// Adds the gap of index `gap`, which ends at `to_ns`, to `begun`: the index of a gap by its end,
/// without those that a gap before them in the file outlasts. So a later end has a greater index,
/// and the first gap that ends at some time or after it is the first of them in the file.
fn add(begun: &mut BTreeMap<i128, usize>, to_ns: i128, gap: usize) {
    let outlasting = begun.range(to_ns..).next();
    if outlasting.is_some_and(|(_, other)| *other < gap) {
        return;
    }
    while let Some((&end, _)) = begun
        .range(..=to_ns)
        .next_back()
        .filter(|(_, other)| **other > gap)
    {
        begun.remove(&end);
    }
    begun.insert(to_ns, gap);
}
