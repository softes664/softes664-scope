// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The one entry at which each frame of a VL that counts can be in range, whichever frames are out
//! of range.
//!
//! The offset of a frame is its stamp less the time of its entry. Of 2 x m + 1 successive long
//! frames (TOR-TXCAP-145) more than half are in range (146), so the median of their offsets lies
//! between those of two frames in range. A frame near them in time has its own offset near that
//! median: a long frame, whose entries lie as far apart as the schedule repeats, can have one
//! entry there, and of each other VL that counts two entries are left, of which one at most agrees
//! with more than half of these long frames.

use std::collections::BTreeSet;
use std::ops::Bound;

use super::against::{Against, Held};
use super::{Case, Fitting};

/// The median of an odd number of offsets that move on through the file.
struct Median {
    /// The offsets, ns, each with the number of its frame.
    held: BTreeSet<(i64, usize)>,
    /// The one in the middle.
    middle: (i64, usize),
}

impl Median {
    /// That of `offsets_ns`, of the frames from 0 on.
    fn new(offsets_ns: &[i64]) -> Option<Median> {
        let held: BTreeSet<_> = offsets_ns.iter().copied().zip(0..).collect();
        let middle = held.iter().nth(held.len() / 2).copied()?;
        Some(Median { held, middle })
    }

    /// Puts `new` in the place of `old`, one of the offsets held.
    fn replace(&mut self, old: (i64, usize), new: (i64, usize)) -> Option<()> {
        self.held.insert(new);
        // With one more on its side the middle moves there, unless the old one was on that side.
        let middle = self.middle;
        if new > middle && old <= middle {
            let after = (Bound::Excluded(middle), Bound::Unbounded);
            self.middle = *self.held.range(after).next()?;
        } else if new < middle && old >= middle {
            self.middle = *self.held.range(..middle).next_back()?;
        }
        self.held.remove(&old);
        Some(())
    }
}

/// The long frames on their entries.
struct Laid {
    /// The number of the entry of each among those of its VL.
    entries: Vec<i64>,
    /// The long frames with their entries, held against the other frames.
    held: Held,
    /// The median offset of the 2 x m + 1 long frames from each on, ns, as far as so many follow.
    medians_ns: Vec<i64>,
}

impl Case<'_> {
    /// The offsets of the first 2 x m + 1 long frames, ns, each from `cut_ns` up to the time after
    /// which the schedule repeats.
    ///
    /// The offsets of those in range lie within less than two thirds of that time. Where the cut is
    /// not among them, one shift of the schedule by whole repeats gives all of them.
    pub(in crate::checks::unfit) fn first_offsets_ns(&self, cut_ns: i64) -> Option<Vec<i64>> {
        let first = self.long.get(..self.numbers.long.window())?;
        let offset_ns = |&frame: &usize| {
            let first_ns = self.sent(frame)?.e_ns(0)?;
            let beyond_ns = (self.s_ns(frame)?)
                .checked_sub(first_ns)?
                .checked_sub(cut_ns)?;
            cut_ns.checked_add(beyond_ns.checked_rem_euclid(self.repeat_ns)?)
        };
        first.iter().map(offset_ns).collect()
    }

    /// For each frame of a VL that counts the entry of its VL at which it can be in range when the
    /// first long frames have the offsets `first_ns`; the inner `None` for one that can be so at no
    /// entry, the outer one when a number is out of range.
    ///
    /// Implements: TOR-TXCAP-146
    pub(super) fn lay(&self, first_ns: Vec<i64>) -> Option<Vec<Option<i64>>> {
        let long = self.lay_long(first_ns)?;
        let mut against = Against::new(self.agreement, &long.held)?;
        let mut entries = Vec::with_capacity(self.counting.len());
        let mut long_entries = long.entries.iter();
        let mut long_before = 0;
        for &frame in &self.counting {
            if self.numbers.long.has(self.vl(frame)) {
                entries.push(Some(*long_entries.next()?));
                long_before = self.long.len().checked_sub(long_entries.len())?;
            } else {
                let fitting = self.lay_other(frame, long_before, &long, &mut against)?;
                entries.push(fitting.entry());
            }
        }
        Some(entries)
    }

    /// The long frames on their entries, the first ones with the offsets `offsets_ns`.
    fn lay_long(&self, mut offsets_ns: Vec<i64>) -> Option<Laid> {
        let window = offsets_ns.len();
        let mut median = Median::new(&offsets_ns)?;
        let mut medians_ns = vec![median.middle.0];
        for (number, &frame) in self.long.iter().enumerate().skip(window) {
            let latest_ns = self.s_ns(frame)?.checked_sub(median.middle.0)?;
            let sent = self.sent(frame)?;
            let entry = sent.last_until_ns(latest_ns.checked_add(self.below_ns)?)?;
            let offset_ns = self.s_ns(frame)?.checked_sub(sent.e_ns(entry)?)?;
            let gone = number.checked_sub(window)?;
            median.replace((*offsets_ns.get(gone)?, gone), (offset_ns, number))?;
            offsets_ns.push(offset_ns);
            medians_ns.push(median.middle.0);
        }
        let mut entries = Vec::with_capacity(offsets_ns.len());
        let mut held = Held::new();
        for (&frame, &offset_ns) in self.long.iter().zip(&offsets_ns) {
            let s_ns = self.s_ns(frame)?;
            let e_ns = s_ns.checked_sub(offset_ns)?;
            entries.push(self.sent(frame)?.last_until_ns(e_ns)?);
            held.push(&self.agreement, s_ns, Some(e_ns));
        }
        Some(Laid {
            entries,
            held,
            medians_ns,
        })
    }

    /// The entry of `frame`, of a VL that counts and no long frame, before which the file has
    /// `long_before` long frames: of the two beside the median of the long frames around it the one
    /// that agrees with more than half of them. `None` when a number is out of range.
    ///
    /// These are 2 x m + 1 successive ones, beginning at the first from which on none has a stamp
    /// more than S below that of the frame; none of them has one more than S above it either. The
    /// order in the file stands for that of the entries: it is the same for frames in range, and
    /// of the others fewer agree by it.
    fn lay_other(
        &self,
        frame: usize,
        long_before: usize,
        long: &Laid,
        against: &mut Against<'_>,
    ) -> Option<Fitting> {
        let s_ns = self.s_ns(frame)?;
        let from_ns = s_ns.checked_sub(self.numbers.s_ns)?;
        let near = self.least_from_ns.partition_point(|&least| least < from_ns);
        let start = near.min(long.medians_ns.len().checked_sub(1)?);
        let end = start.checked_add(self.numbers.long.window())?;
        let middle = long_before.clamp(start, end);
        let sent = self.sent(frame)?;
        let before = sent.last_until_ns(s_ns.checked_sub(*long.medians_ns.get(start)?)?)?;
        for entry in [before, before.checked_add(1)?] {
            let at = self.agreement.sides(s_ns, sent.e_ns(entry)?);
            if against.disagreeing(start..middle, middle..end, at)? <= self.numbers.long.entries {
                return Some(Fitting::At(entry));
            }
        }
        Some(Fitting::Nowhere)
    }
}
