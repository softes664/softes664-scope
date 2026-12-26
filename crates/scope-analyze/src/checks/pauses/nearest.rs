// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The placement of a capture that no placement fits (TOR-TXCAP-111): for every opening the sizes
//! of the pauses one after the other, each the one of the fewest frames on an entry of another VL,
//! then of the smallest spread of the frames so far, then the smallest; of the openings the one of
//! the fewest such frames in all, then of the smallest spread, then the earliest.
//!
//! Where the schedule repeats within the period, an opening one or more parts later gives the same
//! sizes and the same delays, so only the openings of the first part are tried.
//!
//! The hull of a segment at a position of the repeated part serves every opening. So the work goes
//! segment by segment, all openings together, and the hulls of a segment go before the next one.
//! The points held have a limit: above it the hulls of the segment go and are made again when they
//! are asked for, then half of the openings is set aside for a sweep of its own. The openings do
//! not depend on each other, so the limit changes the work, never the result.

use std::collections::VecDeque;
use std::ops::Range;

use super::Tolerances;
#[cfg(test)]
use super::counts::Counts;
use super::hull::{Hull, Point, Slope, Spread, Walk, is_first};
use super::schedule::Schedule;
use super::segments::{Chosen, Segment};
use super::sizes::{candidates, parts};

/// The hull points a run may hold at once, for so many frames and a repeated part of so many
/// entries: four times the frames and entries, and 2^20 more; the stamps of a real clock stay far
/// below it.
pub(super) fn most_points(frames: usize, repeat_len: usize) -> usize {
    // Frames and entries that lie in memory: never saturates.
    let least = frames.saturating_add(repeat_len).saturating_mul(4);
    least.saturating_add(1 << 20)
}

/// The hull points a run holds.
#[derive(Debug)]
pub(super) struct Held {
    /// The most it may hold before it gives some up.
    most_points: usize,
    /// The points held now.
    points: usize,
    /// What the placements with it did.
    #[cfg(test)]
    pub counts: Counts,
}

impl Held {
    /// Nothing, with room for `most_points`.
    pub(super) fn new(most_points: usize) -> Held {
        Held {
            most_points,
            points: 0,
            #[cfg(test)]
            counts: Counts::default(),
        }
    }

    /// Counts the points of a hull that had `before` of them and has `now`.
    fn changed(&mut self, before: usize, now: usize) {
        // Points that lie in memory: never saturates.
        self.points = self.points.saturating_add(now).saturating_sub(before);
        #[cfg(test)]
        self.counts.holds(self.points);
    }

    /// Whether more is held than there is room for.
    fn is_over(&self) -> bool {
        self.points > self.most_points
    }
}

/// A segment as the openings meet it.
#[derive(Debug)]
struct Shape<'a> {
    /// The segment.
    segment: &'a Segment<'a>,
    /// The frames that can lie on its hull, by index ([`outer`]).
    outer: Vec<usize>,
    /// The least number of frames on an entry of another VL in all segments after it.
    fewest_after: usize,
}

/// The hulls of a segment made so far, by the position of its first frame in the repeated part.
type Hulls = Vec<Option<Hull>>;

/// An opening and the frames placed from it on.
#[derive(Debug)]
struct Opening {
    /// The position of the first of them, in the repeated part.
    first: usize,
    /// The hull of its frames so far.
    hull: Hull,
    /// The position of the last of them; `None` before the first segment is placed.
    last: Option<u64>,
    /// The number of them on an entry of another VL.
    mismatches: usize,
    /// The sizes of the pauses so far.
    sizes: Vec<u64>,
}

/// A place for the next segment of an opening.
#[derive(Debug, Clone, Copy)]
struct Candidate {
    /// The spread of the frames so far and those of the segment there.
    spread: Spread,
    /// The position of the first frame of the segment.
    position: u64,
    /// That position in the repeated part.
    residue: usize,
    /// The number of repeated parts before it.
    part: u64,
}

/// The best placement so far.
#[derive(Debug)]
struct Best {
    /// The frames on an entry of another VL.
    mismatches: usize,
    /// The spread of all frames.
    spread: Spread,
    /// The placement.
    placement: Chosen,
}

