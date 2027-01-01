// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The frames the card dropped and those the losses of the link damaged (TOR-CAPAG-020, 021, 028,
//! 030, 031, 034).
//!
//! Input: the reads of the counters of the card and, between them, those of the loss count, in the
//! order they were made. Output: `isb_ifdrop` and D of the totals, or the abort when a counter
//! fell, the end read is not fresh from the card or D does not fit in 32 bits.
//!
//! The damage value of a read is `rx_errors` + RFC + RJC. Its increase inside a loss window is D,
//! its increase outside belongs to `isb_ifdrop`, with that of `rx_missed_errors` over the whole
//! recording. A loss window runs from the last fresh read made at least 1 s before a loss was
//! found to the first one made at least 1 s after the carrier was next read present. Windows that
//! overlap are one here: a loss found inside a window prolongs it, and a new window never begins
//! before the read that closed the one before.

use std::collections::VecDeque;

use crate::ends::Abort;
use crate::losses::in_32_bits;
use crate::system::{CardRead, LinkRead, Refresh};

/// The time between a loss and the reads around its window (TOR-CAPAG-028), far longer than the
/// card takes to show an event in its counters.
const MARGIN_NS: u64 = 1_000_000_000;

/// What the counters of the card say of the whole recording.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CardTotals {
    /// The frames dropped outside the loss windows, `isb_ifdrop`.
    pub drops: u64,
    /// D, the damage inside them.
    pub damaged: u32,
}

/// A fresh read of the counters that a loss window can begin with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Kept {
    /// The clock after the read.
    after_ns: u64,
    /// Its damage value.
    damage: u64,
}

/// Whether the recording is inside a loss window.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Place {
    Outside {
        /// Where a window begins when no read of `later` is old enough: the start read, the read
        /// that closed the last window, or a read that is old enough for every loss to come.
        oldest: Kept,
        /// The fresh reads after it, the oldest first.
        later: VecDeque<Kept>,
    },
    Inside {
        /// The damage value at the begin of the window.
        from: u64,
        /// The clock after the carrier was next read present, `None` while it was not.
        present_ns: Option<u64>,
    },
}

/// The counters of the card and the loss windows so far.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LossWindows {
    start: CardRead,
    /// The read made last, fresh or not.
    last: CardRead,
    place: Place,
    /// The damage in the windows closed.
    damaged: u64,
}

impl LossWindows {
    /// Begins with the start read. One that is not fresh counts as one without the carrier: its
    /// values are those the driver held, and the recording begins inside a loss window. `None` when
    /// the counters do not fit in 64 bits together.
    ///
    /// Implements: TOR-CAPAG-020, TOR-CAPAG-028, TOR-CAPAG-034
    #[must_use]
    pub fn new(start: &CardRead) -> Option<LossWindows> {
        let damage = damage_value(start)?;
        let place = if start.refresh == Refresh::Done {
            Place::outside(start, damage)
        } else {
            Place::Inside {
                from: damage,
                present_ns: None,
            }
        };
        Some(LossWindows {
            start: *start,
            last: *start,
            place,
            damaged: 0,
        })
    }

    /// Takes the read of a pass, the first where a loss made it look twice; `raised` says that it
    /// found a loss.
    ///
    /// Implements: TOR-CAPAG-028
    pub fn pass(&mut self, read: &LinkRead, raised: bool) {
        if raised {
            self.place = Place::Inside {
                from: self.place.window_from(read),
                present_ns: None,
            };
        }
        // The kernel takes the carrier away before it raises the count, so a carrier present in
        // the read that found the loss, which only the end read may be, is there again.
        if let Place::Inside { present_ns, .. } = &mut self.place
            && read.carrier
            && present_ns.is_none()
        {
            *present_ns = Some(read.carrier_after_ns);
        }
    }

    /// Takes a read of the counters in the window. One that is not fresh neither begins nor closes
    /// a loss window.
    ///
    /// # Errors
    /// The abort when a counter fell or their sum does not fit in 64 bits.
    ///
    /// Implements: TOR-CAPAG-021, TOR-CAPAG-028, TOR-CAPAG-034
    pub fn card(&mut self, read: &CardRead) -> Result<(), Abort> {
        self.not_fallen(read)?;
        if read.refresh != Refresh::Done {
            return Ok(());
        }
        let damage = damage_value(read).ok_or(Abort::CountersTooLarge)?;
        match &mut self.place {
            Place::Outside { oldest, later } => {
                later.push_back(Kept {
                    after_ns: read.after_ns,
                    damage,
                });
                // A read old enough for a loss found now is so for every later one.
                while let Some(next) = later.front().copied()
                    && at_least_margin(next.after_ns, read.after_ns)
                {
                    *oldest = next;
                    later.pop_front();
                }
            }
            Place::Inside {
                from,
                present_ns: Some(present_ns),
            } if at_least_margin(*present_ns, read.before_ns) => {
                self.damaged = self.damaged.saturating_add(damage.saturating_sub(*from));
                self.place = Place::outside(read, damage);
            }
            Place::Inside { .. } => {}
        }
        Ok(())
    }

