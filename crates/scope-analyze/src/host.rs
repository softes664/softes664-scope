// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The time of the host that a stamp of a capture stands for (TOR-TXCAP-117): how far the clock of
//! the card and that of the host may run apart (TOR-TXCAP-128), and the readings of the one
//! against the other.
//!
//! All sums are of numbers of 128 bits. The times are below 2^63 and the factors below 2^31, so no
//! step here saturates.

use crate::PPB_IN_ONE;
use crate::pcapng::{Reading, Setup};

/// The most the clock of the host is off in rate, ppb.
const HOST_PPB: i128 = 50_000;

/// The rates of the clock of a card and of that of the host, each as far off as it may be.
#[derive(Debug, Clone, Copy)]
pub struct Rates {
    /// The sum of what the two are off, ppb.
    apart_ppb: i128,
    /// The rate of the slowest clock of the card, ppb of the right one.
    slowest_ppb: i128,
}

impl Rates {
    /// The rates of a card clock that is off by at most `timebase_ppb`, itself at most the 100 000
    /// a set-up line may give.
    pub fn new(timebase_ppb: u32) -> Rates {
        let timebase_ppb = i128::from(timebase_ppb);
        Rates {
            apart_ppb: timebase_ppb.saturating_add(HOST_PPB),
            slowest_ppb: i128::from(PPB_IN_ONE).saturating_sub(timebase_ppb),
        }
    }

    /// The most the host time that passes in `distance_ns`, 0 or more, of card time differs from
    /// it: a whole number of ns, rounded up.
    ///
    /// Implements: TOR-TXCAP-117
    pub fn error_ns(self, distance_ns: i128) -> i128 {
        let rounded_up = distance_ns
            .saturating_mul(self.apart_ppb)
            .saturating_add(self.slowest_ppb.saturating_sub(1))
            .checked_div(self.slowest_ppb);
        // A clock that may stand still bounds nothing; no set-up line allows one.
        rounded_up.unwrap_or(i128::MAX)
    }

    /// `ahead_ns`, how far one clock is ahead of the other at the card time `card_ns`, less what
    /// the rates may have made of it since the card time 0, in ns x 10^9 x the slowest rate.
    ///
    /// Not rounded: the difference of two results holds the exact error of the time between them,
    /// which [`error_ns`](Rates::error_ns) rounds up.
    ///
    /// Implements: TOR-TXCAP-128
    pub(crate) fn scaled_lead(self, ahead_ns: i128, card_ns: i128) -> i128 {
        ahead_ns
            .saturating_mul(self.slowest_ppb)
            .saturating_sub(card_ns.saturating_mul(self.apart_ppb))
    }
}

/// The host times from one to another; those of a frame are the ones between which its first bit
/// was on the wire.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Interval {
    /// The earliest, ns.
    pub low_ns: i128,
    /// The latest, ns.
    pub high_ns: i128,
}

impl Interval {
    /// The sum of its two ends, ns: twice its middle, so that no half is lost.
    pub(crate) fn twice_middle_ns(self) -> i128 {
        self.low_ns.saturating_add(self.high_ns)
    }
}

/// The clock of the host as the readings of a capture show it.
#[derive(Debug, Clone, Copy)]
pub struct HostClock<'a> {
    /// At least one, their card times rising.
    readings: &'a [Reading],
    covered: Interval,
    /// The most a stamp is off, ns.
    acc_ns: i128,
    rates: Rates,
}

impl<'a> HostClock<'a> {
    /// The clock by the `readings` of a capture of the set-up `setup`; `None` without a reading.
    pub fn new(readings: &'a [Reading], setup: &Setup<'_>) -> Option<HostClock<'a>> {
        let (first, last) = (readings.first()?, readings.last()?);
        Some(HostClock {
            readings,
            covered: Interval {
                low_ns: first.after_ns.into(),
                high_ns: last.before_ns.into(),
            },
            acc_ns: setup.stamp_acc_ns.into(),
            rates: Rates::new(setup.timebase_ppb),
        })
    }

    /// The host time in which the capture holds every frame of its wire: from the end of its first
    /// reading to the start of its last one. With one reading alone there is no such time, and the
    /// low end is not below the high one.
    pub fn covered(&self) -> Interval {
        self.covered
    }

    /// The host times of a frame of the stamp `stamp_ns`. The low end is never above the high one
    /// for the readings of a decoded capture.
    ///
    /// Implements: TOR-TXCAP-117
    pub fn interval(&self, stamp_ns: i64) -> Interval {
        let stamp_ns = i128::from(stamp_ns);
        let earliest = stamp_ns.saturating_sub(self.acc_ns);
        let latest = stamp_ns.saturating_add(self.acc_ns);
        // One reading at least stands beside each time, so neither start is ever the result.
        let lows = self.beside(earliest).map(|(low, _)| low);
        let highs = self.beside(latest).map(|(_, high)| high);
        Interval {
            low_ns: lows.fold(i128::MIN, i128::max),
            high_ns: highs.fold(i128::MAX, i128::min),
        }
    }

    /// The earliest and the latest host time of the card time `card_ns`, by the last reading not
    /// above it and by the first one above it, as far as each exists.
    fn beside(&self, card_ns: i128) -> impl Iterator<Item = (i128, i128)> {
        let is_former = |r: &Reading| i128::from(r.card_ns) <= card_ns;
        let above = self.readings.partition_point(is_former);
        let former = above.checked_sub(1).and_then(|i| self.readings.get(i));
        let latter = self.readings.get(above);
        let rates = self.rates;
        former.into_iter().chain(latter).map(move |r| {
            // Below 0 from the latter reading back.
            let passed = card_ns.saturating_sub(r.card_ns.into());
            let error = rates.error_ns(passed.saturating_abs());
            let low = i128::from(r.before_ns).saturating_add(passed);
            let high = i128::from(r.after_ns).saturating_add(passed);
            (low.saturating_sub(error), high.saturating_add(error))
        })
    }
}

#[cfg(test)]
#[expect(
    clippy::arithmetic_side_effects,
    reason = "test arithmetic on the times of the readings it builds"
)]
mod tests;
