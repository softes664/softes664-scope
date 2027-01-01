// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! How far a capture fits that no placement fits as a whole (TOR-TXCAP-150): the longest beginning
//! of it that one fits.
//!
//! A placement of some frames is one of fewer of them too, so the spread and the entries of a
//! beginning tell of every shorter one, and the longest is found by halves.
//!
//! Over pauses the segments that lie by themselves are placed as in [`Search`], depth first, up to
//! the first one that does not. Every region reached before a segment says that all frames before
//! that segment fit; where the segment does not fit as a whole, its longest beginning is looked
//! for. A beginning of fewer frames than the repeated part may lie at several positions, so each
//! entry of the VL of its first frame is tried. A region is remembered when no beginning longer
//! than the longest so far goes on from it. That stays true when the longest grows, so the part of
//! a later region inside of it need not be searched. The search ends early once the longest reaches
//! as far as the last of these segments fits by itself.

use super::hull::{Hull, Point};
use super::region::{Extent, Region};
use super::schedule::Schedule;
use super::search::{At, Common, Placeable, REMEMBERED_BYTES, Remembered, Search};
use super::segments::{Segment, segments};
use super::sizes::{candidates, parts};
use super::{Seen, Tolerances};

/// The ES frames whose stamps count in no spread, by their indexes: each keeps its entry.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(in crate::checks) struct LeftOut {
    /// Those out of their time (TOR-TXCAP-152).
    pub named: Vec<usize>,
    /// The two of which one is, when the run has one such pair alone (TOR-TXCAP-153).
    pub either: Option<[usize; 2]>,
}

/// How far a capture fits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::checks) enum Reach {
    /// A placement fits all ES frames.
    All,
    /// One fits those before the first pause; the others were not looked at.
    ToPause,
    /// No placement fits the ES frames up to the one of this index, but one fits those before it.
    Below(usize),
}

/// How far `frames`, the ES frames of a capture that no placement on `schedule` fits, do fit
/// without the stamps of `left_out`. When no placement was taken of the capture (`is_taken`), those
/// before the first pause alone are looked at.
///
/// Frames too close leave a capture with a pause without a placement (TOR-TXCAP-114), so where one
/// was taken over pauses there is no stamp to leave out.
///
/// `None` without a frame or when a number is out of range, which no capture reaches.
///
/// Implements: TOR-TXCAP-150
pub(in crate::checks) fn reach(
    schedule: &Schedule,
    frames: &[Seen],
    tolerances: &Tolerances,
    is_taken: bool,
    left_out: &LeftOut,
) -> Option<Reach> {
    let cut = segments(frames);
    let has_pause = cut.len() > 1;
    if is_taken && has_pause {
        let mut remembered = Remembered::new(REMEMBERED_BYTES);
        return over_pauses(schedule, &cut, tolerances, &mut remembered);
    }
    let &first = cut.first()?;
    // A frame behind the pause is not looked at, with its stamp or without.
    let mut is_out = vec![false; first.len()];
    for &frame in &left_out.named {
        if let Some(is_out) = is_out.get_mut(frame) {
            *is_out = true;
        }
    }
    let fitting = longest(schedule, first, &is_out, tolerances.ls_ns)?;
    let mut fits = fitting == first.len();
    for &frame in left_out.either.iter().flatten() {
        if fits || frame >= first.len() {
            continue;
        }
        let mut is_out = is_out.clone();
        *is_out.get_mut(frame)? = true;
        fits = longest(schedule, first, &is_out, tolerances.ls_ns)? == first.len();
    }
    Some(match (fits, has_pause) {
        (true, false) => Reach::All,
        (true, true) => Reach::ToPause,
        (false, _) => Reach::Below(fitting),
    })
}

/// The number of `frames`, one at least and without a pause, up to the first one with which no
/// placement fits them; the stamps of those `is_out` do not count.
///
/// Two openings of different positions in the repeated part carry the VLs of the same frames for
/// less than that part, so all but one of them end soon.
///
/// Implements: TOR-TXCAP-093, TOR-TXCAP-150
fn longest(schedule: &Schedule, frames: &[Seen], is_out: &[bool], ls_ns: i64) -> Option<usize> {
    let zero_ns = frames.first()?.stamp_ns;
    let mut most = 0;
    for mut laid in Laid::all(schedule, frames, is_out, zero_ns)? {
        if laid.matched <= most {
            continue;
        }
        laid.go_far(|hull| {
            // Without a stamp the spread is 0.
            let has_stamp = !hull.lower().is_empty();
            Some(!has_stamp || !hull.clock_map()?.spread.above(ls_ns))
        })?;
        most = most.max(laid.frames);
    }
    Some(most)
}

