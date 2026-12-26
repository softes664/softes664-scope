// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The check of the clock of the card in mode adapter (TOR-CAPAG-021, 032): a restart of the port
//! sets that clock anew, and the stamps after it would be of another time.
//!
//! Input: the samples of each read of the clock, the count of transmit timeouts, the clock of the
//! program at each look. Output: nothing while the clock runs on, else the abort.
//!
//! A sample is good when the two clocks of the host around it lie close together. The offset of
//! the card and the time between two offsets come from the same samples (`CLOCK_MONOTONIC_RAW`).
//! How long no good sample came is measured with `CLOCK_MONOTONIC`, in time the program runs.

use crate::ends::{Abort, OsError};
use crate::system::{CLOCK_SAMPLES, ClockSample};

/// The widest good sample: its middle is then at most 5 us from the time of the card's clock
/// (TOR-CAPAG-032).
const SAMPLE_WIDTH_MAX_NS: u64 = 10_000;
/// The part of the limit that two reading errors of 5 us make up (TOR-CAPAG-032).
const READING_ERRORS_NS: i128 = 10_000;
/// The rate error allowed to the clock of the host (TOR-CAPAG-032).
const HOST_RATE_PPB: i128 = 50_000;
/// Parts per billion in one.
const PPB: i128 = 1_000_000_000;
/// The longest time between two good samples (TOR-CAPAG-032).
const GOOD_WITHIN_NS: u64 = 500_000_000;
/// Two looks at the clock further apart than this show that the program was held: no step of its
/// loop takes that long. Time held is no time of the bound (TOR-CAPAG, Terms). Shorter holds, a
/// wait for a lock of the kernel among them, count towards the 500 ms: that can only abort a good
/// recording, never pass a bad one.
const HELD_ABOVE_NS: u64 = 100_000_000;
/// How often the start read and the end read are repeated for a good sample: TOR-CAPAG-032 lets a
/// read with a larger error be repeated and leaves the number open.
const REPEATS_MAX: u32 = 100;

/// What one read of the clock gives: its samples, or why the system gave none.
pub type Answer = Result<[ClockSample; CLOCK_SAMPLES], OsError>;

/// The offset of the clock of the card to that of the host at one time, both doubled: the middle
/// of two whole numbers of ns can be a half.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Offset {
    /// Twice the clock of the host.
    twice_host_ns: i128,
    /// Twice the clock of the card less that of the host.
    twice_offset_ns: i128,
}

impl Offset {
    /// The offset of the narrowest of `samples`, `None` when none is good.
    ///
    /// Implements: TOR-CAPAG-032
    #[must_use]
    pub fn of(samples: &[ClockSample]) -> Option<Offset> {
        // A sample whose clocks run backwards has no width and is not good.
        let width = |sample: &ClockSample| sample.host_after_ns.checked_sub(sample.host_before_ns);
        let narrowest = samples
            .iter()
            .filter(|sample| width(sample).is_some_and(|ns| ns <= SAMPLE_WIDTH_MAX_NS))
            .min_by_key(|sample| width(sample))?;
        // 64-bit numbers: nothing saturates in 128 bits, here or in `check`.
        let twice_host_ns =
            i128::from(narrowest.host_before_ns).saturating_add(narrowest.host_after_ns.into());
        Some(Offset {
            twice_host_ns,
            twice_offset_ns: i128::from(narrowest.card_ns)
                .saturating_mul(2)
                .saturating_sub(twice_host_ns),
        })
    }

    /// Compares this offset with `next`, the one read after it, for a card whose clock is right to
    /// `timebase_ppb`.
    ///
    /// Implements: TOR-CAPAG-032
    fn check(self, next: Offset, timebase_ppb: u32) -> Result<(), Abort> {
        let twice_change_ns = next.twice_offset_ns.saturating_sub(self.twice_offset_ns);
        let twice_elapsed_ns = next.twice_host_ns.saturating_sub(self.twice_host_ns);
        // Twice the limit in units of 10^-9 ns, so that nothing is rounded.
        let limit = READING_ERRORS_NS
            .saturating_mul(2)
            .saturating_mul(PPB)
            .saturating_add(
                HOST_RATE_PPB
                    .saturating_add(timebase_ppb.into())
                    .saturating_mul(twice_elapsed_ns),
            );
        if twice_change_ns.saturating_abs().saturating_mul(PPB) > limit {
            return Err(Abort::ClockStep {
                change_ns: twice_change_ns / 2,
                elapsed_ns: u64::try_from(twice_elapsed_ns / 2).unwrap_or(0),
            });
        }
        Ok(())
    }
}

