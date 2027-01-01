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
//!
//! For the pauses in doubt the search runs again with one size of one pause barred
//! ([`Search::another`]). What it finds without a fit at the places up to that pause holds for that
//! search alone, and is forgotten before the next; below it the search is the ordinary one.

use std::collections::BTreeMap;
use std::collections::btree_map::Entry;
use std::ops::Range;

#[cfg(test)]
use super::counts::Counts;
use super::doubt::Doubt;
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
pub(super) type At = (usize, u64);

/// The regions searched without a fit.
#[derive(Debug)]
pub(super) struct Remembered {
    /// The regions of each place, those of a search with a barred size alone marked and last.
    regions: BTreeMap<(bool, At), Vec<Region>>,
    /// The places up to this segment are those of such a search; 0 for none.
    barred_until: usize,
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
            barred_until: 0,
            bytes: 0,
            most_bytes,
            #[cfg(test)]
            counts: Counts::default(),
        }
    }

    /// The parts of `region` outside the regions remembered at `at`; `None` when a number is out of
    /// range.
    pub(super) fn left(&self, at: At, region: Region) -> Option<Vec<Region>> {
        let regions = self.regions.get(&self.key(at));
        region.outside_all(regions.map_or(&[], Vec::as_slice))
    }

    /// Where the regions of `at` are.
    fn key(&self, at: At) -> (bool, At) {
        (at.0 <= self.barred_until, at)
    }

    /// Makes ready for a search with a size of the pause before segment `segment` barred.
    fn bar_until(&mut self, segment: usize) {
        for region in self.regions.split_off(&(true, (0, 0))).values().flatten() {
            self.bytes = self.bytes.saturating_sub(bytes_of(region));
        }
        self.barred_until = segment;
    }

    /// Remembers `region`, searched to the end at `at` without a fit, while there is room.
    pub(super) fn keep(&mut self, at: At, region: Region) {
        // At most the limit and one region: never saturates.
        let bytes = self.bytes.saturating_add(bytes_of(&region));
        if bytes > self.most_bytes {
            return;
        }
        self.bytes = bytes;
        match self.regions.entry(self.key(at)) {
            // Most places have one region: room for one only.
            Entry::Vacant(place) => {
                place.insert(vec![region]);
            }
            Entry::Occupied(mut place) => place.get_mut().push(region),
        }
    }
}

/// What `region` takes, bytes.
fn bytes_of(region: &Region) -> u64 {
    // Lines that lie in memory: never saturates.
    let lines = region.above().len().saturating_add(region.below().len());
    u64::try_from(lines)
        .unwrap_or(u64::MAX)
        .saturating_mul(LINE_BYTES)
        .saturating_add(REGION_BYTES)
}

/// A segment ready to be placed.
#[derive(Debug)]
pub(super) struct Placeable<'a> {
    /// The segment.
    pub segment: &'a Segment<'a>,
    /// The position in the repeated part its first frame lies on.
    residue: usize,
    /// The clock maps that fit it on the entries from `residue` on.
    pub region: Region,
}

/// What the regions of one capture have in common.
#[derive(Debug, Clone, Copy)]
pub(super) struct Common {
    /// The stamp theirs count from, that of the first frame, ns.
    pub zero_ns: i64,
    /// Their steepest slope, ns per us.
    pub steepest: i128,
    /// The spread limit, ns.
    pub ls_ns: i64,
}

impl Common {
    /// That of `segments`, one at least; `None` when a number is out of range.
    pub(super) fn of(segments: &[Segment], ls_ns: i64) -> Option<Common> {
        let stamps = || segments.iter().flat_map(|s| s.frames).map(|f| f.stamp_ns);
        // Two frames lie 1 us apart or more, so no slope beyond this fits them.
        let steepest = i128::from(stamps().max()?)
            .checked_sub(i128::from(stamps().min()?))?
            .checked_add(i128::from(ls_ns))?
            .checked_add(1)?;
        Some(Common {
            zero_ns: stamps().next()?,
            steepest,
            ls_ns,
        })
    }
}

impl<'a> Placeable<'a> {
    /// `segment` on the entries of `schedule` from `residue` on, which are of its VLs; `None` when
    /// a number is out of range.
    pub(super) fn new(
        schedule: &Schedule,
        segment: &'a Segment<'a>,
        residue: usize,
        common: Common,
    ) -> Option<Placeable<'a>> {
        let mut hull = Hull::new();
        for (position, frame) in (u64::try_from(residue).ok()?..).zip(segment.frames) {
            hull.push(Point {
                e_us: schedule.e_us(position)?,
                s_ns: frame.stamp_ns.checked_sub(common.zero_ns)?,
            })?;
        }
        Some(Placeable {
            segment,
            residue,
            region: Region::of_hull(&hull, common.ls_ns, common.steepest)?,
        })
    }

    /// `segment`, which lies on no entries of its VLs: no clock map fits it.
    pub(super) fn nowhere(segment: &'a Segment<'a>, common: Common) -> Option<Placeable<'a>> {
        Some(Placeable {
            segment,
            residue: 0,
            region: Region::of_hull(&Hull::new(), common.ls_ns, common.steepest)?,
        })
    }
}

