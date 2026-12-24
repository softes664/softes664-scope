// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The slope of a channel's line: how fast its clock runs against the table.
//!
//! The frames are fitted in groups that share the slope and have a mean each, so frames that moved
//! together do not tilt the line.

use super::Line;
use super::judge::Seat;

/// Running least squares (Welford: running means and centred co-moments).
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Lsq {
    n: u32,
    mx: f64,
    my: f64,
    cxx: f64,
    cxy: f64,
}

impl Lsq {
    pub(super) fn add(&mut self, x: f64, y: f64) {
        self.n += 1;
        let n = f64::from(self.n);
        let dx = x - self.mx;
        self.mx += dx / n;
        self.my += (y - self.my) / n;
        self.cxx += dx * (x - self.mx);
        self.cxy += dx * (y - self.my);
    }

    /// The line of slope `b` through the mean of the points; `None` without points.
    pub(super) fn with_slope(&self, b: f64) -> Option<Line> {
        let a = self.my - b * self.mx;
        (self.n > 0).then_some(Line { a, b })
    }
}

impl Extend<(f64, f64)> for Lsq {
    fn extend<T: IntoIterator<Item = (f64, f64)>>(&mut self, points: T) {
        for (x, y) in points {
            self.add(x, y);
        }
    }
}

/// The least squares slope that `groups` share, each with a mean of its own; `None` when none has
/// points at two different `x`.
pub(super) fn common_slope(groups: &[Lsq]) -> Option<f64> {
    let sum = |of: fn(&Lsq) -> f64| groups.iter().map(of).sum::<f64>();
    let cxx = sum(|g| g.cxx);
    (cxx > 0.0).then(|| sum(|g| g.cxy) / cxx)
}

/// The groups of `frames` (`None` for one without a slot) before any reference is known: the frames
/// of one VL, in the order of the table, as long as each is as far from its slot as the one before,
/// off by at most `jitter`. Each frame counts at its table time and its [`Seat::off`].
pub(super) fn of_vls(frames: &[Option<Seat>], jitter: f64) -> Vec<Lsq> {
    let mut seats: Vec<Seat> = frames.iter().flatten().copied().collect();
    seats.sort_unstable_by_key(|s| (s.row, s.place));
    let follows = |a: &Seat, b: &Seat| a.row == b.row && (b.off - a.off).abs() <= jitter;
    let groups = seats.chunk_by(follows);
    let fitted = groups.map(|group| {
        let mut fit = Lsq::default();
        fit.extend(group.iter().map(|s| (super::f(s.place.e_ns), s.off)));
        fit
    });
    fitted.collect()
}

#[cfg(test)]
mod tests;
