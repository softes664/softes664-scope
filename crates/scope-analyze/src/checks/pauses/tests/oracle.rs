// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The clock map by the text of TOR-TXCAP-052, without a hull: every frame under the rate 0 and
//! under the slope of the chord of every pair. The placement by the text of TOR-TXCAP-050, 093 and
//! 099, without a region: every opening and every size, one combination at a time. The placement by
//! the text of TOR-TXCAP-111: every opening, pause by pause every size.

use std::cmp::Ordering;

use super::super::schedule::Schedule;
use super::super::{Seen, Tolerances};

/// The smallest spread of frames and the slopes that give it.
pub(super) struct Smallest {
    /// The slopes p / q tried that give the smallest spread, ns per us, q above 0.
    pub slopes: Vec<(i128, i64)>,
    /// The spread as a fraction of ns.
    pub spread: (i128, i64),
}

/// The order of two fractions with denominators above 0.
pub(super) fn order(a: (i128, i64), b: (i128, i64)) -> Ordering {
    let narrow = |v: i128, by: i64| v.checked_mul(i128::from(by));
    if let (Some(left), Some(right)) = (narrow(a.0, b.1), narrow(b.0, a.1)) {
        return left.cmp(&right);
    }
    wide(a.0, b.1).cmp(&wide(b.0, a.1))
}

/// `a` times `b`, `b` at least 0: the multiples of 2^64 in it, then the rest.
pub(super) fn wide(a: i128, b: i64) -> (i128, i128) {
    const HALF: i128 = 1 << 64;
    let b = i128::from(b);
    // Below 2^127.
    let low = a.rem_euclid(HALF) * b;
    (
        a.div_euclid(HALF) * b + low.div_euclid(HALF),
        low.rem_euclid(HALF),
    )
}

/// The largest less the smallest s - a e of `frames`, each (e, s) in us and ns, for a = `slope`.
pub(super) fn spread_under(frames: &[(i64, i64)], slope: (i128, i64)) -> (i128, i64) {
    let (p, q) = slope;
    let delay = |&(e, s): &(i64, i64)| i128::from(s) * i128::from(q) - p * i128::from(e);
    let largest = frames.iter().map(delay).max().unwrap();
    (largest - frames.iter().map(delay).min().unwrap(), q)
}

/// The smallest spread of `frames`, each (e, s) in us and ns, over r = 0 and every pair.
pub(super) fn smallest(frames: &[(i64, i64)]) -> Smallest {
    let mut slopes = vec![(1000, 1)];
    for (i, a) in frames.iter().enumerate() {
        for b in &frames[i + 1..] {
            slopes.push((i128::from(b.1) - i128::from(a.1), b.0 - a.0));
        }
    }
    let spreads: Vec<_> = slopes.iter().map(|&a| spread_under(frames, a)).collect();
    let least = spreads.iter().copied().min_by(|&a, &b| order(a, b));
    let spread = least.unwrap();
    let tried = slopes.into_iter().zip(spreads);
    let best = tried.filter(|&(_, w)| order(w, spread).is_eq());
    Smallest {
        slopes: best.map(|(a, _)| a).collect(),
        spread,
    }
}

/// The smallest spread of `frames`, two or more, each (e, s) in us and ns with entries that rise,
/// over every real slope.
///
/// The spread under a slope is the largest of the lines that the differences of two delays make.
/// Of one line that falls and one that rises the largest value is the least where they cross, and
/// the spread there gives the line for the next try, until no line lies above the crossing.
pub(super) fn least_spread(frames: &[(i64, i64)]) -> (i128, i64) {
    let (first, last) = (frames[0], *frames.last().unwrap());
    let run = |(high, low): ((i64, i64), (i64, i64))| low.0 - high.0;
    let rise = |(high, low): ((i64, i64), (i64, i64))| i128::from(high.1) - i128::from(low.1);
    let (mut falling, mut rising) = ((last, first), (first, last));
    loop {
        // Where rise + slope x run is the same for both.
        let slope = (
            rise(falling) - rise(rising),
            run(rising).checked_sub(run(falling)).unwrap(),
        );
        let delay =
            |&(e, s): &(i64, i64)| i128::from(s) * i128::from(slope.1) - slope.0 * i128::from(e);
        let high = *frames.iter().max_by_key(|f| delay(f)).unwrap();
        let low = *frames.iter().min_by_key(|f| delay(f)).unwrap();
        if delay(&high) - delay(&low) == delay(&falling.0) - delay(&falling.1) {
            return (delay(&high) - delay(&low), slope.1);
        }
        if run((high, low)) < 0 {
            falling = (high, low);
        } else {
            rising = (high, low);
        }
    }
}

