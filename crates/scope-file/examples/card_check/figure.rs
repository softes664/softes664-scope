// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The figure `stamp_acc_ns`: how far the receive stamps are from the transmit stamps, both brought
//! to the system clock.

use crate::args;
use crate::clocks::{self, CardClock, MAX_STEP_NS, Readings};
use crate::report::Report;
use crate::sent::Sent;

/// The figure must be below this, 1 ms: a line of the recorder's configuration says no more.
const MAX_ACC_NS: i64 = 1_000_000;
/// Of the frames outside the bursts so many in a hundred need a transmit stamp.
const STAMPED_PERCENT: usize = 90;
/// Length of the stretches in which the spread is taken, ns.
const SECOND_NS: i64 = 1_000_000_000;

/// A frame sent and its receive stamp, ns.
pub type Pair<'a> = (&'a Sent, i64);

/// Adds the figures of the frames `pairs`, in the order they were sent, to `report`, and why the
/// figure is not valid. The error says that the readings `file` do not have a clock of `names`.
pub fn add(
    report: &mut Report,
    pairs: &[Pair],
    file: &Readings,
    names: &args::Clocks,
) -> Result<(), String> {
    let mut why = coverage(report, pairs);
    let of = |name: &str| {
        let readings = file.get(name).map(Vec::as_slice);
        readings.ok_or_else(|| format!("{}: no reading of a clock {name}", names.file.display()))
    };
    let (tx, rx) = (of(&names.tx)?, of(&names.rx)?);
    let (tx, rx) = match (CardClock::new(tx), CardClock::new(rx)) {
        (Some(tx), Some(rx)) => (tx, rx),
        (tx, _) => {
            let name = if tx.is_none() { &names.tx } else { &names.rx };
            report.fail(format!("no figure: the clock {name} went back"));
            return Ok(());
        }
    };
    let clocks = Pairing { tx, rx };

    let (mut found, mut far) = (Vec::with_capacity(pairs.len()), 0usize);
    let (mut launched, mut unstamped) = (Vec::new(), 0usize);
    for &(sent, got_ns) in pairs {
        if let Some(stamp_ns) = sent.stamp_ns {
            match clocks.difference(stamp_ns, got_ns) {
                Some(d) => found.push(d),
                None => far += 1,
            }
        } else {
            unstamped += 1;
            launched.extend(clocks.difference(sent.launch_ns, got_ns).map(|d| d.ns));
        }
    }
    if far > 0 {
        why.push(format!(
            "{far} frames without a reading of both clocks at most 2 s before and after them"
        ));
    }
    clocks.add_errors(report, pairs, &mut why);
    report.figure("launch_frames", unstamped);
    if let (Some(min), Some(max)) = (launched.iter().min(), launched.iter().max()) {
        report.figure("launch_difference_min_ns", min);
        report.figure("launch_difference_max_ns", max);
    }
    if why.is_empty() {
        differences(report, &found);
    }
    for reason in why {
        report.fail(format!("no figure: {reason}"));
    }
    Ok(())
}

/// Adds how many frames have a transmit stamp; returns why these are too few.
fn coverage(report: &mut Report, pairs: &[Pair]) -> Vec<String> {
    let stamped = |s: &Sent| s.stamp_ns.is_some();
    let all = pairs.iter().filter(|(s, _)| stamped(s)).count();
    let outside: Vec<&Sent> = pairs.iter().map(|p| p.0).filter(|s| !s.in_burst).collect();
    let outside_stamped = outside.iter().filter(|s| stamped(s)).count();
    report.figure("tx_stamps", all);
    report.figure("outside_bursts", outside.len());
    report.figure("outside_bursts_stamped", outside_stamped);
    if all == 0 {
        vec!["no frame has a transmit stamp".into()]
    } else if outside_stamped * 100 < outside.len() * STAMPED_PERCENT || outside.is_empty() {
        vec![format!(
            "{outside_stamped} of the {} frames outside the bursts have a transmit stamp, \
             {STAMPED_PERCENT} % are needed",
            outside.len()
        )]
    } else {
        Vec::new()
    }
}

/// The clocks of the two ports.
struct Pairing<'a> {
    tx: CardClock<'a>,
    rx: CardClock<'a>,
}

