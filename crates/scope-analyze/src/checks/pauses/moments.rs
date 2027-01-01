// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The moments of the TX entries in a recording (TOR-TXCAP-148, 149, 151): the clock map of some
//! frames with its offset, which makes the smallest delay of these frames 0.
//!
//! All numbers are exact fractions with the denominator of the slope; every step is checked, and
//! one out of range gives `None`.

use super::hull::{ClockMap, Point};

/// A clock map with its offset.
#[derive(Debug, Clone, Copy)]
pub(in crate::checks) struct Moments {
    map: ClockMap,
    /// The frame of the smallest delay: its stamp is the moment of its entry.
    earliest: Point,
    /// The delay of that frame without the offset, in ns times the denominator of the slope.
    least_ns_q: i128,
}

/// How far a stamp lies from the moment of an entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::checks) struct Distance {
    /// The stamp less the moment, in ns times `q`.
    ns_q: i128,
    /// The denominator, above 0.
    q: i64,
}

impl Moments {
    /// Those under `map` when the smallest delay of `frames` is 0; `None` without a frame.
    ///
    /// Implements: TOR-TXCAP-148
    pub(in crate::checks) fn of(
        map: ClockMap,
        frames: impl IntoIterator<Item = Point>,
    ) -> Option<Moments> {
        let mut least: Option<(i128, Point)> = None;
        for frame in frames {
            let delay_ns_q = map.slope.delay(frame)?;
            if least.is_none_or(|(least_ns_q, _)| delay_ns_q < least_ns_q) {
                least = Some((delay_ns_q, frame));
            }
        }
        let (least_ns_q, earliest) = least?;
        Some(Moments {
            map,
            earliest,
            least_ns_q,
        })
    }

    /// The distance of a frame from the moment of its entry: its delay, when it is one of those the
    /// map is of.
    pub(in crate::checks) fn distance(&self, frame: Point) -> Option<Distance> {
        let slope = self.map.slope;
        Some(Distance {
            ns_q: slope.delay(frame)?.checked_sub(self.least_ns_q)?,
            q: slope.q,
        })
    }

    /// The moment of the entry at `e_us` as a stamp, ns, rounded down.
    ///
    /// Implements: TOR-TXCAP-149
    pub(in crate::checks) fn stamp_ns(&self, e_us: i64) -> Option<i64> {
        let slope = self.map.slope;
        let after_ns_q = slope.p.checked_mul(i128::from(e_us))?;
        let moment_ns_q = after_ns_q.checked_add(self.least_ns_q)?;
        i64::try_from(moment_ns_q.checked_div_euclid(i128::from(slope.q))?).ok()
    }

    /// The entry time, rounded down to a whole us, whose moment is the stamp `s_ns`: that of every
    /// entry at this time or before it is not after the stamp, that of every later one is.
    pub(in crate::checks) fn entry_us(&self, s_ns: i64) -> Option<i64> {
        self.map.entry_us(self.earliest, s_ns)
    }
}

impl Distance {
    /// The distance in whole ns, rounded away from 0; below 0 for a stamp before the moment.
    ///
    /// Implements: TOR-TXCAP-148, TOR-TXCAP-151
    pub(in crate::checks) fn away_from_0_ns(self) -> Option<i64> {
        let ns = self
            .ns_q
            .unsigned_abs()
            .div_ceil(u128::from(self.q.unsigned_abs()));
        let ns = i64::try_from(ns).ok()?;
        if self.ns_q < 0 {
            ns.checked_neg()
        } else {
            Some(ns)
        }
    }

    /// Whether it is longer than `other`, one of the same [`Moments`], to whichever side.
    pub(in crate::checks) fn is_longer(self, other: Distance) -> bool {
        self.ns_q.unsigned_abs() > other.ns_q.unsigned_abs()
    }
}
