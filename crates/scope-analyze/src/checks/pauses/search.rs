// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The fitting placement of a capture (TOR-TXCAP-050, 093) and whether it is the only one
//! (TOR-TXCAP-099): a search over the sizes of the pauses, depth first, pause by pause.
//!
//! Every segment lies on the entries of its VLs at one position of the repeated part at most
//! ([`Segment::residue`]), so the opening is known and a placement is its list of sizes. What the
//! frames placed so far leave of the clock maps is a [`Region`]; the sizes a pause may have are
//! those at which the next segment leaves some of it.
//!
//! What fits after a pause depends on the next segment, on the position of the last frame before
//! it and on the region, not on the sizes that led there. So a region searched to the end without
//! a fit is remembered, and of a later one at the same place only what lies outside of it is
//! searched: the part inside has no fit either. A region with a fit is never remembered, so it
//! hides no second one.

use std::collections::BTreeMap;
use std::collections::btree_map::Entry;
use std::ops::Range;

#[cfg(test)]
use super::counts::Counts;
use super::hull::{Hull, Point};
use super::region::{Extent, Region};
use super::schedule::Schedule;
use super::segments::{Chosen, Segment};
use super::sizes::{candidates, parts};
use super::{PlacementError, Tolerances};

/// The most a run remembers, bytes.
pub(super) const REMEMBERED_BYTES: u64 = 1 << 30;

/// Bytes of a border line of a region.
const LINE_BYTES: u64 = 16;
/// Bytes counted for a region beside its lines, its place in the map included.
const REGION_BYTES: u64 = 128;

/// Where a region is searched: the index of the next segment and the position of the last frame
/// before it.
type At = (usize, u64);

/// The regions searched without a fit.
#[derive(Debug)]
pub(super) struct Remembered {
    /// The regions of each place.
    regions: BTreeMap<At, Vec<Region>>,
    /// What they take, bytes.
    pub bytes: u64,
    /// The most they may take, bytes.
    most_bytes: u64,
    /// What the searches with it did.
    #[cfg(test)]
    pub counts: Counts,
}

impl Remembered {
    /// Nothing, with room for `most_bytes`.
    pub(super) fn new(most_bytes: u64) -> Remembered {
        Remembered {
            regions: BTreeMap::new(),
            bytes: 0,
            most_bytes,
            #[cfg(test)]
            counts: Counts::default(),
        }
    }

    /// The parts of `region` outside the regions remembered at `at`; `None` when a number is out of
    /// range.
    pub(super) fn left(&self, at: At, region: Region) -> Option<Vec<Region>> {
        region.outside_all(self.regions.get(&at).map_or(&[], Vec::as_slice))
    }

    /// Remembers `region`, searched to the end at `at` without a fit, while there is room.
    pub(super) fn keep(&mut self, at: At, region: Region) {
        // Lines that lie in memory, and bytes of at most the limit and one region: never saturates.
        let lines = region.above().len().saturating_add(region.below().len());
        let bytes = u64::try_from(lines)
            .unwrap_or(u64::MAX)
            .saturating_mul(LINE_BYTES)
            .saturating_add(REGION_BYTES)
            .saturating_add(self.bytes);
        if bytes > self.most_bytes {
            return;
        }
        self.bytes = bytes;
        match self.regions.entry(at) {
            // Most places have one region: room for one only.
            Entry::Vacant(place) => {
                place.insert(vec![region]);
            }
            Entry::Occupied(mut place) => place.get_mut().push(region),
        }
    }
}

/// A segment ready to be placed.
#[derive(Debug)]
struct Placeable<'a> {
    /// The segment.
    segment: &'a Segment<'a>,
    /// The position in the repeated part its first frame lies on.
    residue: usize,
    /// The clock maps that fit it on the entries from `residue` on.
    region: Region,
}

