// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The clock map of placed frames (TOR-TXCAP-052) and the rounding of its values (TOR-TXCAP-107).
//!
//! A frame is a point: the time e of its entry in us and its stamp s in ns. Under a slope a, in ns
//! per us, its delay is s - a e, and the spread is the largest delay less the smallest. These two
//! lie on the upper and the lower hull of the points, so the hulls alone give the slope of the
//! smallest spread. The offset of the map moves every delay alike and is not kept. Where a
//! placement is told, the rate has bounds and an entry can have several frames (TOR-TXCAP-148).
//!
//! All numbers are exact. Stamps below 2^63 ns in magnitude and times below 2^55 us keep every
//! product below 2^121; every step is still checked, and one out of range gives `None`.

use std::cmp::Ordering;

use crate::NS_PER_US;
use crate::checks::tolerances::RateBounds;

/// Parts per billion in one ns per us.
const PPB_PER_NS_IN_US: i128 = 1_000_000;
/// Hundredths in one, the last digit a rate is printed with (TOR-TXCAP-107).
const HUNDREDTHS: i128 = 100;

/// A placed frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::checks) struct Point {
    /// The time of its entry, us.
    pub e_us: i64,
    /// Its stamp, ns.
    pub s_ns: i64,
}

/// A slope in ns of capture time per us of schedule time: 1000 (1 + r) for the rate r.
// p / q is the usual notation of a fraction; these names stand here for nothing else.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Slope {
    /// The numerator.
    pub(super) p: i128,
    /// The denominator, above 0.
    pub(super) q: i64,
}

impl Slope {
    /// The slope of the rate 0.
    const NOMINAL: Slope = Slope {
        p: NS_PER_US as i128,
        q: 1,
    };

    /// The slope 0.
    pub(super) const LEVEL: Slope = Slope { p: 0, q: 1 };

    /// The smallest and the largest slope with a rate within `bounds`.
    ///
    /// Implements: TOR-TXCAP-148
    fn ends(bounds: &RateBounds) -> [Slope; 2] {
        let slope = |clock: i64, es: i64| Slope {
            // Two numbers of 64 bits: exact.
            p: i128::from(clock).saturating_mul(i128::from(NS_PER_US)),
            q: es,
        };
        [
            slope(bounds.stamps_slow, bounds.es_fast),
            slope(bounds.stamps_fast, bounds.es_slow),
        ]
    }

    /// The slope of the chord from `from` to `to`; `None` unless `to` has the later entry.
    pub(super) fn chord(from: Point, to: Point) -> Option<Slope> {
        let q = to.e_us.checked_sub(from.e_us).filter(|&q| q > 0)?;
        let p = i128::from(to.s_ns).checked_sub(i128::from(from.s_ns))?;
        Some(Slope { p, q })
    }

    /// The order of two slopes by value.
    pub(super) fn order(self, other: Slope) -> Option<Ordering> {
        let left = self.p.checked_mul(i128::from(other.q))?;
        let right = other.p.checked_mul(i128::from(self.q))?;
        Some(left.cmp(&right))
    }

    /// The delay s - a e of `point`, in ns times the denominator of the slope.
    pub(super) fn delay(self, point: Point) -> Option<i128> {
        let stamp = i128::from(point.s_ns).checked_mul(i128::from(self.q))?;
        stamp.checked_sub(self.p.checked_mul(i128::from(point.e_us))?)
    }

    /// The delay of `high` less that of `low`, in ns times the denominator of the slope.
    pub(super) fn gap(self, high: Point, low: Point) -> Option<i128> {
        self.delay(high)?.checked_sub(self.delay(low)?)
    }

    /// The spread of points whose largest delay is that of `highest` and smallest that of `lowest`.
    fn spread(self, highest: Point, lowest: Point) -> Option<Spread> {
        let width = self.gap(highest, lowest)?;
        Some(Spread { width, q: self.q })
    }
}

/// A spread of delays: an exact fraction of ns, 0 or above.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Spread {
    /// The numerator.
    pub(super) width: i128,
    /// The denominator, above 0.
    pub(super) q: i64,
}

