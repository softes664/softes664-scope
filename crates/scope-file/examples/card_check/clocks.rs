// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The readings of the clocks (`--clocks`, the module comment of the program has their form), and a
//! time of a card's clock brought to the system clock.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

/// The largest step of the system clock with which a figure is still valid, ns.
pub const MAX_STEP_NS: i64 = 1_000_000;

/// The farthest a reading may be from a time that is brought to the system clock by it, ns.
const NEAR_NS: i64 = 2_000_000_000;

/// One reading of a clock; every number is in ns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reading {
    /// The system clock.
    pub system: i64,
    /// The clock less the system clock.
    pub offset: i64,
    /// Width of the sample.
    pub width: i64,
    /// The system clock less the monotonic one.
    pub step: i64,
}

impl Reading {
    /// The clock at the reading.
    fn clock_ns(&self) -> i64 {
        self.system.saturating_add(self.offset)
    }

    /// The monotonic clock at the reading: no step of the system clock is in it.
    pub fn monotonic_ns(&self) -> i64 {
        self.system.saturating_sub(self.step)
    }
}

/// The readings of each clock by its name, in the order of time.
pub type Readings = BTreeMap<String, Vec<Reading>>;

/// Reads the file at `path`; the error names it and the line.
pub fn read(path: &Path) -> Result<Readings, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut all = Readings::new();
    for (number, line) in lines(&text) {
        let bad = |why: &str| format!("{}: line {number}: {why}: {line:?}", path.display());
        let words: Vec<&str> = line.split_whitespace().collect();
        let [name, values @ ..] = &words[..] else {
            continue;
        };
        let values: Result<Vec<i64>, _> = values.iter().map(|v| v.parse()).collect();
        let Ok([system, offset, width, step]) = values.as_deref() else {
            return Err(bad("no reading (NAME and four numbers)"));
        };
        let reading = Reading {
            system: *system,
            offset: *offset,
            width: *width,
            step: *step,
        };
        if reading.system <= 0 || reading.width < 0 {
            return Err(bad("a time or a width that cannot be"));
        }
        let of_clock = all.entry((*name).to_owned()).or_default();
        if of_clock
            .last()
            .is_some_and(|l| l.monotonic_ns() >= reading.monotonic_ns())
        {
            return Err(bad("not after the reading before it"));
        }
        of_clock.push(reading);
    }
    Ok(all)
}

/// The lines of `text` that say something, with their numbers from 1: not empty and no comment.
pub fn lines(text: &str) -> impl Iterator<Item = (usize, &str)> {
    (1..)
        .zip(text.lines())
        .filter(|(_, l)| !l.trim().is_empty() && !l.starts_with('#'))
}

/// The largest change of the system clock less the monotonic one between two readings.
pub fn largest_step(readings: &[Reading]) -> i64 {
    let steps = readings.windows(2).map(|w| step(&w[0], &w[1]));
    steps.max().unwrap_or(0)
}

/// How far the system clock was set between two readings, ns.
pub fn step(a: &Reading, b: &Reading) -> i64 {
    a.step.saturating_sub(b.step).saturating_abs()
}

/// The clock of a card, by its readings.
pub struct CardClock<'a> {
    readings: &'a [Reading],
}

impl<'a> CardClock<'a> {
    /// The clock with these readings; `None` when it went back between two of them.
    pub fn new(readings: &'a [Reading]) -> Option<Self> {
        let rising = |w: &[Reading]| w[0].clock_ns() < w[1].clock_ns();
        readings.windows(2).all(rising).then_some(Self { readings })
    }

    /// The system clock when this clock was at `clock_ns`, by the line between the readings before
    /// and after it; `None` when one of them is missing or further than 2 s away.
    pub fn to_system(&self, clock_ns: i64) -> Option<i64> {
        let (a, b) = self.around(clock_ns)?;
        let (from, to) = (a.clock_ns(), b.clock_ns());
        if clock_ns - from > NEAR_NS || to - clock_ns > NEAR_NS {
            return None;
        }
        Some(clock_ns - between(a, b, from, to, clock_ns))
    }

    /// The readings just before (or at) and after `clock_ns`.
    fn around(&self, clock_ns: i64) -> Option<(&Reading, &Reading)> {
        let after = self.first_after(clock_ns);
        let before = after.checked_sub(1)?;
        Some((&self.readings[before], self.readings.get(after)?))
    }

    fn first_after(&self, clock_ns: i64) -> usize {
        self.readings.partition_point(|r| r.clock_ns() <= clock_ns)
    }

    /// The readings used for the times from `first_ns` to `last_ns` of this clock.
    pub fn used(&self, first_ns: i64, last_ns: i64) -> &'a [Reading] {
        let from = self.first_after(first_ns).saturating_sub(1);
        let to = (self.first_after(last_ns) + 1).min(self.readings.len());
        &self.readings[from.min(to)..to]
    }
}

/// The offset at `at` on the line from reading `a`, which is at `from`, to `b`, which is at `to`;
/// rounded to the nearest ns.
fn between(a: &Reading, b: &Reading, from: i64, to: i64, at: i64) -> i64 {
    let (a, b) = (i128::from(a.offset), i128::from(b.offset));
    let long = i128::from(to) - i128::from(from);
    let part = (b - a) * (i128::from(at) - i128::from(from));
    // `long` is above 0: the readings rise.
    let rounded = (2 * part + long).div_euclid(2 * long);
    i64::try_from(a + rounded).unwrap_or(i64::MAX)
}

/// The largest distance of a reading from the line between its two neighbours, ns.
pub fn largest_bend(readings: &[Reading]) -> i64 {
    let bend = |w: &[Reading]| {
        let [a, b, c] = [0, 1, 2].map(|i| w[i].monotonic_ns());
        (w[1].offset - between(&w[0], &w[2], a, c, b)).abs()
    };
    readings.windows(3).map(bend).max().unwrap_or(0)
}

/// The widest sample, ns.
pub fn widest(readings: &[Reading]) -> i64 {
    readings.iter().map(|r| r.width).max().unwrap_or(0)
}
