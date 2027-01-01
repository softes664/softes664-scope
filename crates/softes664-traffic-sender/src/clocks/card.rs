// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The clock of a card against the raw clock of the machine: a rule without a clock of its own, which is
//! told what was read and says what the card's clock will show at a time to come.
//!
//! Nobody sets the clock of the card or its rate during a sending. Only a restart of the card does, to the
//! system time (`igb_ptp_reset`), and it takes the link before that.

use std::collections::VecDeque;

use crate::host::ClockReading;

/// A reading that took longer is none: the clock may have been read at any moment of it.
const WIDEST_NS: i64 = 5_000;
/// A reading that is further off the line does not belong to it.
const LINE_NS: i64 = 2_000;
/// So many readings in a row have to lie on a line before frames go by it.
const RIGHT_AFTER: u32 = 5;
/// A clock that is further off a line by which frames may still wait in the card is not right.
const MOST_OFF_NS: i64 = 20_000;
/// For so long after it was given a line has such frames: 0.4 s, and what comes on top.
const LINES_KEPT_NS: i64 = 500_000_000;
/// For so long a line is right without a reading.
pub(super) const SILENT_AT_MOST_NS: i64 = 1_000_000_000;
/// The rate goes by the readings of so long.
const RATE_OVER_NS: i64 = 10_000_000_000;

/// The line of a card: what its clock shows at each raw time. Without more it is the raw clock itself.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Line {
    /// It goes through this reading.
    raw_ns: i64,
    card_ns: i64,
    /// The card gains the first in the second, a raw time; when that is 0 it gains nothing.
    gains: (i64, i64),
}

impl Line {
    /// The time of the card at `raw_ns`. One beyond all times is the last one there is.
    ///
    /// Implements: TOR-CAPAG-040, TOR-CAPAG-041
    #[must_use]
    pub fn card_ns(&self, raw_ns: i64) -> i64 {
        let time_ns = i128::from(raw_ns) - i128::from(self.raw_ns);
        let (gained_ns, in_ns) = self.gains;
        let gained_ns = time_ns * i128::from(gained_ns) / i128::from(in_ns.max(1));
        let card_ns = i128::from(self.card_ns) + time_ns + gained_ns;
        let last = if card_ns < 0 { i64::MIN } else { i64::MAX };
        i64::try_from(card_ns).unwrap_or(last)
    }

    /// How far `reading` is off it.
    fn off_ns(&self, reading: &ClockReading) -> i64 {
        let line_ns = self.card_ns(reading.raw_ns);
        reading.card_ns.saturating_sub(line_ns).saturating_abs()
    }
}

/// The clock of one card by its readings.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Card {
    /// Those since it was set, of the last 10 s.
    readings: VecDeque<ClockReading>,
    /// The lines of the last 0.5 s, the present one at the end.
    lines: VecDeque<Line>,
    /// How many readings in a row have lain on the line that they found.
    stood: u32,
}

impl Card {
    /// Takes the `reading` of a look at the raw time `now_ns`, if there was one, and gives whether the clock
    /// is right. `in_use` tells that frames go by the line, and that the card cannot have restarted since the
    /// look before.
    ///
    /// A clock in use is not right when it is more than 20 us off a line of the last 0.5 s, or was not read
    /// for 1 s. One that is not in use is always right: when it has left its line, the line begins anew.
    ///
    /// Implements: TOR-CAPAG-041, TOR-CAPAG-044
    pub fn take(&mut self, now_ns: i64, reading: Option<ClockReading>, in_use: bool) -> bool {
        let reading = reading.filter(|reading| reading.window_ns <= WIDEST_NS);
        let at_ns = reading.map_or(now_ns, |reading| reading.raw_ns);
        let last = self.readings.back();
        let is_silent = last.is_some_and(|last| at_ns - last.raw_ns > SILENT_AT_MOST_NS);
        let is_off_by = |line: Option<&Line>, most_ns| {
            let off_ns = line
                .zip(reading.as_ref())
                .map(|(line, now)| line.off_ns(now));
            off_ns.is_some_and(|off_ns| off_ns > most_ns)
        };
        // A line was used until the next one was there.
        while self
            .lines
            .get(1)
            .is_some_and(|next| at_ns - next.raw_ns > LINES_KEPT_NS)
        {
            self.lines.pop_front();
        }
        let is_far = self
            .lines
            .iter()
            .any(|line| is_off_by(Some(line), MOST_OFF_NS));
        let mut before = self.lines.back().copied();
        if in_use && is_far {
            // Somebody has set or steered it. A line goes on from here with the rate of the one before.
            self.readings.clear();
            self.lines.clear();
        } else if !in_use && (is_silent || is_off_by(before.as_ref(), LINE_NS)) {
            *self = Card::default();
            before = None;
        }
        if let Some(reading) = reading {
            if !in_use && before.is_some() {
                self.stood = self.stood.saturating_add(1);
            }
            self.go_through(reading, before);
        }
        !in_use || !is_silent && !is_far
    }

    /// The line by which frames can go, once it has stood.
    #[must_use]
    pub fn line(&self) -> Option<Line> {
        let line = self.lines.back().copied();
        line.filter(|_| self.stood >= RIGHT_AFTER)
    }

    /// The raw time of the last reading that counted.
    #[must_use]
    pub fn read_ns(&self) -> Option<i64> {
        self.readings.back().map(|reading| reading.raw_ns)
    }

    /// Draws the line through `reading`, with the rate from the oldest one on; when there is no older one,
    /// with that of the line `before`, if any.
    fn go_through(&mut self, reading: ClockReading, before: Option<Line>) {
        self.readings.push_back(reading);
        let is_old = |first: &ClockReading| reading.raw_ns - first.raw_ns > RATE_OVER_NS;
        while self.readings.front().is_some_and(is_old) {
            self.readings.pop_front();
        }
        let first = self.readings[0];
        let in_ns = reading.raw_ns - first.raw_ns;
        let card_ns = reading.card_ns.saturating_sub(first.card_ns);
        let gains = match before {
            _ if in_ns > 0 => (card_ns.saturating_sub(in_ns), in_ns),
            Some(line) => line.gains,
            None => return,
        };
        self.lines.push_back(Line {
            raw_ns: reading.raw_ns,
            card_ns: reading.card_ns,
            gains,
        });
    }
}

#[cfg(test)]
mod tests;