impl Spread {
    /// The order of two spreads by value: their whole ns, then the rests, each below its
    /// denominator, so that no product leaves 126 bits.
    pub(super) fn order(self, other: Spread) -> Option<Ordering> {
        let parts = |spread: Spread| {
            let q = i128::from(spread.q);
            Some((
                spread.width.checked_div_euclid(q)?,
                spread.width.checked_rem_euclid(q)?,
            ))
        };
        let ((whole, rest), (other_whole, other_rest)) = (parts(self)?, parts(other)?);
        let left = rest.checked_mul(i128::from(other.q))?;
        let right = other_rest.checked_mul(i128::from(self.q))?;
        Some(whole.cmp(&other_whole).then(left.cmp(&right)))
    }

    /// Whether the spread is above `limit_ns`; one of exactly the limit is not.
    ///
    /// Implements: TOR-TXCAP-094, TOR-TXCAP-095
    pub(crate) fn above(self, limit_ns: i64) -> bool {
        // The limit in ns x q. A product of two `i64`: exact.
        let limit_ns_q = i128::from(limit_ns).saturating_mul(i128::from(self.q));
        self.width > limit_ns_q
    }

    /// The spread in whole ns, rounded up.
    ///
    /// Implements: TOR-TXCAP-107
    pub(crate) fn ceil_ns(self) -> i128 {
        let q = i128::from(self.q);
        // The denominator is above 0, and with a rest it is above 1: exact for every spread.
        let whole = self.width.checked_div(q).unwrap_or_default();
        let rest = self.width.checked_rem(q).unwrap_or_default();
        whole.saturating_add(i128::from(rest > 0))
    }
}

/// The map of schedule time to capture time that makes the spread of the frames smallest.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ClockMap {
    /// Its slope.
    pub(super) slope: Slope,
    /// The spread of the frames under it.
    pub(super) spread: Spread,
}

impl ClockMap {
    /// The clock map of `frames`, whose entries never go back, with a rate within `bounds`: the
    /// smallest spread such a rate gives and, of the rates that give it, the one nearest to 0;
    /// `None` without a frame.
    ///
    /// The spread falls and then rises with the rate, as for [`Hull::clock_map`], but several
    /// frames may lie on one entry, and then a whole range of rates can give the smallest spread:
    /// all of them where every frame lies on one entry.
    ///
    /// Implements: TOR-TXCAP-148
    pub(in crate::checks) fn within(
        frames: impl IntoIterator<Item = Point>,
        bounds: &RateBounds,
    ) -> Option<ClockMap> {
        let hull = Hull::of_frames(frames)?;
        let [least, most] = Slope::ends(bounds);
        let mut walk = Walk::new(&hull)?;
        while is_first(walk.next_slope(), Some(least))? {
            walk.advance()?;
        }
        let mut slope = least;
        while walk.rise()? < 0 {
            let next = walk.next_slope();
            if !is_first(next, Some(most))? {
                slope = most;
                break;
            }
            slope = next?;
            walk.advance()?;
        }
        if walk.rise()? == 0 {
            // The spread is level from here to the next edge.
            let next = walk.next_slope();
            let end = if is_first(next, Some(most))? {
                next?
            } else {
                most
            };
            if slope.order(Slope::NOMINAL)?.is_lt() {
                slope = if Slope::NOMINAL.order(end)?.is_lt() {
                    Slope::NOMINAL
                } else {
                    end
                };
            }
        }
        let spread = slope.spread(walk.highest, walk.lowest)?;
        Some(ClockMap { slope, spread })
    }

    /// The spread of the frames under the map.
    pub(crate) fn spread(&self) -> Spread {
        self.spread
    }

    /// The entry time, rounded down to a whole us, at which a frame stamped `s_ns` has the delay of
    /// `other`: at an entry at this time or before it its delay is that or more, at a later one
    /// less. `None` when it is out of range or the map does not rise.
    pub(in crate::checks) fn entry_us(&self, other: Point, s_ns: i64) -> Option<i64> {
        let Slope { p, q } = self.slope;
        let after_ns = i128::from(s_ns).checked_sub(i128::from(other.s_ns))?;
        let after_us = after_ns
            .checked_mul(i128::from(q))?
            .checked_div_euclid(Some(p).filter(|&p| p > 0)?)?;
        other.e_us.checked_add(i64::try_from(after_us).ok()?)
    }