/// The work on all openings.
struct Sweep<'a> {
    /// The schedule.
    schedule: &'a Schedule,
    /// The tolerances.
    tolerances: &'a Tolerances,
    /// The segments, in file order.
    shapes: &'a [Shape<'a>],
    /// The stamp the others are counted from, that of the first frame, ns.
    zero_ns: i64,
    /// The points held.
    held: &'a mut Held,
    /// The openings left, in groups swept one after the other.
    groups: Vec<Vec<usize>>,
    /// The best placement so far.
    best: Option<Best>,
}

/// The placement of `segments`, each of a period of frames at least, for a capture that no
/// placement fits; `None` without a frame or when a number is out of range.
///
/// The opening of the fewest frames off their VL in the first segment goes first. What it comes to
/// is the most any other may have, so most openings end early.
///
/// Implements: TOR-TXCAP-111
pub(super) fn nearest(
    schedule: &Schedule,
    segments: &[Segment],
    tolerances: &Tolerances,
    held: &mut Held,
) -> Option<Chosen> {
    let first = segments.first()?;
    let zero_ns = first.frames.first()?.stamp_ns;
    let shapes = shapes(schedule, segments)?;
    let fewest = first.mismatches.iter().min()?;
    let start = first.mismatches.iter().position(|count| count == fewest)?;
    let others = (0..schedule.repeat_len()).filter(|&opening| opening != start);
    let mut sweep = Sweep {
        schedule,
        tolerances,
        shapes: &shapes,
        zero_ns,
        held,
        groups: vec![others.collect(), vec![start]],
        best: None,
    };
    while let Some(group) = sweep.groups.pop() {
        sweep.group(group)?;
    }
    sweep.best.map(|best| best.placement)
}