/// The slopes under which no two of some frames have delays farther apart than a limit: from the
/// first to the second fraction of ns per us, every real one without a pair.
///
/// The spread is the delay of one frame less that of another, so it is at most the limit exactly
/// when that holds for every pair.
type Slopes = Option<((i128, i64), (i128, i64))>;

/// What is left of `slopes` when the frames `later` come after `before`, each (e, s) in us and ns
/// with entries that rise; empty when the first is above the second.
fn narrowed(slopes: Slopes, before: &[(i64, i64)], later: &[(i64, i64)], ls_ns: i64) -> Slopes {
    let mut slopes = slopes;
    for (i, b) in later.iter().enumerate() {
        if none(slopes) {
            break;
        }
        for a in before.iter().chain(&later[..i]) {
            let (run, rise) = (b.0 - a.0, i128::from(b.1) - i128::from(a.1));
            let (from, to) = (
                (rise - i128::from(ls_ns), run),
                (rise + i128::from(ls_ns), run),
            );
            slopes = Some(slopes.map_or((from, to), |(least, most)| {
                let least = if order(from, least).is_gt() {
                    from
                } else {
                    least
                };
                (least, if order(to, most).is_lt() { to } else { most })
            }));
        }
    }
    slopes
}

/// Whether `slopes` holds none.
fn none(slopes: Slopes) -> bool {
    slopes.is_some_and(|(least, most)| order(least, most).is_gt())
}

/// Whether the spread of `frames`, in the order of their entries, is at most `ls_ns` under a slope.
pub(super) fn within(frames: &[(i64, i64)], ls_ns: i64) -> bool {
    !none(narrowed(None, &[], frames, ls_ns))
}

/// A placement: the opening entry and a size per pause.
pub(super) type Placed = (usize, Vec<u64>);

/// The placements of a capture, tried one by one.
pub(super) struct Text<'a> {
    /// The schedule.
    pub schedule: &'a Schedule,
    /// The segments of the capture.
    pub segments: &'a [&'a [Seen]],
    /// The limits.
    pub tolerances: &'a Tolerances,
    /// Whether a combination is dropped as soon as the spread of its first frames is above Ls, as
    /// TOR-TXCAP-093 allows: the spread of all is no smaller.
    pub drops: bool,
    /// The frames whose stamps count in no spread (TOR-TXCAP-150), by index: they keep their entry.
    pub left_out: &'a [usize],
}

/// The parts of `frames`, ES frames in file order, between the pauses by the text of
/// TOR-TXCAP-093: a pause lies between frames i and i + 1 when losses are marked on the records
/// after that of i up to that of i + 1.
pub(super) fn parted(frames: &[Seen]) -> Vec<&[Seen]> {
    let after_a_pause = (1..frames.len()).filter(|&i| frames[i].losses_before != 0);
    let mut parts = Vec::new();
    let mut from = 0;
    for to in after_a_pause.chain([frames.len()]) {
        parts.push(&frames[from..to]);
        from = to;
    }
    parts
}

/// The index of the first of `frames` with which no placement fits those up to it, the stamps of
/// `left_out` aside, by the text of TOR-TXCAP-150: every beginning of the capture is asked by
/// itself. `None` when one fits all.
pub(in crate::checks) fn first_without_a_fit(
    schedule: &Schedule,
    frames: &[Seen],
    tolerances: &Tolerances,
    left_out: &[usize],
) -> Option<usize> {
    let has_fit = |last: usize| {
        let text = Text {
            schedule,
            segments: &parted(&frames[..=last]),
            tolerances,
            drops: true,
            left_out,
        };
        !text.fitting().is_empty()
    };
    let fits: Vec<bool> = (0..frames.len()).map(has_fit).collect();
    let first = fits.iter().position(|fits| !fits)?;
    assert!(fits[first..].iter().all(|fits| !fits), "{fits:?}");
    Some(first)
}

