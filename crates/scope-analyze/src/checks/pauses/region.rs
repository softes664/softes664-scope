// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The clock maps that fit placed frames (TOR-TXCAP-052, 093): a region of slopes and offsets.
//!
//! A frame of the entry time e and the stamp s fits the map of the slope a and the offset c when
//! its delay s - a e lies from c to c + Ls. In the plane of (a, c) that is a strip between two
//! lines, c <= s - a e and c >= (s - Ls) - a e, so frames whose spread is at most Ls are those
//! whose strips share a point. What they share is their region: closed and convex, its borders
//! included.
//!
//! Only the slopes from 0 up are looked at: no other slope fits what these do not. A stamp lies at
//! most twice the stamp error below the largest before it (TOR-TXCAP-106), and Ls is no less. So
//! when the stamps span more than Ls, the largest comes after the smallest, and a slope below 0
//! puts their delays even farther apart. When they span at most Ls, the slope 0 fits them.
//!
//! A region is held as its border lines, each a pair (e, s) or (e, s - Ls) of a frame, never as its
//! corners. A corner is made from two such lines when it is needed, so the numbers do not grow with
//! the regions met and cut. Of the lines that bound the offset from above, the pairs of the lower
//! hull are the lowest somewhere, the one of the later entry at the higher slope; of those that
//! bound it from below, the pairs of the upper hull are the highest, the one of the later entry at
//! the lower slope.
//!
//! Every step is checked; one out of range gives `None`.

use std::cmp::Ordering;
use std::ops::Range;

use super::hull::{Hull, Point, Slope, Walk, one_side};

/// How much of the plane a region takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Extent {
    /// Nothing: no clock map fits.
    Empty,
    /// One clock map.
    Point,
    /// The clock maps of a segment of a line.
    Segment,
    /// More than a line.
    Area,
}

/// The side of the offsets a line bounds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Side {
    /// The offsets are at most those of the line.
    Above,
    /// The offsets are at least those of the line.
    Below,
}

impl Side {
    /// The order of the slope of an edge to that of the next one, in the hull of the lines that
    /// count on this side.
    fn bend(self) -> Ordering {
        match self {
            Side::Above => Ordering::Less,
            Side::Below => Ordering::Greater,
        }
    }

    /// The lines of `one` and those of `other`, moved by `by_us`, that bound this side together.
    fn merged(self, one: &[Point], other: &[Point], by_us: i64) -> Option<Vec<Point>> {
        let mut lines = one.to_vec();
        for line in other {
            let e_us = line.e_us.checked_add(by_us)?;
            lines.push(Point { e_us, ..*line });
        }
        lines.sort_by(|one, next| {
            let tighter = match self {
                Side::Above => one.s_ns.cmp(&next.s_ns),
                Side::Below => next.s_ns.cmp(&one.s_ns),
            };
            one.e_us.cmp(&next.e_us).then(tighter)
        });
        // Of lines of one entry time only the tightest bounds.
        lines.dedup_by_key(|line| line.e_us);
        one_side(self.bend(), &lines)
    }
}

/// A range of slopes in which one line bounds the offset from above and one from below.
#[derive(Debug, Clone, Copy)]
struct Piece {
    /// The line above.
    above: Point,
    /// The line below.
    below: Point,
    /// The least slope.
    from: Slope,
    /// The largest slope.
    to: Slope,
    /// The offset of the line above less that of the line below at `from`, times its denominator.
    at_from: i128,
    /// The same at `to`.
    at_to: i128,
}

