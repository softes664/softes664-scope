// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The figure `timebase_ppb`: the largest rate of a clock against the system clock, which the time
//! service keeps.

use std::fmt::Display;
use std::fs;
use std::path::Path;

use crate::clocks::{self, MAX_STEP_NS, Reading};
use crate::report::Report;

const HOUR_NS: i64 = 3_600_000_000_000;
/// A stretch that is this much longer than an hour, since readings are missing, counts no more.
const HOUR_SLACK_NS: i64 = 60_000_000_000;
/// Hours needed, none of them overlapping.
const HOURS: usize = 3;
/// The longest time between two lines of the time service, ns.
const NTP_GAP_NS: i64 = 120_000_000_000;
/// The largest rate error a line of the recorder's configuration can say.
const MAX_PPB: i64 = 100_000;

/// Measures the clocks of the readings `clocks` by the log of the time service `ntp`; a clock of
/// `wanted` without a reading fails. The error is one of these inputs.
pub fn check(clocks: &Path, ntp: &Path, wanted: &[String]) -> Result<Report, String> {
    let readings = clocks::read(clocks)?;
    if readings.is_empty() {
        return Err(format!("{}: no reading", clocks.display()));
    }
    let ntp = Service::read(ntp)?;
    let mut report = Report::default();
    for (name, readings) in &readings {
        clock(&mut report, name, readings, &ntp);
    }
    for name in wanted.iter().filter(|n| !readings.contains_key(*n)) {
        report.fail(format!("clock {name}: no reading"));
    }
    Ok(report)
}

/// Adds what the readings of one clock give.
fn clock(report: &mut Report, name: &str, readings: &[Reading], ntp: &Service) {
    let mut figure = |key: &str, value: &dyn Display| report.figure(key, format!("{name} {value}"));
    let found = Stretches::new(readings, ntp);
    figure("readings", &readings.len());
    figure("reading_width_max_ns", &clocks::widest(readings));
    figure("hours", &found.hours);
    let least = found.rates.iter().min_by_key(|r| r.ppb);
    let most = found.rates.iter().max_by_key(|r| r.ppb);
    let jump = readings.windows(2).find_map(|w| jump(&w[0], &w[1]));
    let enough = found.hours >= HOURS;
    if let (Some(least), Some(most), true, None) = (least, most, enough, &jump) {
        let largest = least.ppb.abs().max(most.ppb.abs());
        figure("rate_min_ppb", &least.ppb);
        figure("rate_max_ppb", &most.ppb);
        figure("timebase_ppb", &largest);
        let over = |of: fn(&Rate) -> i64| found.rates.iter().map(of).max().unwrap_or(0);
        figure("reference_offset_max_ns", &over(|r| r.reference.offset_ns));
        figure("reference_error_ppb", &over(|r| r.reference.error_ppb));
        if largest > MAX_PPB {
            report.fail(format!(
                "clock {name}: its rate is {largest} ppb off, and a configuration line says no \
                 more than {MAX_PPB}"
            ));
        }
    }
    if let Some(jump) = jump {
        report.fail(format!("clock {name}: no figure: {jump}"));
    }
    if !enough {
        report.fail(format!(
            "clock {name}: no figure: {} hours count, {HOURS} are needed (of the stretches of one \
             hour {} are good, {} without a synchronised time service, {} with a step of the \
             system clock, {} with readings missing)",
            found.hours,
            found.rates.len(),
            found.unsynchronised,
            found.stepped,
            found.gaps
        ));
    }
}

/// Says when a clock moved between two readings by more than any crystal does: somebody set it, its
/// port was restarted, or the system clock was pulled.
fn jump(a: &Reading, b: &Reading) -> Option<String> {
    let moved = b.offset.saturating_sub(a.offset);
    let elapsed = b.monotonic_ns() - a.monotonic_ns();
    // A step of the system clock moves every clock; the hours with one do not count anyway.
    if clocks::step(a, b) > MAX_STEP_NS {
        return None;
    }
    let drift = i128::from(elapsed) * i128::from(MAX_PPB) / 1_000_000_000;
    let limit = drift + i128::from(a.width) + i128::from(b.width);
    let limit = limit + i128::from(clocks::step(a, b));
    (i128::from(moved).abs() > limit).then(|| {
        format!(
            "it moved by {moved} ns against the system clock in the {elapsed} ns up to {}",
            b.system
        )
    })
}

/// The rate over one stretch.
#[derive(Debug, Clone, Copy)]
struct Rate {
    /// Of the clock against the system clock, away from 0.
    ppb: i64,
    reference: Reference,
}

/// Every stretch of one hour of a clock's readings.
#[derive(Debug, Default)]
struct Stretches {
    /// Of those that count.
    rates: Vec<Rate>,
    /// Those that count and do not overlap.
    hours: usize,
    unsynchronised: usize,
    stepped: usize,
    gaps: usize,
}