/// How far the frames of the segments `cut`, two at least, fit; what is searched goes into
/// `remembered`.
///
/// Implements: TOR-TXCAP-093, TOR-TXCAP-150
pub(super) fn over_pauses(
    schedule: &Schedule,
    cut: &[&[Seen]],
    tolerances: &Tolerances,
    remembered: &mut Remembered,
) -> Option<Reach> {
    let &first = cut.first()?;
    let fitting = longest(schedule, first, &[], tolerances.ls_ns)?;
    if fitting < first.len() {
        return Some(Reach::Below(fitting));
    }
    let segments = Segment::all(cut, schedule)?;
    let common = Common::of(&segments, tolerances.ls_ns)?;
    // Those before the first one that lies nowhere by itself, and that one: none lies beyond it.
    let mut ready = Vec::new();
    for segment in &segments {
        let placed = match segment.residue() {
            Some(residue) => Placeable::new(schedule, segment, residue, common)?,
            None => Placeable::nowhere(segment, common)?,
        };
        let is_nowhere = placed.region.extent() == Extent::Empty;
        ready.push(placed);
        if is_nowhere {
            break;
        }
    }
    let mut farthest = Farthest {
        schedule,
        tolerances,
        segments: &ready,
        common,
        segment: 0,
        frames: 0,
        beginnings: Vec::new(),
    };
    farthest.go_to(1)?;
    // No beginning of the last of them is longer behind the pauses than by itself.
    let last = ready.len().checked_sub(1)?;
    let most = longest(schedule, ready.last()?.segment.frames, &[], common.ls_ns)?;
    let mut search = Search::new(schedule, tolerances, &ready, remembered);
    let mut steps = vec![search.first()?];
    while let Some(step) = steps.last_mut() {
        if farthest.segment == last && farthest.frames >= most {
            break;
        }
        let Some(now) = &mut step.now else {
            steps.pop();
            continue;
        };
        let Some(part) = now.parts.next() else {
            // Where the segment fits as a whole, the farthest is beyond it by now.
            if step.at.0 == farthest.segment {
                farthest.go_on(step.at, &now.region)?;
            }
            search.go_on(step)?;
            continue;
        };
        let (at, by_us) = search.place(step.at, now, part)?;
        if at.0 == ready.len() {
            return Some(Reach::All);
        }
        farthest.go_to(at.0)?;
        let next = search.after(step.at, &now.region, at, by_us)?;
        steps.push(next);
    }
    let before = cut.iter().take(farthest.segment).map(|s| s.len());
    // The frames of a capture: never saturates.
    let frames = before.fold(farthest.frames, usize::saturating_add);
    Some(Reach::Below(frames))
}

/// The longest beginning of a capture found so far that a placement fits.
struct Farthest<'a> {
    /// The schedule.
    schedule: &'a Schedule,
    /// The tolerances.
    tolerances: &'a Tolerances,
    /// The segments searched.
    segments: &'a [Placeable<'a>],
    /// What their regions have in common.
    common: Common,
    /// The index of the segment it ends in: every frame before that is in it.
    segment: usize,
    /// The number of frames of that segment in it.
    frames: usize,
    /// The beginnings of that segment, from each entry its first frame may lie on.
    beginnings: Vec<Beginning<'a>>,
}

/// A beginning of a segment as long as the longest found, and what one frame more leaves.
struct Beginning<'a> {
    /// The beginning.
    laid: Laid<'a>,
    /// The clock maps that fit it with the next frame, once they are asked for. Those of a shorter
    /// beginning would do, too, but then many a region would be searched by halves for nothing.
    next: Option<Region>,
}