impl Text<'_> {
    /// The frames of segment `j` on the entries from `position` on, whatever their VLs, and the
    /// indexes of those on an entry of another VL.
    fn any_frames(&self, j: usize, position: u64) -> (Vec<(i64, i64)>, Vec<usize>) {
        let (mut frames, mut off) = (Vec::new(), Vec::new());
        for ((i, frame), q) in self.segments[j].iter().enumerate().zip(position..) {
            frames.push((self.schedule.e_us(q).unwrap(), frame.stamp_ns));
            if frame.vl != Some(self.schedule.entry(q).unwrap().vl) {
                off.push(i);
            }
        }
        (frames, off)
    }

    /// The frames of segment `j` on the entries from `position` on; `None` when one is of another
    /// VL than its entry.
    fn frames(&self, j: usize, position: u64) -> Option<Vec<(i64, i64)>> {
        let (frames, off) = self.any_frames(j, position);
        off.is_empty().then_some(frames)
    }

    /// Those of `frames`, of which the first has the index `first` in the capture, whose stamps
    /// count.
    fn counted(&self, first: usize, frames: &[(i64, i64)]) -> Vec<(i64, i64)> {
        let frames = (first..).zip(frames);
        let counts = frames.filter(|(index, _)| !self.left_out.contains(index));
        counts.map(|(_, &frame)| frame).collect()
    }

    /// The frames of all segments in the placement `placed`, whatever their VLs, and the indexes of
    /// those on an entry of another VL.
    fn all_frames(&self, placed: &Placed) -> (Vec<(i64, i64)>, Vec<usize>) {
        let mut position = u64::try_from(placed.0).unwrap();
        let (mut all, mut off) = (Vec::new(), Vec::new());
        for j in 0..self.segments.len() {
            let (frames, off_vl) = self.any_frames(j, position);
            off.extend(off_vl.iter().map(|i| all.len() + i));
            position += u64::try_from(frames.len()).unwrap() + placed.1.get(j).unwrap_or(&0);
            all.extend(frames);
        }
        (all, off)
    }

    /// Every fitting placement (TOR-TXCAP-093), by opening, then by the sizes.
    pub(super) fn fitting(&self) -> Vec<Placed> {
        let mut found = Vec::new();
        for opening in 0..self.schedule.len() {
            let position = u64::try_from(opening).unwrap();
            if let Some(first) = self.frames(0, position) {
                let slopes = narrowed(None, &[], &self.counted(0, &first), self.tolerances.ls_ns);
                self.go_on(&(opening, Vec::new()), &first, slopes, &mut found);
            }
        }
        found
    }

    /// Adds to `found` the fitting placements that begin with `placed`, whose frames are `before`,
    /// with a spread of at most Ls under `slopes`.
    fn go_on(
        &self,
        placed: &Placed,
        before: &[(i64, i64)],
        slopes: Slopes,
        found: &mut Vec<Placed>,
    ) {
        let j = placed.1.len() + 1;
        if j == self.segments.len() || (self.drops && none(slopes)) {
            if !none(slopes) {
                found.push(placed.clone());
            }
            return;
        }
        let last = before.last().unwrap();
        let frames: usize = self.segments[..j].iter().map(|s| s.len()).sum();
        let gone: u64 = placed.1.iter().sum();
        let next = u64::try_from(placed.0 + frames).unwrap() + gone;
        let step_ns = self.segments[j][0].stamp_ns - last.1;
        for size in 0.. {
            let e_us = self.schedule.e_us(next + size).unwrap();
            if size > 0 && !self.is_near(step_ns, 1000 * (e_us - last.0)) {
                break;
            }
            let Some(later) = self.frames(j, next + size) else {
                continue;
            };
            let (counted, more) = (self.counted(0, before), self.counted(before.len(), &later));
            let slopes = narrowed(slopes, &counted, &more, self.tolerances.ls_ns);
            let mut longer = placed.clone();
            longer.1.push(size);
            self.go_on(&longer, &[before, &later].concat(), slopes, found);
        }
    }

    /// Whether two frames `step_ns` apart may lie on entries `apart_ns` apart.
    fn is_near(&self, step_ns: i64, apart_ns: i64) -> bool {
        let t = self.tolerances;
        i128::from(step_ns + t.j_ns + 2 * t.acc_ns) * 1_000_100_000
            >= i128::from(apart_ns) * i128::from(1_000_000_000 - t.t_ppb)
    }

    /// Per pause of `placed` the VLs of the entries that went by in it, sorted.
    fn gone(&self, placed: &Placed) -> Vec<Vec<usize>> {
        let mut position = u64::try_from(placed.0).unwrap();
        let mut gone = Vec::new();
        for (segment, &size) in self.segments.iter().zip(&placed.1) {
            position += u64::try_from(segment.len()).unwrap();
            let vl = |q| self.schedule.entry(q).unwrap().vl;
            let mut vls: Vec<usize> = (position..position + size).map(vl).collect();
            vls.sort_unstable();
            gone.push(vls);
            position += size;
        }
        gone
    }

    /// The pauses in which two fitting placements give a VL another number of entries, the period
    /// and the entry of each frame before the first of them under the earliest opening, and the
    /// number of openings (TOR-TXCAP-099, 159); no pause when there is none.
    pub(super) fn doubt(&self) -> (Vec<usize>, Vec<(u64, usize)>, usize) {
        let found = self.fitting();
        let numbers: Vec<_> = found.iter().map(|p| self.gone(p)).collect();
        let differs = |&pause: &usize| numbers.iter().any(|n| n[pause] != numbers[0][pause]);
        let pauses: Vec<usize> = (0..self.segments.len() - 1).filter(differs).collect();
        let mut openings: Vec<usize> = found.iter().map(|p| p.0).collect();
        openings.dedup();
        let mut places = Vec::new();
        let mut position = u64::try_from(found[0].0).unwrap();
        for (j, segment) in self.segments.iter().enumerate().take(pauses[0] + 1) {
            for _ in *segment {
                let period = position / u64::try_from(self.schedule.len()).unwrap();
                places.push((period, self.schedule.entry(position).unwrap().index));
                position += 1;
            }
            position += found[0].1[j];
        }
        (pauses, places, openings.len())
    }

    /// The placement of the text: the fitting one of the smallest spread, then of the earliest
    /// opening (TOR-TXCAP-050); `Err` when two give a VL another number of entries in a pause
    /// (TOR-TXCAP-099).
    pub(super) fn placement(&self) -> Result<Option<Placed>, ()> {
        let found = self.fitting();
        let Some(first) = found.first() else {
            return Ok(None);
        };
        // Of placements of other sizes two are enough: their entries differ in number.
        let other = found.iter().find(|p| p.1 != first.1);
        if other.is_some_and(|other| self.gone(other) != self.gone(first)) {
            return Err(());
        }
        let numbers = self.gone(first);
        assert!(found.iter().all(|p| self.gone(p) == numbers));
        if found.len() == 1 {
            return Ok(Some(first.clone()));
        }
        let spread = |p: &Placed| smallest(&self.all_frames(p).0).spread;
        let best = found.iter().min_by(|a, b| order(spread(a), spread(b)));
        Ok(best.cloned())
    }

    /// The ES frames of the placement `placed` that lie on an entry of another VL, by index, and
    /// the smallest spread of all.
    pub(super) fn judged(&self, placed: &Placed) -> (Vec<usize>, (i128, i64)) {
        let (all, off) = self.all_frames(placed);
        (off, spread_of(&all))
    }

    /// The placement of TOR-TXCAP-111 by its text.
    pub(super) fn nearest(&self) -> Placed {
        let mut best: Option<(usize, (i128, i64), Placed)> = None;
        for opening in 0..self.schedule.len() {
            let position = u64::try_from(opening).unwrap();
            let (mut all, off) = self.any_frames(0, position);
            let mut total = off.len();
            let mut next = position + u64::try_from(all.len()).unwrap();
            let mut sizes = Vec::new();
            for j in 1..self.segments.len() {
                let last = *all.last().unwrap();
                let step_ns = self.segments[j][0].stamp_ns - last.1;
                let is_candidate = |size: u64| {
                    let e_us = self.schedule.e_us(next + size).unwrap();
                    size == 0 || self.is_near(step_ns, 1000 * (e_us - last.0))
                };
                let off = |size: u64| self.any_frames(j, next + size).1.len();
                let mut end = 1;
                while is_candidate(end) {
                    end += 1;
                }
                let candidates = 0..end;
                let fewest = candidates.clone().map(off).min().unwrap();
                let of_all = |size: u64| {
                    let later = self.any_frames(j, next + size).0;
                    spread_of(&[&all[..], &later].concat())
                };
                let tied = candidates.filter(|&size| off(size) == fewest);
                // The first of the equal ones: the smaller size.
                let tried = tied.map(|size| (of_all(size), size));
                let (_, size) = tried.min_by(|a, b| order(a.0, b.0)).unwrap();
                total += fewest;
                all.extend(self.any_frames(j, next + size).0);
                next += size + u64::try_from(self.segments[j].len()).unwrap();
                sizes.push(size);
            }
            let spread = spread_of(&all);
            let is_better = best.as_ref().is_none_or(|(fewest, least, _)| {
                let by_total = total.cmp(fewest);
                by_total.then_with(|| order(spread, *least)).is_lt()
            });
            if is_better {
                best = Some((total, spread, (opening, sizes)));
            }
        }
        best.unwrap().2
    }
}

/// The smallest spread of `frames`, 0 for one.
fn spread_of(frames: &[(i64, i64)]) -> (i128, i64) {
    if frames.len() == 1 {
        return (0, 1);
    }
    least_spread(frames)
}