    /// Takes the end read, which closes an open window; `raised` says that it found a loss itself.
    ///
    /// # Errors
    /// The abort when a counter fell, the read is not fresh, the counters do not fit in 64 bits
    /// or D is above 4294967295.
    ///
    /// Implements: TOR-CAPAG-020, TOR-CAPAG-021, TOR-CAPAG-028, TOR-CAPAG-030, TOR-CAPAG-034
    pub fn end(mut self, read: &CardRead, raised: bool) -> Result<CardTotals, Abort> {
        self.not_fallen(read)?;
        match read.refresh {
            Refresh::Done => {}
            Refresh::NoCarrier => return Err(Abort::NoCarrierAtEnd),
            Refresh::CountChanged => return Err(Abort::LossInEndRead),
            Refresh::SpeedUnknown => return Err(Abort::NoSpeedAtEnd),
        }
        let damage = damage_value(read).ok_or(Abort::CountersTooLarge)?;
        self.pass(&read.link, raised);
        if let Place::Inside { from, .. } = self.place {
            self.damaged = self.damaged.saturating_add(damage.saturating_sub(from));
        }
        let started = damage_value(&self.start).ok_or(Abort::CountersTooLarge)?;
        // The windows do not overlap and no counter fell, so D is a part of this increase.
        let outside = damage.saturating_sub(started).saturating_sub(self.damaged);
        let missed = read.missed.saturating_sub(self.start.missed);
        let drops = missed.checked_add(outside).ok_or(Abort::CountersTooLarge)?;
        Ok(CardTotals {
            drops,
            damaged: in_32_bits("damaged frames", self.damaged)?,
        })
    }

    /// Compares each counter of `read` with the read before it, fresh or not: a sum would hide one
    /// that fell while another rose.
    ///
    /// Implements: TOR-CAPAG-021
    fn not_fallen(&mut self, read: &CardRead) -> Result<(), Abort> {
        let last = &self.last;
        for (counter, before, now) in [
            ("rx_missed_errors", last.missed, read.missed),
            ("rx_errors", last.errors, read.errors),
            ("RFC", last.rfc.into(), read.rfc.into()),
            ("RJC", last.rjc.into(), read.rjc.into()),
        ] {
            if now < before {
                return Err(Abort::CounterFell {
                    counter,
                    before,
                    now,
                });
            }
        }
        self.last = *read;
        Ok(())
    }
}

impl Place {
    /// Outside every loss window from `read` on, whose damage value is `damage`.
    ///
    /// Implements: TOR-CAPAG-028
    fn outside(read: &CardRead, damage: u64) -> Place {
        Place::Outside {
            oldest: Kept {
                after_ns: read.after_ns,
                damage,
            },
            later: VecDeque::new(),
        }
    }

    /// The damage value at the begin of the window of a loss that `read` found.
    ///
    /// Implements: TOR-CAPAG-028
    fn window_from(&self, read: &LinkRead) -> u64 {
        match self {
            Place::Outside { oldest, later } => later
                .iter()
                .rev()
                .find(|kept| at_least_margin(kept.after_ns, read.before_ns))
                .map_or(oldest.damage, |kept| kept.damage),
            Place::Inside { from, .. } => *from,
        }
    }
}

/// Whether `later_ns` is at least 1 s after `earlier_ns`.
///
/// Implements: TOR-CAPAG-028
fn at_least_margin(earlier_ns: u64, later_ns: u64) -> bool {
    later_ns.saturating_sub(earlier_ns) >= MARGIN_NS
}

/// The damaged frames `read` counts: `rx_errors` + RFC + RJC; `None` above 64 bits.
///
/// Implements: TOR-CAPAG-020
fn damage_value(read: &CardRead) -> Option<u64> {
    read.errors
        .checked_add(read.rfc.into())
        .and_then(|sum| sum.checked_add(read.rjc.into()))
}

#[cfg(test)]
#[expect(
    clippy::arithmetic_side_effects,
    reason = "test arithmetic on the random reads and their judge"
)]
mod series;
#[cfg(test)]
#[expect(
    clippy::arithmetic_side_effects,
    reason = "test arithmetic on the times and counters of the reads it builds"
)]
mod tests;
