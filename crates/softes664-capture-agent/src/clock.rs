// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The check of the clock of the card in mode adapter (TOR-CAPAG-021, 032): a restart of the port
//! sets that clock anew, and the stamps after it would be of another time.
//!
//! Input: the samples of each read of the clock, the count of transmit timeouts, the clock of the
//! program at each look. Output: the readings while the clock runs on, else the abort.
//!
//! A sample is good, and then a reading, when the two clocks of the host around it lie close
//! together. The offset of the card and the time between two offsets come from the same readings
//! (`CLOCK_MONOTONIC_RAW`).
//! How long no good sample came is measured with `CLOCK_MONOTONIC`, in time the program runs.

use crate::driver::KnownDriver;
use crate::ends::{Abort, OsError};
use crate::system::{CLOCK_SAMPLES, ClockSample};

/// The widest good reading: the middle of its host times is then at most 5 us from the moment the
/// clock of the card took the value read (TOR-CAPAG-032, 035).
const READING_WIDTH_MAX_NS: u64 = 10_000;
/// The part of the limit that two reading errors of 5 us make up (TOR-CAPAG-032).
const READING_ERRORS_NS: u128 = 10_000;
/// The rate error allowed to the clock of the host (TOR-CAPAG-032).
const HOST_RATE_PPB: u128 = 50_000;
/// 10^9 less [`HOST_RATE_PPB`]: a slow clock of the host shows less time than passed.
const PPB_OF_A_SLOW_HOST: u128 = 999_950_000;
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

/// One reading of the clock of the card: it took the value `card_ns` when the clock of the host was
/// between `before_ns` and `after_ns` (TOR-CAPAG-032, 035).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reading {
    /// The clock of the card.
    pub card_ns: u64,
    /// The clock of the host just before the read.
    pub read_ns: u64,
    /// One step of the clock of the card earlier: the value read can be that old.
    pub before_ns: u64,
    /// The clock of the host just after the read.
    pub after_ns: u64,
}

impl Reading {
    /// The narrowest of `samples`, made of a card of `driver`; `None` when none is good.
    ///
    /// Implements: TOR-CAPAG-032, TOR-CAPAG-035
    #[must_use]
    pub fn of(samples: &[ClockSample], driver: KnownDriver) -> Option<Reading> {
        samples
            .iter()
            .filter_map(|sample| {
                // A sample whose clocks run backwards has no width and is not good.
                let read_width_ns = sample.host_after_ns.checked_sub(sample.host_before_ns)?;
                let reading = Reading {
                    card_ns: sample.card_ns,
                    read_ns: sample.host_before_ns,
                    before_ns: sample.host_before_ns.checked_sub(driver.clock_step_ns())?,
                    after_ns: sample.host_after_ns,
                };
                Some((read_width_ns, reading))
            })
            .min_by_key(|(read_width_ns, _)| *read_width_ns)
            .map(|(_, reading)| reading)
            .filter(|reading| {
                reading.after_ns.saturating_sub(reading.before_ns) <= READING_WIDTH_MAX_NS
            })
    }

    /// Twice the offset, the clock of the card less the middle of the host times: the middle of two
    /// whole numbers of ns can be a half.
    fn twice_offset_ns(self) -> i128 {
        // 64-bit numbers: nothing saturates in 128 bits.
        i128::from(self.card_ns)
            .saturating_mul(2)
            .saturating_sub(self.before_ns.into())
            .saturating_sub(self.after_ns.into())
    }

    /// Compares this reading with `next`, the one made after it, for a card whose clock is right to
    /// `timebase_ppb`.
    ///
    /// Implements: TOR-CAPAG-032
    fn check(self, next: Reading, timebase_ppb: u32) -> Result<(), Abort> {
        let twice_change_ns = next
            .twice_offset_ns()
            .saturating_sub(self.twice_offset_ns());
        let elapsed_ns = next.after_ns.saturating_sub(self.read_ns);
        let limit_ns = u128::from(elapsed_ns)
            .saturating_mul(HOST_RATE_PPB.saturating_add(timebase_ppb.into()))
            .div_ceil(PPB_OF_A_SLOW_HOST)
            .saturating_add(READING_ERRORS_NS);
        if twice_change_ns.unsigned_abs() > limit_ns.saturating_mul(2) {
            return Err(Abort::ClockStep {
                change_ns: twice_change_ns / 2,
                elapsed_ns,
            });
        }
        Ok(())
    }
}