/// The receive stamp of a frame less its transmit stamp, and when it was sent, both by the system
/// clock.
#[derive(Debug, Clone, Copy)]
struct Difference {
    at_ns: i64,
    ns: i64,
}

impl Pairing<'_> {
    /// The difference of a frame sent at `tx_ns` of the one clock and received at `rx_ns` of the
    /// other; `None` without readings around it.
    fn difference(&self, tx_ns: i64, rx_ns: i64) -> Option<Difference> {
        let at_ns = self.tx.to_system(tx_ns)?;
        let ns = self.rx.to_system(rx_ns)? - at_ns;
        Some(Difference { at_ns, ns })
    }

    /// Adds the errors of the readings used for `pairs`, and to `why` a step of the system clock.
    fn add_errors(&self, report: &mut Report, pairs: &[Pair], why: &mut Vec<String>) {
        let (Some(first), Some(last)) = (pairs.first(), pairs.last()) else {
            return;
        };
        let used = [
            self.tx.used(first.0.launch_ns, last.0.launch_ns),
            self.rx.used(first.1, last.1),
        ];
        let width: i64 = used.iter().map(|r| clocks::widest(r)).sum();
        report.figure("reading_error_ns", (width + 1) / 2);
        let bend = used.iter().map(|r| clocks::largest_bend(r)).max();
        report.figure("reading_bend_ns", bend.unwrap_or(0));
        let step = used.iter().map(|r| clocks::largest_step(r)).max();
        let step = step.unwrap_or(0);
        report.figure("system_step_ns", step);
        if step > MAX_STEP_NS {
            why.push(format!("the system clock made a step of {step} ns"));
        }
    }
}

/// Adds the figure and what stands beside it; fails when it is too large.
fn differences(report: &mut Report, found: &[Difference]) {
    let mut sorted: Vec<i64> = found.iter().map(|d| d.ns).collect();
    sorted.sort_unstable();
    let (Some(&min), Some(&max)) = (sorted.first(), sorted.last()) else {
        return;
    };
    let half = sorted.len() / 2;
    let median = if sorted.len().is_multiple_of(2) {
        i64::midpoint(sorted[half - 1], sorted[half])
    } else {
        sorted[half]
    };
    let acc = min.saturating_abs().max(max.saturating_abs());
    report.figure("stamp_acc_ns", acc);
    report.figure("difference_min_ns", min);
    report.figure("difference_median_ns", median);
    report.figure("difference_max_ns", max);
    report.figure("spread_ns", largest_spread(found));
    if acc >= MAX_ACC_NS {
        report.fail(format!(
            "a stamp is {acc} ns off, and a configuration line says no more than {MAX_ACC_NS}"
        ));
    }
}

/// The largest spread around a line within one second, ns.
fn largest_spread(found: &[Difference]) -> i64 {
    let Some(start) = found.first().map(|d| d.at_ns) else {
        return 0;
    };
    let second = |d: &Difference| (d.at_ns - start).div_euclid(SECOND_NS);
    let spreads = found
        .chunk_by(|a, b| second(a) == second(b))
        .map(|part| spread(part).ceil() as i64);
    spreads.max().unwrap_or(0)
}

/// The greatest less the least distance of `part` from the line fitted through it, ns. All numbers
/// are counted from the first of them, so they are small enough for `f64`.
fn spread(part: &[Difference]) -> f64 {
    let first = part[0];
    let points: Vec<(f64, f64)> = part
        .iter()
        .map(|d| ((d.at_ns - first.at_ns) as f64, (d.ns - first.ns) as f64))
        .collect();
    let n = points.len() as f64;
    let mean_x = points.iter().map(|p| p.0).sum::<f64>() / n;
    let mean_y = points.iter().map(|p| p.1).sum::<f64>() / n;
    let (mut xy, mut xx) = (0.0, 0.0);
    for (x, y) in &points {
        xy += (x - mean_x) * (y - mean_y);
        xx += (x - mean_x) * (x - mean_x);
    }
    let slope = if xx > 0.0 { xy / xx } else { 0.0 };
    let (mut least, mut most) = (f64::INFINITY, f64::NEG_INFINITY);
    for (x, y) in &points {
        let off = y - mean_y - slope * (x - mean_x);
        least = least.min(off);
        most = most.max(off);
    }
    most - least
}