    /// The rate r in hundredths of ppb, rounded to the nearest, half away from zero.
    ///
    /// Implements: TOR-TXCAP-107
    pub(crate) fn rate_hundredths(self) -> i128 {
        let Slope { p, q } = self.slope;
        let divisor = i128::from(q);
        // excess / divisor is the rate in ppb, the divisor above 0. The map of frames has the slope
        // 1000, one of the bounds of `within` or that of a chord, a difference of two `i64` over an
        // `i64`, so every step is below 2^103: exact for all stamps and times.
        let excess = p
            .saturating_sub(divisor.saturating_mul(i128::from(NS_PER_US)))
            .saturating_mul(PPB_PER_NS_IN_US);
        let twice = (excess.saturating_abs())
            .saturating_mul(2 * HUNDREDTHS)
            .saturating_add(divisor);
        let hundredths = twice
            .checked_div(divisor.saturating_mul(2))
            .unwrap_or_default();
        hundredths.saturating_mul(excess.signum())
    }
}

/// One side of the hull: the points a line above (or below) all points can touch, in the order of
/// their entries.
#[derive(Debug, Clone)]
struct Chain {
    /// The points in use, then points left by a push or its undoing.
    points: Vec<Point>,
    /// The number of points in use.
    len: usize,
    /// The order of the slope of an edge to that of the next one.
    bend: Ordering,
}

/// What a push changed in a chain.
#[derive(Debug, Clone, Copy)]
struct Change {
    /// The number of points in use before.
    len: usize,
    /// The point the new one took the place of.
    replaced: Option<Point>,
}

impl Chain {
    /// A chain without points whose edges have the order `bend` to the next ones.
    fn new(bend: Ordering) -> Chain {
        Chain {
            points: Vec::new(),
            len: 0,
            bend,
        }
    }

    /// The points in use.
    fn points(&self) -> &[Point] {
        // A push and its undoing leave `len` within the points held: never the default.
        self.points.get(..self.len).unwrap_or_default()
    }

    /// The number of points that stay in use when `point`, of a later entry, comes after them.
    ///
    /// When a point goes, all points after it go too, so the place is found by halving.
    fn kept(&self, point: Point) -> Option<usize> {
        let points = self.points();
        // The first point always stays.
        let (mut low, mut high) = (points.len().min(1), points.len());
        // The last point first: most points of a capture come with few changes.
        let mut probe = points.len().saturating_sub(1);
        while low < high {
            let (before, at) = (points.get(probe.checked_sub(1)?)?, points.get(probe)?);
            let edge = Slope::chord(*before, *at)?;
            if edge.order(Slope::chord(*at, point)?)? == self.bend {
                low = probe.checked_add(1)?;
            } else {
                high = probe;
            }
            probe = low.midpoint(high);
        }
        Some(low)
    }

    /// Adds `point`, whose entry must be later than all before.
    fn push(&mut self, point: Point) -> Option<Change> {
        if self.points().last().is_some_and(|p| p.e_us >= point.e_us) {
            return None;
        }
        let kept = self.kept(point)?;
        let mut change = Change {
            len: self.len,
            replaced: None,
        };
        match self.points.get_mut(kept) {
            Some(place) => change.replaced = Some(std::mem::replace(place, point)),
            None => self.points.push(point),
        }
        self.len = kept.checked_add(1)?;
        Some(change)
    }

    /// Undoes the last push that is not undone yet, which made `change`.
    fn undo(&mut self, change: Change) {
        let place = self.len.checked_sub(1).and_then(|i| self.points.get_mut(i));
        if let (Some(place), Some(replaced)) = (place, change.replaced) {
            *place = replaced;
        }
        self.len = change.len;
    }
}

/// The points of one side of the hull of `points`, whose entries rise: of the upper side for `bend`
/// `Greater`, the order of the slope of an edge to that of the next one, of the lower for `Less`.
pub(super) fn one_side(bend: Ordering, points: &[Point]) -> Option<Vec<Point>> {
    let mut chain = Chain::new(bend);
    for &point in points {
        chain.push(point)?;
    }
    chain.points.truncate(chain.len);
    Some(chain.points)
}

/// The upper and the lower hull of the points of frames, taken in the order of their entries.
#[derive(Debug, Clone)]
pub(super) struct Hull {
    /// The upper hull: the slopes of its edges fall.
    upper: Chain,
    /// The lower hull: the slopes of its edges rise.
    lower: Chain,
}