/// The start read or the end read of the clock of a card of `driver`: `read` is made again at once
/// until a sample is good, at most `REPEATS_MAX` times.
///
/// # Errors
/// Why the clock could not be read: the error of the system, which is never tried again, or no
/// good sample after the last repeat. At the start it refuses, at the end it aborts.
///
/// Implements: TOR-CAPAG-021, TOR-CAPAG-032
pub fn read_at_once(
    driver: KnownDriver,
    mut read: impl FnMut() -> Answer,
) -> Result<Reading, OsError> {
    for _ in 0..=REPEATS_MAX {
        if let Some(reading) = Reading::of(&read()?, driver) {
            return Ok(reading);
        }
    }
    Err(OsError {
        what: "read of the clock of the card".to_owned(),
        why: format!("no sample within {READING_WIDTH_MAX_NS} ns"),
    })
}

/// The clock of the card during a recording.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CardClock {
    driver: KnownDriver,
    timebase_ppb: u32,
    /// The transmit timeouts of the start read.
    tx_timeouts: u64,
    /// The last reading.
    reading: Reading,
    /// Where the time without a good sample counts from: the clock before the last good read, or
    /// at the first look after the program was held.
    good_ns: u64,
    /// The last look at the clock.
    looked_ns: u64,
}

impl CardClock {
    /// Begins with the start read of a card of `driver`: its `reading`, made when the clock was
    /// `now_ns`, and its count of transmit timeouts. `timebase_ppb` is that of the line of the
    /// configuration file used.
    ///
    /// Implements: TOR-CAPAG-032
    #[must_use]
    pub fn new(
        driver: KnownDriver,
        reading: Reading,
        tx_timeouts: u64,
        timebase_ppb: u32,
        now_ns: u64,
    ) -> CardClock {
        CardClock {
            driver,
            timebase_ppb,
            tx_timeouts,
            reading,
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
    /// `after_ns`. Returns the reading; without a good sample there is none, and the next pass reads
    /// again.
    ///
    /// # Errors
    /// The abort when the system gave no answer, the clock made a step, or the next good sample
    /// did not come within 500 ms.
    ///
    /// Implements: TOR-CAPAG-021, TOR-CAPAG-032
    pub fn read(
        &mut self,
        answer: Answer,
        before_ns: u64,
        after_ns: u64,
    ) -> Result<Option<Reading>, Abort> {
        let reading = Reading::of(&answer.map_err(Abort::Unread)?, self.driver);
        self.look(before_ns);
        if let Some(reading) = reading {
            self.follow(reading)?;
        }
        self.look(after_ns);
        let elapsed_ns = after_ns.saturating_sub(self.good_ns);
        let is_late = if reading.is_some() {
            elapsed_ns > GOOD_WITHIN_NS
        } else {
            // The next sample would come later still.
            elapsed_ns >= GOOD_WITHIN_NS
        };
        if is_late {
            return Err(Abort::ClockUnsteady { elapsed_ns });
        }
        if reading.is_some() {
            // A hold inside this read has moved it further already.
            self.good_ns = self.good_ns.max(before_ns);
        }
        Ok(reading)
    }

    /// Takes the look of the program at its clock when it finds the stop request: the window has no
    /// read of the clock of the card after it.
    ///
    /// # Errors
    /// The abort when the next good sample was due before.
    ///
    /// Implements: TOR-CAPAG-032
    pub fn stop(&mut self, now_ns: u64) -> Result<(), Abort> {
        self.look(now_ns);
        let elapsed_ns = now_ns.saturating_sub(self.good_ns);
        if elapsed_ns > GOOD_WITHIN_NS {
            return Err(Abort::ClockUnsteady { elapsed_ns });
        }
        Ok(())
    }

    /// Takes `reading`, the next one: of the window or of the end read.
    ///
    /// # Errors
    /// The abort when the clock made a step since the reading before.
    ///
    /// Implements: TOR-CAPAG-032
    pub fn follow(&mut self, reading: Reading) -> Result<(), Abort> {
        self.reading.check(reading, self.timebase_ppb)?;
        self.reading = reading;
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