/// The pieces of the slopes `range` between the lines `above` and `below`, both in the order of
/// their entries, with rising slopes; none when a side has no line.
fn pieces(above: &[Point], below: &[Point], range: (Slope, Slope)) -> Option<Vec<Piece>> {
    let mut pieces = Vec::new();
    if above.is_empty() || below.is_empty() {
        return Some(pieces);
    }
    // The largest delay is that of the line that bounds the offset from below, and the smallest
    // that of the line above, so the walk over both hulls goes from line to line.
    let mut walk = Walk::over(below, above)?;
    let (mut from, most) = range;
    loop {
        let to = match walk.next_slope() {
            Some(next) if next.order(most)?.is_lt() => next,
            _ => most,
        };
        let last = to.order(most)?.is_eq();
        if last || to.order(from)?.is_gt() {
            pieces.push(Piece {
                above: walk.lowest,
                below: walk.highest,
                from,
                to,
                at_from: from.gap(walk.lowest, walk.highest)?,
                at_to: to.gap(walk.lowest, walk.highest)?,
            });
            from = to;
        }
        if last {
            return Some(pieces);
        }
        walk.advance()?;
    }
}

/// What is left of `pieces` where the line above is not under the line below. The gap of the two
/// is concave over the slopes, so what is left is one range; a piece that only touches it stays
/// with that one slope.
fn clipped(pieces: Vec<Piece>) -> Option<Vec<Piece>> {
    let mut left = Vec::new();
    for mut piece in pieces {
        if piece.at_from < 0 && piece.at_to < 0 {
            continue;
        }
        if piece.at_from < 0 || piece.at_to < 0 {
            let Piece { above, below, .. } = piece;
            let crossing = if above.e_us < below.e_us {
                Slope::chord(above, below)?
            } else {
                Slope::chord(below, above)?
            };
            if piece.at_from < 0 {
                (piece.from, piece.at_from) = (crossing, 0);
            } else {
                (piece.to, piece.at_to) = (crossing, 0);
            }
        }
        left.push(piece);
    }
    Some(left)
}

/// The largest whole k with k `part_us` a at most the gap of the lines `above` and `below` at a
/// slope a of `range`, none of them below 0; `i128::MAX` when every k is, `i128::MIN` when none is.
///
/// The gap is linear between two breaks, so its quotient by the slope is largest at a break.
fn reach(above: &[Point], below: &[Point], range: (Slope, Slope), part_us: i64) -> Option<i128> {
    let mut most = i128::MIN;
    for piece in pieces(above, below, range)? {
        for (slope, gap) in [(piece.from, piece.at_from), (piece.to, piece.at_to)] {
            let part = slope.p.checked_mul(i128::from(part_us))?;
            let whole = match gap.checked_div_euclid(part) {
                Some(whole) => whole,
                None if gap < 0 => i128::MIN,
                None => i128::MAX,
            };
            most = most.max(whole);
        }
    }
    Some(most)
}

/// Whether the region of `pieces` lies on the side `side` of `line`, the line included.
fn all_on_side(pieces: &[Piece], side: Side, line: Point) -> Option<bool> {
    for piece in pieces {
        for slope in [piece.from, piece.to] {
            let gap = match side {
                Side::Above => slope.gap(line, piece.above)?,
                Side::Below => slope.gap(piece.below, line)?,
            };
            if gap < 0 {
                return Some(false);
            }
        }
    }
    Some(true)
}

/// The least and the largest slope of `pieces`; `None` without a piece.
fn slopes_of(pieces: &[Piece]) -> Option<(Slope, Slope)> {
    Some((pieces.first()?.from, pieces.last()?.to))
}

/// The larger of two slopes.
fn steeper(one: Slope, other: Slope) -> Option<Slope> {
    let is_less = one.order(other)?.is_lt();
    Some(if is_less { other } else { one })
}

/// The smaller of two slopes.
fn flatter(one: Slope, other: Slope) -> Option<Slope> {
    let is_less = one.order(other)?.is_lt();
    Some(if is_less { one } else { other })
}

/// The slopes from 0 to `steepest` ns per us.
fn slopes_to(steepest: i128) -> (Slope, Slope) {
    (Slope::LEVEL, Slope { p: steepest, q: 1 })
}

/// The clock maps that fit some frames, with slopes from 0 up to a bound.
#[derive(Debug, Clone)]
pub(super) struct Region {
    /// The lines that bound the offset from above, then those from below, each group in the order
    /// of the entries. No line that bounds nothing is kept; one that only touches the region is
    /// kept when it has shrunk to a segment or a point.
    lines: Box<[Point]>,
    /// The number of lines from above.
    above: usize,
    /// How much of the plane it takes.
    extent: Extent,
    /// The largest slope, ns per us, above 0.
    pub(super) steepest: i128,
}