/// The segments as the openings meet them; `None` when a number is out of range.
fn shapes<'a>(schedule: &Schedule, segments: &'a [Segment<'a>]) -> Option<Vec<Shape<'a>>> {
    let mut shapes = Vec::new();
    for segment in segments {
        shapes.push(Shape {
            segment,
            outer: outer(schedule.repeat_len(), segment)?,
            fewest_after: 0,
        });
    }
    let mut fewest_after = 0_usize;
    for shape in shapes.iter_mut().rev() {
        shape.fewest_after = fewest_after;
        fewest_after = fewest_after.checked_add(*shape.segment.mismatches.iter().min()?)?;
    }
    Some(shapes)
}

/// The indexes, rising, of the frames of `segment` that can lie on its hull at some position of a
/// schedule that repeats after `repeat_len` entries.
///
/// Frames `repeat_len` apart lie one repeated part apart wherever the segment begins. So the hull
/// of every such row of frames is the same everywhere but for a shift, and a frame that is not on
/// the hull of its row is on none of the segment. Of a long segment few frames are left.
fn outer(repeat_len: usize, segment: &Segment) -> Option<Vec<usize>> {
    let mut is_outer = vec![false; segment.frames.len()];
    for first in 0..repeat_len {
        let mut hull = Hull::new();
        let row = segment.frames.iter().skip(first).step_by(repeat_len);
        for (part, frame) in (0..).zip(row) {
            // The number of the part in place of the time: a scale does not change a hull.
            hull.push(Point {
                e_us: part,
                s_ns: frame.stamp_ns,
            })?;
        }
        for point in hull.upper().iter().chain(hull.lower()) {
            let part = usize::try_from(point.e_us).ok()?;
            *is_outer.get_mut(part.checked_mul(repeat_len)?.checked_add(first)?)? = true;
        }
    }
    let indexes = is_outer.iter().enumerate().filter(|&(_, &is)| is);
    Some(indexes.map(|(i, _)| i).collect())
}

impl Sweep<'_> {
    /// Places the segments for the openings of `group`, but for those it sets aside in a group of
    /// their own, and compares what they come to with the best placement; one opening at least is
    /// not set aside.
    fn group(&mut self, group: Vec<usize>) -> Option<()> {
        let begin = |first| Opening {
            first,
            hull: Hull::new(),
            last: None,
            mismatches: 0,
            sizes: Vec::new(),
        };
        let mut placed: Vec<Opening> = group.into_iter().map(begin).collect();
        for shape in self.shapes {
            let mut hulls: Hulls = vec![None; self.schedule.repeat_len()];
            let mut waiting = VecDeque::from(std::mem::take(&mut placed));
            while let Some(mut opening) = waiting.pop_front() {
                let before = opening.hull.held();
                let goes_on = match opening.last {
                    None => self.begin(&mut opening, shape)?,
                    Some(last) => self.go_on(&mut opening, last, shape, &mut hulls)?,
                };
                if goes_on {
                    self.held.changed(before, opening.hull.held());
                    placed.push(opening);
                } else {
                    self.held.changed(before, 0);
                }
                self.make_room(&mut hulls, &mut placed, &mut waiting);
            }
            self.drop_hulls(&mut hulls);
        }
        for opening in placed {
            self.held.changed(opening.hull.held(), 0);
            self.compare(opening)?;
        }
        Some(())
    }

    /// Whether an opening with so many `mismatches` up to `shape` has more than the best placement
    /// in the end, whatever comes after.
    fn is_given_up(&self, mismatches: usize, shape: &Shape) -> Option<bool> {
        let fewest = mismatches.checked_add(shape.fewest_after)?;
        let best = self.best.as_ref();
        Some(best.is_some_and(|best| fewest > best.mismatches))
    }

    /// Places the first segment at `opening`; `false` when the opening is given up.
    fn begin(&mut self, opening: &mut Opening, shape: &Shape) -> Option<bool> {
        opening.mismatches = *shape.segment.mismatches.get(opening.first)?;
        if self.is_given_up(opening.mismatches, shape)? {
            return Some(false);
        }
        opening.hull = self.hull(shape, opening.first)?;
        opening.last = Some(shape.segment.last(u64::try_from(opening.first).ok()?)?);
        Some(true)
    }

    /// Places the segment of `shape` after the frames of `opening`, whose last one lies on `last`;
    /// `false` when the opening is given up. `hulls` are those of the segment.
    fn go_on(
        &mut self,
        opening: &mut Opening,
        last: u64,
        shape: &Shape,
        hulls: &mut Hulls,
    ) -> Option<bool> {
        let step_ns = shape.segment.step_ns;
        let positions = candidates(self.schedule, last, step_ns, self.tolerances)?;
        let len = u64::try_from(self.schedule.repeat_len()).ok()?;
        // Each position of the repeated part that a candidate has, once.
        let residues = positions.clone().take(self.schedule.repeat_len());
        let residues = residues.filter_map(|q| usize::try_from(q.checked_rem(len)?).ok());
        let mismatches = |residue: usize| shape.segment.mismatches.get(residue).copied();
        let fewest = residues.clone().filter_map(mismatches).min()?;
        opening.mismatches = opening.mismatches.checked_add(fewest)?;
        if self.is_given_up(opening.mismatches, shape)? {
            return Some(false);
        }
        let mut best: Option<Candidate> = None;
        for residue in residues.filter(|&residue| mismatches(residue) == Some(fewest)) {
            let among = parts(self.schedule, &positions, residue)?;
            let segment = self.hull_at(shape, residue, hulls)?;
            let part_us = self.schedule.repeat_us();
            let (spread, part) = smallest(&mut opening.hull, segment, &among, part_us)?;
            let position = self.schedule.position(residue, part)?;
            if is_better((spread, position), best.map(|b| (b.spread, b.position)))? {
                best = Some(Candidate {
                    spread,
                    position,
                    residue,
                    part,
                });
            }
        }
        let best = best?;
        let by_us = self.schedule.parts_us(best.part)?;
        let segment = self.hull_at(shape, best.residue, hulls)?;
        opening.hull.append(segment, by_us)?;
        let size = best.position.checked_sub(last)?.checked_sub(1)?;
        opening.sizes.push(size);
        opening.last = Some(shape.segment.last(best.position)?);
        Some(true)
    }

    /// The hull of the segment of `shape` whose first frame lies on the entry `residue`.
    fn hull(&mut self, shape: &Shape, residue: usize) -> Option<Hull> {
        let mut hull = Hull::new();
        for &index in &shape.outer {
            let position = u64::try_from(residue.checked_add(index)?).ok()?;
            let stamp_ns = shape.segment.frames.get(index)?.stamp_ns;
            hull.push(Point {
                e_us: self.schedule.e_us(position)?,
                s_ns: stamp_ns.checked_sub(self.zero_ns)?,
            })?;
        }
        #[cfg(test)]
        self.held.counts.pushes(shape.outer.len());
        Some(hull)
    }

    /// The same, taken from `hulls` or made and kept there; the others go when there is no room.
    fn hull_at<'h>(
        &mut self,
        shape: &Shape,
        residue: usize,
        hulls: &'h mut Hulls,
    ) -> Option<&'h Hull> {
        if hulls.get(residue)?.is_none() {
            let hull = self.hull(shape, residue)?;
            self.held.changed(0, hull.held());
            if self.held.is_over() {
                self.drop_hulls(hulls);
            }
            *hulls.get_mut(residue)? = Some(hull);
        }
        hulls.get(residue)?.as_ref()
    }

    /// Drops all `hulls`.
    fn drop_hulls(&mut self, hulls: &mut Hulls) {
        for hull in hulls.iter_mut().filter_map(Option::take) {
            self.held.changed(hull.held(), 0);
        }
    }

    /// While more is held than there is room for, drops the hulls of the segment, then sets aside
    /// the later half of the openings, `waiting` after `placed`, down to one.
    fn make_room(
        &mut self,
        hulls: &mut Hulls,
        placed: &mut Vec<Opening>,
        waiting: &mut VecDeque<Opening>,
    ) {
        if self.held.is_over() {
            self.drop_hulls(hulls);
        }
        while self.held.is_over() {
            // Openings that lie in memory: never saturates.
            let openings = placed.len().saturating_add(waiting.len());
            let mut aside = Vec::new();
            for _ in 0..openings / 2 {
                if let Some(opening) = waiting.pop_back().or_else(|| placed.pop()) {
                    self.held.changed(opening.hull.held(), 0);
                    aside.push(opening.first);
                }
            }
            if aside.is_empty() {
                return;
            }
            self.groups.push(aside);
        }
    }

    /// Takes the placement of `opening` when it is better than the best so far.
    fn compare(&mut self, opening: Opening) -> Option<()> {
        let spread = opening.hull.clock_map()?.spread;
        if let Some(best) = &self.best {
            let by_mismatches = opening.mismatches.cmp(&best.mismatches);
            let by_spread = by_mismatches.then(spread.order(best.spread)?);
            if (by_spread.then(opening.first.cmp(&best.placement.opening))).is_gt() {
                return Some(());
            }
        }
        self.best = Some(Best {
            mismatches: opening.mismatches,
            spread,
            placement: Chosen {
                opening: opening.first,
                sizes: opening.sizes,
            },
        });
        Some(())
    }
}