/// What [`Hull::append`] changed, for [`Hull::undo`].
#[derive(Debug)]
pub(super) struct Undo {
    /// The changes of the upper hull, the first one first.
    upper: Vec<Change>,
    /// The changes of the lower hull, the first one first.
    lower: Vec<Change>,
}

impl Hull {
    /// The hull of no point.
    pub(super) fn new() -> Hull {
        Hull {
            upper: Chain::new(Ordering::Greater),
            lower: Chain::new(Ordering::Less),
        }
    }

    /// The hull of `frames`, whose entries never go back: of those on one entry the largest stamp
    /// is a point of the upper side and the smallest one of the lower. `None` when an entry goes
    /// back.
    ///
    /// Implements: TOR-TXCAP-148
    fn of_frames(frames: impl IntoIterator<Item = Point>) -> Option<Hull> {
        let mut hull = Hull::new();
        let mut frames = frames.into_iter().peekable();
        while let Some(first) = frames.next() {
            let (mut lowest, mut highest) = (first, first);
            while let Some(same) = frames.next_if(|frame| frame.e_us == first.e_us) {
                lowest.s_ns = lowest.s_ns.min(same.s_ns);
                highest.s_ns = highest.s_ns.max(same.s_ns);
            }
            hull.upper.push(highest)?;
            hull.lower.push(lowest)?;
        }
        Some(hull)
    }

    /// The points of the upper hull in the order of their entries.
    pub(super) fn upper(&self) -> &[Point] {
        self.upper.points()
    }

    /// The points of the lower hull in the order of their entries.
    pub(super) fn lower(&self) -> &[Point] {
        self.lower.points()
    }

    /// Adds a point, whose entry must be later than all before; after a `None` the hull is of no
    /// use.
    pub(super) fn push(&mut self, point: Point) -> Option<()> {
        self.upper.push(point)?;
        self.lower.push(point)?;
        Some(())
    }

    /// Adds the points of `later`, their entries moved by `by_us` and then later than all before;
    /// after a `None` the hull is of no use.
    pub(super) fn append(&mut self, later: &Hull, by_us: i64) -> Option<Undo> {
        let add = |chain: &mut Chain, points: &[Point]| -> Option<Vec<Change>> {
            let moved = points.iter().map(|point| {
                let e_us = point.e_us.checked_add(by_us)?;
                chain.push(Point { e_us, ..*point })
            });
            moved.collect()
        };
        Some(Undo {
            upper: add(&mut self.upper, later.upper())?,
            lower: add(&mut self.lower, later.lower())?,
        })
    }

    /// Takes back the last `append` that is not taken back yet, which gave `undo`; no point may
    /// have been pushed since.
    pub(super) fn undo(&mut self, undo: Undo) {
        for change in undo.upper.into_iter().rev() {
            self.upper.undo(change);
        }
        for change in undo.lower.into_iter().rev() {
            self.lower.undo(change);
        }
    }

    /// The number of points held in memory, those of undone changes too.
    pub(super) fn held(&self) -> usize {
        // Points that lie in memory: never saturates.
        (self.upper.points.len()).saturating_add(self.lower.points.len())
    }

    /// The clock map of the points: the slope of their smallest spread, the rate 0 for a single
    /// point; `None` without a point.
    ///
    /// The spread falls while the largest delay is that of the later entry ([`Walk`]), so the edge
    /// that ends this has the best slope, the only one: entries differ, so the spread is nowhere
    /// level.
    ///
    /// Implements: TOR-TXCAP-052
    pub(super) fn clock_map(&self) -> Option<ClockMap> {
        let mut walk = Walk::new(self)?;
        let mut slope = Slope::NOMINAL;
        while walk.rise()? < 0 {
            slope = walk.next_slope()?;
            walk.advance()?;
        }
        let spread = slope.spread(walk.highest, walk.lowest)?;
        Some(ClockMap { slope, spread })
    }
}

/// Whether the edge of the slope `one` comes before that of `other`, or with it, while the slope
/// rises; an edge that is not there comes last. `None` when a number is out of range.
pub(super) fn is_first(one: Option<Slope>, other: Option<Slope>) -> Option<bool> {
    match (one, other) {
        (Some(one), Some(other)) => Some(one.order(other)?.is_le()),
        (one, _) => Some(one.is_some()),
    }
}