/// The start read or the end read of the clock: `read` is made again at once until a sample is
/// good, at most `REPEATS_MAX` times.
///
/// # Errors
/// Why the clock could not be read: the error of the system, which is never tried again, or no
/// good sample after the last repeat. At the start it refuses, at the end it aborts.
///
/// Implements: TOR-CAPAG-021, TOR-CAPAG-032
pub fn read_at_once(mut read: impl FnMut() -> Answer) -> Result<Offset, OsError> {
    for _ in 0..=REPEATS_MAX {
        if let Some(offset) = Offset::of(&read()?) {
            return Ok(offset);
        }
    }
    Err(OsError {
        what: "read of the clock of the card".to_owned(),
        why: format!("no sample within {SAMPLE_WIDTH_MAX_NS} ns"),
    })
}

/// The clock of the card during a recording.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CardClock {
    timebase_ppb: u32,
    /// The transmit timeouts of the start read.
    tx_timeouts: u64,
    /// The last good offset.
    offset: Offset,
    /// Where the time without a good sample counts from: the clock before the last good read, or
    /// at the first look after the program was held.
    good_ns: u64,
    /// The last look at the clock.
    looked_ns: u64,
}

impl CardClock {
    /// Begins with the start read: its `offset`, made when the clock was `now_ns`, and its count of
    /// transmit timeouts. `timebase_ppb` is that of the line of the configuration file used.
    ///
    /// Implements: TOR-CAPAG-032
    #[must_use]
    pub fn new(offset: Offset, tx_timeouts: u64, timebase_ppb: u32, now_ns: u64) -> CardClock {
        CardClock {
            timebase_ppb,
            tx_timeouts,
            offset,
            good_ns: now_ns,
            looked_ns: now_ns,
        }
    }

    /// Takes a look of the program at its clock. Every pass makes at least one.
    ///
    /// Implements: TOR-CAPAG-032
    pub fn look(&mut self, now_ns: u64) {
        if now_ns.saturating_sub(self.looked_ns) > HELD_ABOVE_NS {
            self.good_ns = now_ns;
        }
        self.looked_ns = now_ns;
    }

    /// Takes the answer of a read in the window, made between the clocks `before_ns` and
    /// `after_ns`. Returns whether a sample was good; if not, the next pass reads again.
    ///
    /// # Errors
    /// The abort when the system gave no answer, the clock made a step, or the next good sample
    /// did not come within 500 ms.
    ///
    /// Implements: TOR-CAPAG-021, TOR-CAPAG-032
    pub fn read(&mut self, answer: Answer, before_ns: u64, after_ns: u64) -> Result<bool, Abort> {
        let offset = Offset::of(&answer.map_err(Abort::Unread)?);
        self.look(before_ns);
        if let Some(offset) = offset {
            self.follow(offset)?;
        }
        self.look(after_ns);
        let elapsed_ns = after_ns.saturating_sub(self.good_ns);
        let is_late = if offset.is_some() {
            elapsed_ns > GOOD_WITHIN_NS
        } else {
            // The next sample would come later still.
            elapsed_ns >= GOOD_WITHIN_NS
        };
        if is_late {
            return Err(Abort::ClockUnsteady { elapsed_ns });
        }
        if offset.is_some() {
            // A hold inside this read has moved it further already.
            self.good_ns = self.good_ns.max(before_ns);
        }
        Ok(offset.is_some())
    }

    /// Takes `offset`, the next good one: of a read in the window or of the end read.
    ///
    /// # Errors
    /// The abort when the clock made a step since the good offset before.
    ///
    /// Implements: TOR-CAPAG-032
    pub fn follow(&mut self, offset: Offset) -> Result<(), Abort> {
        self.offset.check(offset, self.timebase_ppb)?;
        self.offset = offset;
        Ok(())
    }

    /// Takes the count of transmit timeouts `now`.
    ///
    /// # Errors
    /// The abort when it is above the start read: the driver restarted the port, whether the clock
    /// shows a step or not.
    ///
    /// Implements: TOR-CAPAG-032
    pub fn tx_timeouts(&self, now: u64) -> Result<(), Abort> {
        if now > self.tx_timeouts {
            return Err(Abort::TransmitTimeout {
                before: self.tx_timeouts,
                now,
            });
        }
        Ok(())
    }
}

#[cfg(test)]
#[expect(
    clippy::arithmetic_side_effects,
    reason = "test arithmetic on the times and offsets of the samples it builds"
)]
mod tests;