impl Region {
    /// The region of the frames of `hull` for slopes from 0 to `steepest` ns per us, above 0.
    ///
    /// Two frames lie 1 us apart or more, so no slope beyond the range of all stamps plus Ls fits
    /// them: that bound cuts nothing but the strip of a single frame.
    ///
    /// Implements: TOR-TXCAP-052
    pub(super) fn of_hull(hull: &Hull, ls_ns: i64, steepest: i128) -> Option<Region> {
        let lower_by_ls = |point: &Point| {
            let s_ns = point.s_ns.checked_sub(ls_ns)?;
            Some(Point { s_ns, ..*point })
        };
        let below: Option<Vec<Point>> = hull.upper().iter().map(lower_by_ls).collect();
        Region::new(hull.lower(), &below?, steepest)
    }

    /// The region between the lines `above` and `below`, each side a hull in the order of the
    /// entries, for the slopes from 0 to `steepest`.
    fn new(above: &[Point], below: &[Point], steepest: i128) -> Option<Region> {
        let mut pieces = clipped(pieces(above, below, slopes_to(steepest))?)?;
        let open = |p: &Piece| p.at_from > 0 || p.at_to > 0;
        let extent = match (pieces.first(), pieces.last()) {
            (Some(first), Some(last)) => {
                if pieces.iter().any(open) {
                    Extent::Area
                } else if first.from.order(last.to)? == Ordering::Less {
                    Extent::Segment
                } else {
                    Extent::Point
                }
            }
            _ => Extent::Empty,
        };
        // Lines that touch an area in a corner do not bound it.
        if extent == Extent::Area {
            pieces.retain(open);
        }
        let mut lines: Vec<Point> = pieces.iter().map(|p| p.above).collect();
        lines.dedup();
        let above = lines.len();
        let mut below: Vec<Point> = pieces.iter().rev().map(|p| p.below).collect();
        below.dedup();
        lines.append(&mut below);
        Some(Region {
            lines: lines.into_boxed_slice(),
            above,
            extent,
            steepest,
        })
    }

    /// How much of the plane the region takes.
    pub(super) fn extent(&self) -> Extent {
        self.extent
    }

    /// The lines that bound the offset from above, in the order of the entries.
    pub(super) fn above(&self) -> &[Point] {
        // `above` counts lines of the front part: never the default.
        self.lines.get(..self.above).unwrap_or_default()
    }

    /// The lines that bound the offset from below, in the order of the entries.
    pub(super) fn below(&self) -> &[Point] {
        // The same: `above` is at most the number of all lines.
        self.lines.get(self.above..).unwrap_or_default()
    }

    /// The pieces of the region itself: their ends are its corners.
    fn pieces(&self) -> Option<Vec<Piece>> {
        let slopes = slopes_to(self.steepest);
        clipped(pieces(self.above(), self.below(), slopes)?)
    }

    /// The region of the frames of both, the entries of `later` moved by `by_us`; the regions of a
    /// capture have one steepest slope.
    ///
    /// Implements: TOR-TXCAP-052
    pub(super) fn met(&self, later: &Region, by_us: i64) -> Option<Region> {
        if self.extent == Extent::Empty || later.extent == Extent::Empty {
            return Region::new(&[], &[], self.steepest);
        }
        let above = Side::Above.merged(self.above(), later.above(), by_us)?;
        let below = Side::Below.merged(self.below(), later.below(), by_us)?;
        Region::new(&above, &below, self.steepest)
    }

    /// The part of the region, one that is not empty, on the side `side` of `line`, the line
    /// included.
    fn on_side(&self, side: Side, line: Point) -> Option<Region> {
        let (above, below): (&[Point], &[Point]) = match side {
            Side::Above => (&[line], &[]),
            Side::Below => (&[], &[line]),
        };
        let above = Side::Above.merged(self.above(), above, 0)?;
        let below = Side::Below.merged(self.below(), below, 0)?;
        Region::new(&above, &below, self.steepest)
    }