/// Where the k of the smallest spread is found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Start {
    /// At this one, at the next, or at an earlier one of the same spread.
    Near(u64),
    /// Anywhere: the best slope is below 0 for every k.
    Anywhere,
}

/// The smallest spread the frames of `before` and those of `segment` have together when the segment
/// lies k times `part_us` later, for k among `among`, and the smallest such k; `None` for no k or
/// when a number is out of range. `before` is the same after it.
///
/// For slopes from 0 up, the k with a spread of at most S are consecutive for every S: the slopes
/// and the distances between the offsets that put both sets of frames within S form a convex set,
/// and k times `part_us` is the ratio of the two. So the spread nowhere rises before its smallest
/// value and nowhere falls after it, and that value lies at the k of [`aligned`] or at the next
/// one.
///
/// Implements: TOR-TXCAP-111
pub(super) fn smallest(
    before: &mut Hull,
    segment: &Hull,
    among: &Range<u64>,
    part_us: i64,
) -> Option<(Spread, u64)> {
    let start = aligned(before, segment, among, part_us)?;
    let spread_at = |part: u64| {
        let by_us = i64::try_from(part).ok()?.checked_mul(part_us)?;
        let undo = before.append(segment, by_us)?;
        let spread = before.clock_map()?.spread;
        before.undo(undo);
        Some(spread)
    };
    match start {
        Start::Near(at) => smallest_near(at, among, spread_at),
        Start::Anywhere => smallest_of_all(among, spread_at),
    }
}

/// Whether a spread at a place, `one`, is better than the `best` so far: smaller, or the same at an
/// earlier place. The first one always is.
fn is_better(one: (Spread, u64), best: Option<(Spread, u64)>) -> Option<bool> {
    let Some((least, at)) = best else {
        return Some(true);
    };
    let (spread, place) = one;
    Some(spread.order(least)?.then(place.cmp(&at)).is_lt())
}