impl Farthest<'_> {
    /// Notes that the frames before the segment of the index `segment` fit.
    fn go_to(&mut self, segment: usize) -> Option<()> {
        if segment <= self.segment {
            return Some(());
        }
        let frames = self.segments.get(segment)?.segment.frames;
        let laid = Laid::all(self.schedule, frames, &[], self.common.zero_ns)?;
        self.beginnings = laid
            .into_iter()
            .map(|laid| Beginning { laid, next: None })
            .collect();
        (self.segment, self.frames) = (segment, 0);
        Some(())
    }

    /// Looks for a longer beginning of the segment it ends in, which comes after the place `at` of
    /// a search whose region is `region`.
    fn go_on(&mut self, (segment, last): At, region: &Region) -> Option<()> {
        let step_ns = self.segments.get(segment)?.segment.step_ns;
        let positions = candidates(self.schedule, last, step_ns, self.tolerances)?;
        let common = self.common;
        for beginning in &mut self.beginnings {
            let Beginning {
                laid,
                next: next_of,
            } = beginning;
            if laid.matched <= self.frames {
                continue;
            }
            if laid.frames < self.frames {
                laid.add_up_to(self.frames)?;
                *next_of = None;
            }
            let of_hull = |hull: &Hull| Region::of_hull(hull, common.ls_ns, common.steepest);
            let next = if let Some(next) = next_of {
                next
            } else {
                let mut longer = laid.clone();
                longer.add_up_to(self.frames.checked_add(1)?)?;
                next_of.insert(of_hull(&longer.hull)?)
            };
            let among = parts(self.schedule, &positions, laid.residue)?;
            // The sizes that fit are one run: whether there is one, not which.
            let fits = |later: &Region| {
                let sizes = region.sizes(later, self.schedule.repeat_us(), &among)?;
                Some(!sizes.is_empty())
            };
            if fits(next)? {
                laid.go_far(|hull| fits(&of_hull(hull)?))?;
                self.frames = laid.frames;
                *next_of = None;
            }
        }
        Some(())
    }
}

/// The first of some frames that follow each other without a pause, on the entries from one
/// position on.
#[derive(Debug, Clone)]
struct Laid<'a> {
    /// The schedule.
    schedule: &'a Schedule,
    /// All of the frames.
    all: &'a [Seen],
    /// Which of them have a stamp that does not count, by index; none where it ends.
    is_out: &'a [bool],
    /// The stamp the points of the hull count from, ns.
    zero_ns: i64,
    /// The position of the first one in the repeated part.
    residue: usize,
    /// The number of frames up to the first one on an entry of another VL.
    matched: usize,
    /// The number of frames taken, at most those.
    frames: usize,
    /// The hull of these whose stamps count.
    hull: Hull,
}

impl<'a> Laid<'a> {
    /// No frame yet of `frames`, one at least, for each entry of the VL of the first one in the
    /// repeated part of `schedule`: none for a frame of no VL.
    fn all(
        schedule: &'a Schedule,
        frames: &'a [Seen],
        is_out: &'a [bool],
        zero_ns: i64,
    ) -> Option<Vec<Laid<'a>>> {
        let Some(vl) = frames.first()?.vl else {
            return Some(Vec::new());
        };
        let laid = |&residue: &usize| {
            let entries = schedule.entries().iter().cycle().skip(residue);
            let is_matched = |(frame, vl): &(&Seen, usize)| frame.vl == Some(*vl);
            let pairs = frames.iter().zip(entries.map(|entry| entry.vl));
            Laid {
                schedule,
                all: frames,
                is_out,
                zero_ns,
                residue,
                matched: pairs.take_while(is_matched).count(),
                frames: 0,
                hull: Hull::new(),
            }
        };
        Some(schedule.residues(vl).iter().map(laid).collect())
    }

    /// Takes the frames up to the number `frames`.
    fn add_up_to(&mut self, frames: usize) -> Option<()> {
        let added = self.all.get(self.frames..frames)?;
        for (index, frame) in (self.frames..frames).zip(added) {
            if self.is_out.get(index) == Some(&true) {
                continue;
            }
            let position = u64::try_from(self.residue.checked_add(index)?).ok()?;
            self.hull.push(Point {
                e_us: self.schedule.e_us(position)?,
                s_ns: frame.stamp_ns.checked_sub(self.zero_ns)?,
            })?;
        }
        self.frames = frames;
        Some(())
    }

    /// Takes as many of the frames matched as fit by `fits`, which a hull keeps with fewer frames;
    /// those taken fit. The steps double as long as the frames fit, so the work grows with the
    /// frames taken, not with those left.
    fn go_far(&mut self, fits: impl Fn(&Hull) -> Option<bool>) -> Option<()> {
        let (mut most, mut step) = (self.matched, 1_usize);
        while self.frames < most {
            let left = most.checked_sub(self.frames)?;
            let mut longer = self.clone();
            longer.add_up_to(self.frames.checked_add(step.min(left.div_ceil(2)))?)?;
            if fits(&longer.hull)? {
                *self = longer;
                step = step.saturating_mul(2);
            } else {
                most = longer.frames.checked_sub(1)?;
            }
        }
        Some(())
    }
}