    /// Whether all of the region lies on the side `side` of `line`, the line included.
    fn is_on_side(&self, side: Side, line: Point) -> Option<bool> {
        all_on_side(&self.pieces()?, side, line)
    }

    /// The whole k among `among` for which the region meets `later` moved by k `part_us`: one run.
    ///
    /// Under a slope a the offsets of `later` fall by k `part_us` a, so the two meet for the k from
    /// one bound to another. Both change without a jump over the slopes the two regions share, so
    /// no k between the least and the largest is left out. Under the slope 0 the move changes
    /// nothing: every k fits or none.
    ///
    /// Implements: TOR-TXCAP-093
    pub(super) fn sizes(
        &self,
        later: &Region,
        part_us: i64,
        among: &Range<u64>,
    ) -> Option<Range<u64>> {
        let slopes = (slopes_of(&self.pieces()?), slopes_of(&later.pieces()?));
        let (Some((own_from, own_to)), Some((later_from, later_to))) = slopes else {
            return Some(among.end..among.end);
        };
        let from = steeper(own_from, later_from)?;
        let to = flatter(own_to, later_to)?;
        if from.order(to)? == Ordering::Greater {
            return Some(among.end..among.end);
        }
        let last = reach(later.above(), self.below(), (from, to), part_us)?;
        let first = reach(self.above(), later.below(), (from, to), part_us)?;
        let (start, end) = (i128::from(among.start), i128::from(among.end));
        // `reach` gives the ends of the range for no k and for every k: a bound made from them is
        // cut to `among` like any other beyond it.
        let within = |k: i128| u64::try_from(k.max(start).min(end)).ok();
        Some(within(first.saturating_neg())?..within(last.saturating_add(1))?)
    }

    /// The closed pieces of the region that lie outside all of `others`: what [`outside`] leaves of
    /// it, one after another.
    ///
    /// [`outside`]: Region::outside
    pub(super) fn outside_all(self, others: &[Region]) -> Option<Vec<Region>> {
        let mut left = vec![(self.pieces()?, self)];
        for other in others {
            let mut next = Vec::new();
            for (corners, region) in left {
                if region.extent == Extent::Area && other.is_beside(&corners)? {
                    next.push((corners, region));
                    continue;
                }
                for piece in region.outside(other)? {
                    next.push((piece.pieces()?, piece));
                }
            }
            left = next;
        }
        Some(left.into_iter().map(|(_, region)| region).collect())
    }

    /// Whether the area of `corners` lies on the far side of a line of the region, so that the two
    /// share a part of that line at most. A quick test: where it says no they may still be apart.
    fn is_beside(&self, corners: &[Piece]) -> Option<bool> {
        for &line in self.above() {
            if all_on_side(corners, Side::Below, line)? {
                return Some(true);
            }
        }
        for &line in self.below() {
            if all_on_side(corners, Side::Above, line)? {
                return Some(true);
            }
        }
        Some(false)
    }

    /// The closed pieces of the region that lie outside `other`, of its own extent, both of the
    /// same steepest slope. They share only borders with `other` and with each other, and what is
    /// in none of them is in `other`.
    ///
    /// A region that shares less than its own extent with `other` stays whole.
    pub(super) fn outside(&self, other: &Region) -> Option<Vec<Region>> {
        if self.met(other, 0)?.extent < self.extent {
            return Some(vec![self.clone()]);
        }
        let mut pieces = Vec::new();
        let mut rest = self.clone();
        let above = other.above().iter().map(|&l| (Side::Above, Side::Below, l));
        let below = other.below().iter().map(|&l| (Side::Below, Side::Above, l));
        for (inner, outer, line) in above.chain(below) {
            if !rest.is_on_side(inner, line)? {
                pieces.push(rest.on_side(outer, line)?);
                rest = rest.on_side(inner, line)?;
            }
        }
        Some(pieces)
    }
}