/// A place on the way through the pauses.
#[derive(Debug)]
pub(super) struct Step {
    /// The place.
    pub at: At,
    /// The regions to search after the one of now.
    waiting: Vec<Region>,
    /// The region searched now; `None` when all are done.
    pub now: Option<Now>,
}

/// The search of one region at a place.
#[derive(Debug)]
pub(super) struct Now {
    /// The region.
    pub region: Region,
    /// The numbers of repeated parts left to try for the next segment.
    pub parts: Range<u64>,
    /// The size of the pause tried now.
    size: u64,
    /// Whether a placement was found in the region.
    fits: bool,
}

/// The search over the sizes of the pauses.
pub(super) struct Search<'a> {
    /// The schedule.
    schedule: &'a Schedule,
    /// The tolerances.
    tolerances: &'a Tolerances,
    /// The segments, two at least.
    segments: &'a [Placeable<'a>],
    /// What was searched without a fit.
    remembered: &'a mut Remembered,
    /// A segment and the size of the pause before it that is not tried.
    barred: Option<(usize, u64)>,
}

/// The fitting placement of `segments`, each of a period of frames at least; `None` when none fits.
///
/// Where the schedule repeats within the period, the placement fits again with every opening one
/// or more parts later, with the same sizes, the same entries in every pause and the same delays.
/// So the smallest spread never decides between openings, and the earliest is the one of the first
/// part.
///
/// When several fit, the pauses in doubt go into `doubt`, if one is given.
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
    doubt: Option<&mut Doubt>,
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
    let mut search = Search::new(schedule, tolerances, &ready, remembered);
    let mut found = search.run()?.into_iter();
    let Some(sizes) = found.next() else {
        return Ok(None);
    };
    let first = Chosen { opening, sizes };
    let Some(second) = found.next() else {
        return Ok(Some(first));
    };
    if let Some(doubt) = doubt {
        *doubt = Doubt::of(&mut search, schedule, segments, &first, &second)?;
    }
    Err(PlacementError::NotUnique)
}

/// The segments with their regions, each on the entries from its one of `residues` on; `None` when
/// a number is out of range.
fn placeable<'a>(
    schedule: &Schedule,
    segments: &'a [Segment<'a>],
    residues: &[usize],
    ls_ns: i64,
) -> Option<Vec<Placeable<'a>>> {
    let common = Common::of(segments, ls_ns)?;
    let ready = |(segment, &residue)| Placeable::new(schedule, segment, residue, common);
    segments.iter().zip(residues).map(ready).collect()
}

impl<'a> Search<'a> {
    /// The search over the sizes of the pauses between `segments`, two at least.
    pub(super) fn new(
        schedule: &'a Schedule,
        tolerances: &'a Tolerances,
        segments: &'a [Placeable<'a>],
        remembered: &'a mut Remembered,
    ) -> Search<'a> {
        Search {
            schedule,
            tolerances,
            segments,
            remembered,
            barred: None,
        }
    }

    /// The sizes of a fitting placement with another size than `size` in the pause of the index
    /// `pause`; `None` when there is none.
    pub(super) fn another(
        &mut self,
        pause: usize,
        size: u64,
    ) -> Result<Option<Vec<u64>>, PlacementError> {
        let segment = pause.checked_add(1).ok_or(PlacementError::OutOfRange)?;
        self.barred = Some((segment, size));
        self.remembered.bar_until(segment);
        Ok(self.run()?.pop())
    }

    /// The sizes of the first two fitting placements that differ in them, or of the only one; of
    /// the first alone when a size is barred.
    fn run(&mut self) -> Result<Vec<Vec<u64>>, PlacementError> {
        #[cfg(test)]
        self.remembered.counts.searches_all();
        let mut found: Vec<Vec<u64>> = Vec::new();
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
            if self.barred == Some((step.at.0, now.size)) {
                continue;
            }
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
            if found.last() != Some(&sizes) {
                found.push(sizes);
            }
            if found.len() > 1 || self.barred.is_some() {
                return Ok(found);
            }
            for now in steps.iter_mut().filter_map(|step| step.now.as_mut()) {
                now.fits = true;
            }
        }
        Ok(found)
    }

    /// The step after the first segment.
    pub(super) fn first(&mut self) -> Option<Step> {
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
    pub(super) fn go_on(&mut self, step: &mut Step) -> Option<()> {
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
    pub(super) fn place(&self, (segment, last): At, now: &mut Now, part: u64) -> Option<(At, i64)> {
        let next = self.segments.get(segment)?;
        let position = self.schedule.position(next.residue, part)?;
        now.size = position.checked_sub(last)?.checked_sub(1)?;
        let after = (segment.checked_add(1)?, next.segment.last(position)?);
        Some((after, self.schedule.parts_us(part)?))
    }

    /// The step at `after`: the next segment of the place `at`, whose region of now is `region`,
    /// lies `by_us` later than in the first repeated part.
    pub(super) fn after(&mut self, at: At, region: &Region, after: At, by_us: i64) -> Option<Step> {
        let next = self.segments.get(at.0)?;
        self.step(after, region.met(&next.region, by_us)?)
    }
}
