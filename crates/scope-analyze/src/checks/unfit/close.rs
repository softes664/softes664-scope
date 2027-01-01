// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The frames of a VL closer than its BAG allows: which of them is out of its time (TOR-TXCAP-152),
//! and the two of which that cannot be told (153).
//!
//! The frames are numbered from 0 among the ES frames of the VL in file order, as in 091, and keep
//! these numbers when some of them are left out. Two of them break the rule of 091 when the lead
//! ([`leads_ns_e9`]) of the later one is below that of the earlier one by more than the allowance.

use super::super::timing::leads_ns_e9;
use super::super::tolerances::Tolerances;

/// How many frames of the VL before a frame, and how many after it, are looked at with it first.
const BESIDE: usize = 2;

/// The frames of a VL that its BAG does not allow.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Close {
    /// Each frame without which the others looked at keep the BAG; the one found among all others
    /// is the last.
    pub named: Vec<TooClose>,
    /// The later frame of the first two that are too close without those, with the earlier one:
    /// which of them is out of place is not determined.
    pub open: Option<TooClose>,
}

/// A frame of a VL too close to another one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct TooClose {
    /// The number of the frame in the VL.
    pub frame: usize,
    /// The number of the other one, before it or after it.
    pub other: usize,
    /// The stamp of the later one of the two less that of the earlier one, ns.
    pub distance_ns: i64,
    /// The smallest distance the rule allows them, ns.
    pub least_ns: i128,
}

/// A frame of the VL as it is judged.
#[derive(Debug, Clone, Copy)]
struct Judged {
    /// Its lead, ns x 10^9.
    lead_ns_e9: i128,
    /// Its number in the VL.
    number: usize,
    /// Its stamp, ns.
    stamp_ns: i64,
}

/// The rule of 091 for two frames of a VL.
struct Rule<'a> {
    /// The BAG, ns.
    bag_ns: i64,
    /// The jitter, the errors of the stamps and the tolerances of both clocks.
    tolerances: &'a Tolerances,
    /// By how much a lead may be below one before it, ns x 10^9.
    allowance_ns_e9: i128,
}

/// The frames too close in a VL of the BAG `bag_ns` whose frames have the stamps `stamps_ns`, in
/// file order. Its time grows with the number of frames alone.
///
/// Implements: TOR-TXCAP-152, TOR-TXCAP-153
pub(super) fn close_frames(stamps_ns: &[i64], bag_ns: i64, tolerances: &Tolerances) -> Close {
    let rule = Rule {
        bag_ns,
        tolerances,
        allowance_ns_e9: tolerances.widened_ns_e9(0),
    };
    let leads = leads_ns_e9(stamps_ns, bag_ns, tolerances);
    let mut frames: Vec<Judged> = (0..)
        .zip(stamps_ns)
        .zip(leads)
        .map(|((number, &stamp_ns), lead_ns_e9)| Judged {
            lead_ns_e9,
            number,
            stamp_ns,
        })
        .collect();
    let mut named: Vec<TooClose> = frames
        .iter()
        .filter_map(|&one| rule.in_every_pair(beside(&frames, one.number), one))
        .collect();
    let mut left_out = named.iter().map(|named| named.frame).peekable();
    frames.retain(|frame| left_out.next_if_eq(&frame.number).is_none());
    let Some((earlier, later)) = rule.first_pair(&frames) else {
        return Close { named, open: None };
    };
    // A frame in every pair is in this one. Without it no pair is left.
    let alone = |one| rule.in_every_pair(&frames, one);
    let found = alone(earlier).or_else(|| alone(later));
    let open = match found {
        Some(_) => None,
        None => Some(rule.too_close(later, earlier)),
    };
    named.extend(found);
    Close { named, open }
}

/// The frame `number` of all `frames` of a VL with those up to [`BESIDE`] places from it.
fn beside(frames: &[Judged], number: usize) -> &[Judged] {
    let from = number.saturating_sub(BESIDE);
    let to = number.saturating_add(BESIDE).saturating_add(1);
    frames.get(from..to.min(frames.len())).unwrap_or_default()
}

impl Rule<'_> {
    /// Whether `earlier` and `later` are too close to each other.
    fn breaks(&self, earlier: &Judged, later: &Judged) -> bool {
        later.lead_ns_e9.saturating_add(self.allowance_ns_e9) < earlier.lead_ns_e9
    }

    /// `one` of `frames`, which are in file order, with the nearest frame it is too close to, when
    /// it is in every pair of them that is too close and there are two or more.
    ///
    /// The frames too close to it are all before it or all after it: one of each kind would be too
    /// close to each other, a pair without it.
    ///
    /// Implements: TOR-TXCAP-152
    fn in_every_pair(&self, frames: &[Judged], one: Judged) -> Option<TooClose> {
        let (mut pairs, mut nearest) = (0_usize, None);
        // Of the frames looked at, but `one`, that of the largest lead.
        let mut largest: Option<&Judged> = None;
        for frame in frames.iter().filter(|frame| frame.number != one.number) {
            if largest.is_some_and(|largest| self.breaks(largest, frame)) {
                return None;
            }
            if largest.is_none_or(|largest| largest.lead_ns_e9 < frame.lead_ns_e9) {
                largest = Some(frame);
            }
            let is_before = frame.number < one.number;
            let is_pair = if is_before {
                self.breaks(frame, &one)
            } else {
                self.breaks(&one, frame)
            };
            if is_pair {
                pairs = pairs.saturating_add(1);
                if is_before || nearest.is_none() {
                    nearest = Some(frame);
                }
            }
        }
        nearest
            .filter(|_| pairs >= 2)
            .map(|&other| self.too_close(one, other))
    }

    /// The first two of `frames`, which are in file order, that are too close: the first frame too
    /// close to one before it, with the last such one.
    ///
    /// Implements: TOR-TXCAP-153
    fn first_pair(&self, frames: &[Judged]) -> Option<(Judged, Judged)> {
        let mut most_ns_e9 = i128::MIN;
        let later = frames.iter().find(|frame| {
            most_ns_e9 = most_ns_e9.max(frame.lead_ns_e9);
            frame.lead_ns_e9.saturating_add(self.allowance_ns_e9) < most_ns_e9
        })?;
        let mut before = frames.iter().rev().skip_while(|f| f.number >= later.number);
        let earlier = before.find(|frame| self.breaks(frame, later))?;
        Some((*earlier, *later))
    }

    /// `frame` as too close to `other`.
    ///
    /// Implements: TOR-TXCAP-152, TOR-TXCAP-153
    fn too_close(&self, frame: Judged, other: Judged) -> TooClose {
        let (earlier, later) = if frame.number < other.number {
            (frame, other)
        } else {
            (other, frame)
        };
        let bags = i128::try_from(later.number.saturating_sub(earlier.number));
        let due_ns = (bags.unwrap_or(i128::MAX)).saturating_mul(i128::from(self.bag_ns));
        TooClose {
            frame: frame.number,
            other: other.number,
            // Two stamps from 0 to below 2^63 ns: never saturates.
            distance_ns: later.stamp_ns.saturating_sub(earlier.stamp_ns),
            least_ns: self.tolerances.least_step_ns(due_ns),
        }
    }
}