/// The smallest of the spreads `spread_at` gives for the k among `among`, and the smallest such k,
/// by trying every one.
fn smallest_of_all(
    among: &Range<u64>,
    mut spread_at: impl FnMut(u64) -> Option<Spread>,
) -> Option<(Spread, u64)> {
    let mut best = None;
    for k in among.clone() {
        let one = (spread_at(k)?, k);
        if is_better(one, best)? {
            best = Some(one);
        }
    }
    best
}

/// The same as [`smallest_of_all`] with few tries, for spreads that nowhere rise before their
/// smallest value and nowhere fall after it, which lies at the k `at` or at the next one.
fn smallest_near(
    at: u64,
    among: &Range<u64>,
    mut spread_at: impl FnMut(u64) -> Option<Spread>,
) -> Option<(Spread, u64)> {
    let least = spread_at(at)?;
    let next = at.checked_add(1)?;
    if next < among.end {
        let spread = spread_at(next)?;
        if spread.order(least)?.is_lt() {
            return Some((spread, next));
        }
    }
    // The first k of the same spread: mostly `at` itself, so the one before it is tried first.
    let (mut low, mut high) = (among.start, at);
    let mut probe = at.saturating_sub(1);
    while low < high {
        if spread_at(probe)?.order(least)?.is_gt() {
            low = probe.checked_add(1)?;
        } else {
            high = probe;
        }
        probe = low.midpoint(high);
    }
    Some((least, high))
}

/// Where among `among` the k is that [`smallest`] takes; `None` for no k or when a number is out of
/// range.
///
/// The slope that makes the larger of the two spreads smallest gives the smallest spread of all
/// distances: the one at which the smallest delays of both are equal.
pub(super) fn aligned(
    before: &Hull,
    segment: &Hull,
    among: &Range<u64>,
    part_us: i64,
) -> Option<Start> {
    let last = among.end.checked_sub(1).filter(|&k| k >= among.start)?;
    let (mut before, mut segment) = (Walk::new(before)?, Walk::new(segment)?);
    before.go_to_level()?;
    segment.go_to_level()?;
    if runs_back(&before, &segment) {
        return Some(Start::Anywhere);
    }
    let slope = common(&mut before, &mut segment)?;
    let part = if slope.p == 0 {
        // Either every k gives the same spread, or it falls with the distance without an end.
        last
    } else {
        let gap = slope.gap(segment.lowest, before.lowest)?;
        let part = gap.checked_div_euclid(slope.p.checked_mul(i128::from(part_us))?)?;
        let part = part.clamp(i128::from(among.start), i128::from(last));
        u64::try_from(part).ok()?
    };
    Some(Start::Near(part))
}

/// Whether the largest stamp of all frames comes before the smallest, those of `segment` after
/// those of `before`: then a slope below 0 brings them closer together, and none from 0 up does.
/// Both walks are just below the slope 0: of equal stamps they give the latest largest and the
/// earliest smallest.
///
/// By TOR-TXCAP-106 all stamps then lie within twice their error, so the candidates of the pause
/// reach over few repeated parts.
fn runs_back(before: &Walk, segment: &Walk) -> bool {
    // Of each its place: that of the set, then the entry in it.
    let highest = if segment.highest.s_ns >= before.highest.s_ns {
        (1, segment.highest.e_us)
    } else {
        (0, before.highest.e_us)
    };
    let lowest = if before.lowest.s_ns <= segment.lowest.s_ns {
        (0, before.lowest.e_us)
    } else {
        (1, segment.lowest.e_us)
    };
    highest < lowest
}

/// The slope from 0 up that makes the larger of the spreads of two sets of frames smallest. Both
/// walks are at the slope 0 and go on to that slope.
fn common(before: &mut Walk, segment: &mut Walk) -> Option<Slope> {
    let mut slope = Slope::LEVEL;
    loop {
        let (leader, other) = if before.width(slope)? > segment.width(slope)? {
            (&*before, &*segment)
        } else {
            (&*segment, &*before)
        };
        if leader.rise()? >= 0 {
            return Some(slope);
        }
        let is_before_first = is_first(before.next_slope(), segment.next_slope())?;
        // There is one: the spread of frames rises after the last edge of their hulls.
        let next = if is_before_first {
            before.next_slope()?
        } else {
            segment.next_slope()?
        };
        if other.rise()? > 0 && other.width(next)? > leader.width(next)? {
            return leader.crossing(other);
        }
        slope = next;
        if is_before_first {
            before.advance()?;
        } else {
            segment.advance()?;
        }
    }
}