/// A place on the way through the pauses.
#[derive(Debug)]
struct Step {
    /// The place.
    at: At,
    /// The regions to search after the one of now.
    waiting: Vec<Region>,
    /// The region searched now; `None` when all are done.
    now: Option<Now>,
}

/// The search of one region at a place.
#[derive(Debug)]
struct Now {
    /// The region.
    region: Region,
    /// The numbers of repeated parts left to try for the next segment.
    parts: Range<u64>,
    /// The size of the pause tried now.
    size: u64,
    /// Whether a placement was found in the region.
    fits: bool,
}

/// The search over the sizes of the pauses.
struct Search<'a> {
    /// The schedule.
    schedule: &'a Schedule,
    /// The tolerances.
    tolerances: &'a Tolerances,
    /// The segments, two at least.
    segments: &'a [Placeable<'a>],
    /// What was searched without a fit.
    remembered: &'a mut Remembered,
}

/// The fitting placement of `segments`, each of a period of frames at least; `None` when none fits.
///
/// Where the schedule repeats within the period, the placement fits again with every opening one
/// or more parts later, with the same sizes, the same entries in every pause and the same delays.
/// So the smallest spread never decides between openings, and the earliest is the one of the first
/// part.
///
/// # Errors
/// [`PlacementError::NotUnique`] at the second list of sizes that fits: each entry is of one VL, so
/// the entries of a pause of another size differ in number for a VL.
///
/// Implements: TOR-TXCAP-050, TOR-TXCAP-093, TOR-TXCAP-099
pub(super) fn fitting(
    schedule: &Schedule,
    segments: &[Segment],
    tolerances: &Tolerances,
    remembered: &mut Remembered,
) -> Result<Option<Chosen>, PlacementError> {
    let residues: Option<Vec<usize>> = segments.iter().map(Segment::residue).collect();
    let Some(residues) = residues else {
        return Ok(None);
    };
    let ready = placeable(schedule, segments, &residues, tolerances.ls_ns);
    let ready = ready.ok_or(PlacementError::OutOfRange)?;
    if ready.iter().any(|s| s.region.extent() == Extent::Empty) {
        return Ok(None);
    }
    let &opening = residues.first().ok_or(PlacementError::OutOfRange)?;
    if ready.len() == 1 {
        let sizes = Vec::new();
        return Ok(Some(Chosen { opening, sizes }));
    }
    let search = Search {
        schedule,
        tolerances,
        segments: &ready,
        remembered,
    };
    Ok(search.run()?.map(|sizes| Chosen { opening, sizes }))
}

/// The segments with their regions, each on the entries from its one of `residues` on; `None` when
/// a number is out of range.
fn placeable<'a>(
    schedule: &Schedule,
    segments: &'a [Segment<'a>],
    residues: &[usize],
    ls_ns: i64,
) -> Option<Vec<Placeable<'a>>> {
    let stamps = || segments.iter().flat_map(|s| s.frames).map(|f| f.stamp_ns);
    let zero_ns = stamps().next()?;
    // Two frames lie 1 us apart or more, so no slope beyond this fits them.
    let steepest = i128::from(stamps().max()?)
        .checked_sub(i128::from(stamps().min()?))?
        .checked_add(i128::from(ls_ns))?
        .checked_add(1)?;
    let ready = |(segment, &residue): (&'a Segment<'a>, &usize)| {
        let mut hull = Hull::new();
        for (position, frame) in (u64::try_from(residue).ok()?..).zip(segment.frames) {
            hull.push(Point {
                e_us: schedule.e_us(position)?,
                s_ns: frame.stamp_ns.checked_sub(zero_ns)?,
            })?;
        }
        Some(Placeable {
            segment,
            residue,
            region: Region::of_hull(&hull, ls_ns, steepest)?,
        })
    };
    segments.iter().zip(residues).map(ready).collect()
}