impl Stretches {
    fn new(readings: &[Reading], ntp: &Service) -> Self {
        let mut all = Self::default();
        // Steps of the system clock before each reading.
        let mut steps = vec![0usize; readings.len()];
        for i in 1..readings.len() {
            let step = clocks::step(&readings[i - 1], &readings[i]) > MAX_STEP_NS;
            steps[i] = steps[i - 1] + usize::from(step);
        }
        let mut end = 0;
        let mut free_from = i64::MIN;
        for (start, a) in readings.iter().enumerate() {
            let from = a.monotonic_ns();
            while end < readings.len() && readings[end].monotonic_ns() - from < HOUR_NS {
                end += 1;
            }
            let Some(b) = readings.get(end) else { break };
            if b.monotonic_ns() - from > HOUR_NS + HOUR_SLACK_NS {
                all.gaps += 1;
            } else if steps[start] != steps[end] || clocks::step(a, b) > MAX_STEP_NS {
                all.stepped += 1;
            } else if let Some(reference) = ntp.reference(a.system, b.system) {
                let moved = i128::from(b.offset) - i128::from(a.offset);
                let ppb = per_billion(moved, b.system - a.system);
                all.rates.push(Rate { ppb, reference });
                if from >= free_from {
                    all.hours += 1;
                    free_from = b.monotonic_ns();
                }
            } else {
                all.unsynchronised += 1;
            }
        }
        all
    }
}

/// `part` of `whole` (above 0) in parts per billion, rounded away from 0.
fn per_billion(part: i128, whole: i64) -> i64 {
    let whole = i128::from(whole);
    let size = (part.abs() * 1_000_000_000 + whole - 1) / whole;
    i64::try_from(size * part.signum()).unwrap_or(i64::MAX)
}

/// What the offsets the time service reported say of a stretch.
#[derive(Debug, Clone, Copy)]
struct Reference {
    /// The largest, without its sign, ns.
    offset_ns: i64,
    /// The greatest less the least, over the length of the stretch.
    error_ppb: i64,
}

/// A line of the time service.
#[derive(Debug, Clone, Copy)]
struct Line {
    system_ns: i64,
    /// The offset it reports, ns; `None` when it is not synchronised.
    offset_ns: Option<i64>,
}

/// The log of the time service (`--ntp`, the module comment of the program has its form).
#[derive(Debug)]
struct Service {
    lines: Vec<Line>,
}

impl Service {
    /// Reads the file at `path`; the error names it and the line.
    fn read(path: &Path) -> Result<Self, String> {
        let text = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let mut lines: Vec<Line> = Vec::new();
        for (number, line) in clocks::lines(&text) {
            let bad = |why: &str| format!("{}: line {number}: {why}: {line:?}", path.display());
            let read = service_line(line).ok_or_else(|| bad("not of the form"))?;
            if lines.last().is_some_and(|l| l.system_ns >= read.system_ns) {
                return Err(bad("not after the line before it"));
            }
            lines.push(read);
        }
        Ok(Self { lines })
    }

    /// What the service reported from `from` to `to` of the system clock; `None` when it was not
    /// synchronised all the time: from the last line before to the first one after, each says so
    /// and none is missing.
    fn reference(&self, from: i64, to: i64) -> Option<Reference> {
        let first = self.lines.partition_point(|l| l.system_ns <= from);
        let last = self.lines.partition_point(|l| l.system_ns < to);
        let lines = self.lines.get(first.checked_sub(1)?..=last)?;
        if lines
            .windows(2)
            .any(|w| w[1].system_ns - w[0].system_ns > NTP_GAP_NS)
        {
            return None;
        }
        let offsets: Option<Vec<i64>> = lines.iter().map(|l| l.offset_ns).collect();
        let offsets = offsets?;
        let (least, most) = (*offsets.iter().min()?, *offsets.iter().max()?);
        Some(Reference {
            offset_ns: least.saturating_abs().max(most.saturating_abs()),
            error_ppb: per_billion(i128::from(most) - i128::from(least), to - from),
        })
    }
}

/// Reads `SYSTEM_NS SYNCHRONISED OFFSET_NS`.
fn service_line(line: &str) -> Option<Line> {
    let words: Vec<&str> = line.split_whitespace().collect();
    let [system, synchronised, offset] = words[..] else {
        return None;
    };
    let system_ns = system.parse().ok()?;
    let offset_ns = match (synchronised, offset) {
        ("1", o) => Some(o.parse().ok()?),
        ("0", "-") => None,
        ("0", o) => {
            o.parse::<i64>().ok()?;
            None
        }
        _ => return None,
    };
    Some(Line {
        system_ns,
        offset_ns,
    })
}