/// The points of the largest and the smallest delay while the slope rises from below every edge.
///
/// The first moves to earlier entries along the upper hull and the second to later ones along the
/// lower hull, each at the slopes of the edges.
#[derive(Debug, Clone)]
pub(super) struct Walk<'a> {
    /// The points of the upper hull still to come, the last one first.
    upper: &'a [Point],
    /// The points of the lower hull still to come.
    lower: &'a [Point],
    /// The slope at which the largest delay moves on.
    upper_next: Option<Slope>,
    /// The slope at which the smallest delay moves on.
    lower_next: Option<Slope>,
    /// Whether the largest delay is the first of the two to move on.
    is_upper_first: bool,
    /// The point of the largest delay.
    pub highest: Point,
    /// The point of the smallest delay.
    pub lowest: Point,
}

impl<'a> Walk<'a> {
    /// The walk over the edges of `hull`, before the first; `None` for a hull without a point or
    /// when a number is out of range.
    pub(super) fn new(hull: &'a Hull) -> Option<Walk<'a>> {
        Walk::over(hull.upper(), hull.lower())
    }

    /// The walk over the edges of an upper and a lower hull.
    pub(super) fn over(upper: &'a [Point], lower: &'a [Point]) -> Option<Walk<'a>> {
        let (&highest, upper) = upper.split_last()?;
        let (&lowest, lower) = lower.split_first()?;
        let mut walk = Walk {
            upper,
            lower,
            upper_next: None,
            lower_next: None,
            is_upper_first: false,
            highest,
            lowest,
        };
        walk.see_upper()?;
        walk.see_lower()?;
        walk.see_first()?;
        Some(walk)
    }

    /// Finds the slope at which the largest delay moves on.
    fn see_upper(&mut self) -> Option<()> {
        self.upper_next = match self.upper.last() {
            Some(&to) => Some(Slope::chord(to, self.highest)?),
            None => None,
        };
        Some(())
    }

    /// Finds the slope at which the smallest delay moves on.
    fn see_lower(&mut self) -> Option<()> {
        self.lower_next = match self.lower.first() {
            Some(&to) => Some(Slope::chord(self.lowest, to)?),
            None => None,
        };
        Some(())
    }

    /// Finds which of the two moves on first.
    fn see_first(&mut self) -> Option<()> {
        self.is_upper_first = is_first(self.upper_next, self.lower_next)?;
        Some(())
    }

    /// The slope of the next edge; `None` after the last one.
    pub(super) fn next_slope(&self) -> Option<Slope> {
        if self.is_upper_first {
            self.upper_next
        } else {
            self.lower_next
        }
    }

    /// Goes over the next edge; `None` after the last one or when a number is out of range.
    pub(super) fn advance(&mut self) -> Option<()> {
        if self.is_upper_first {
            (self.highest, self.upper) = self.upper.split_last().map(|(&p, rest)| (p, rest))?;
            self.see_upper()?;
        } else {
            (self.lowest, self.lower) = self.lower.split_first().map(|(&p, rest)| (p, rest))?;
            self.see_lower()?;
        }
        self.see_first()
    }

    /// Goes over the edges of a slope below 0.
    pub(super) fn go_to_level(&mut self) -> Option<()> {
        while self.next_slope().is_some_and(|next| next.p < 0) {
            self.advance()?;
        }
        Some(())
    }

    /// What the spread rises by with the slope here, ns per (ns per us); below 0 where it falls.
    pub(super) fn rise(&self) -> Option<i64> {
        self.lowest.e_us.checked_sub(self.highest.e_us)
    }

    /// The spread under `slope`, up to the next edge from here, in ns times its denominator.
    pub(super) fn width(&self, slope: Slope) -> Option<i128> {
        slope.gap(self.highest, self.lowest)
    }

    /// The slope at which the spread here, which falls, is that of `other`, which rises.
    pub(super) fn crossing(&self, other: &Walk) -> Option<Slope> {
        let at_0 = |walk: &Walk| walk.width(Slope::LEVEL);
        let p = at_0(self)?.checked_sub(at_0(other)?)?;
        let q = other.rise()?.checked_sub(self.rise()?).filter(|&q| q > 0)?;
        Some(Slope { p, q })
    }
}