impl Search<'_> {
    /// The sizes of the one fitting placement; `None` when none fits.
    fn run(mut self) -> Result<Option<Vec<u64>>, PlacementError> {
        let mut found: Option<Vec<u64>> = None;
        let mut steps = vec![self.first().ok_or(PlacementError::OutOfRange)?];
        while let Some(step) = steps.last_mut() {
            let Some(now) = &mut step.now else {
                steps.pop();
                continue;
            };
            let Some(part) = now.parts.next() else {
                self.go_on(step).ok_or(PlacementError::OutOfRange)?;
                continue;
            };
            let placed = self.place(step.at, now, part);
            let (at, by_us) = placed.ok_or(PlacementError::OutOfRange)?;
            if at.0 < self.segments.len() {
                let next = self.after(step.at, &now.region, at, by_us);
                steps.push(next.ok_or(PlacementError::OutOfRange)?);
                continue;
            }
            #[cfg(test)]
            (self.remembered.counts).found(steps.iter().map(|step| step.waiting.len()));
            // The last segment lies too. The same sizes may come from two pieces of a region.
            let tried = || steps.iter().filter_map(|step| step.now.as_ref());
            let sizes: Vec<u64> = tried().map(|now| now.size).collect();
            if found.is_some_and(|found| found != sizes) {
                return Err(PlacementError::NotUnique);
            }
            found = Some(sizes);
            for now in steps.iter_mut().filter_map(|step| step.now.as_mut()) {
                now.fits = true;
            }
        }
        Ok(found)
    }

    /// The step after the first segment.
    fn first(&mut self) -> Option<Step> {
        let first = self.segments.first()?;
        let last = first.segment.last(u64::try_from(first.residue).ok()?)?;
        self.step((1, last), first.region.clone())
    }

    /// The step at `at` with `region`.
    fn step(&mut self, at: At, region: Region) -> Option<Step> {
        let mut step = Step {
            at,
            waiting: self.remembered.left(at, region)?,
            now: None,
        };
        self.go_on(&mut step)?;
        Some(step)
    }

    /// Ends the search of the region of now in `step`, if there is one, and begins with the last of
    /// those that wait.
    fn go_on(&mut self, step: &mut Step) -> Option<()> {
        if let Some(done) = step.now.take().filter(|now| !now.fits) {
            self.remembered.keep(step.at, done.region);
        }
        if let Some(region) = step.waiting.pop() {
            step.now = Some(self.begin(step.at, region)?);
        }
        Some(())
    }

    /// The search of `region` at `at`, before the first size.
    fn begin(&mut self, (segment, last): At, region: Region) -> Option<Now> {
        #[cfg(test)]
        self.remembered.counts.searches_region();
        let next = self.segments.get(segment)?;
        let positions = candidates(self.schedule, last, next.segment.step_ns, self.tolerances)?;
        let among = parts(self.schedule, &positions, next.residue)?;
        Some(Now {
            parts: region.sizes(&next.region, self.schedule.repeat_us(), &among)?,
            region,
            size: 0,
            fits: false,
        })
    }

    /// Places the next segment of the place `at` in the repeated part `part` and notes the size of
    /// the pause in `now`; gives the place after it and the time of that part, us.
    fn place(&self, (segment, last): At, now: &mut Now, part: u64) -> Option<(At, i64)> {
        let next = self.segments.get(segment)?;
        let position = self.schedule.position(next.residue, part)?;
        now.size = position.checked_sub(last)?.checked_sub(1)?;
        let after = (segment.checked_add(1)?, next.segment.last(position)?);
        Some((after, self.schedule.parts_us(part)?))
    }

    /// The step at `after`: the next segment of the place `at`, whose region of now is `region`,
    /// lies `by_us` later than in the first repeated part.
    fn after(&mut self, at: At, region: &Region, after: At, by_us: i64) -> Option<Step> {
        let next = self.segments.get(at.0)?;
        self.step(after, region.met(&next.region, by_us)?)
    }
}
