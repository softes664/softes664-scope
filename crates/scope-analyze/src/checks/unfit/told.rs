// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Whether one placement is without doubt that of a capture in which none fits, or none was taken
//! (TOR-TXCAP-144, 146, 147, 154).
//!
//! One candidate is worked out, then judged by the texts. The frames of the VLs that count come
//! first: each has one entry at which it can be in range (`lay`), and it is in range there when it
//! disagrees with at most half of those around it. The other frames are held against the ones in
//! range so found (`against`). A placement that meets the texts is always this candidate: its
//! frames in range agree with each other, and everywhere they are more than half.

mod against;
mod lay;

use std::ops::Range;

use scope_decode::table::{Table, VlDef};

use self::against::{Against, Agreement, Held};
use super::super::pauses::{ClockMap, Point, Schedule, Seen};
use super::super::tolerances::{RateBounds, Tolerances};
use super::counting::{Numbers, Vls};
use crate::NS_PER_US;
use crate::cli::Net;

/// The cuts tried, evenly over a repeat of the schedule: the offsets of the first long frames in
/// range fill less than two thirds of it, so one of three cuts is not among them.
const CUTS: i64 = 3;

/// The repeats of the schedule that the positions count before the smallest stamp: more than any
/// entry of a placement that is told, or one tried beside it, can lie before that stamp.
const REPEATS_BEFORE: i64 = 8;

/// A placement that is told.
#[derive(Debug, Clone)]
pub(super) struct Told {
    /// The place of each ES frame, in file order.
    pub places: Vec<FramePlace>,
    /// The clock map over the frames in range, its rate within the bounds.
    pub map: ClockMap,
}

/// The place of an ES frame in a placement that is told.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum FramePlace {
    /// In range at the entry of its VL at this position of the schedule. The positions count from
    /// some repeat of the schedule before the capture.
    InRange(u64),
    /// Out of range at every entry of its VL.
    OutOfRange,
    /// The frame has no VL and so no entry.
    NoVl,
}

/// The placement that is told of `frames`, the ES frames of a capture in file order, on `schedule`,
/// that of `table` on `net`; `None` when none is, or when a number is out of range.
///
/// Implements: TOR-TXCAP-146
pub(super) fn told(
    table: &Table,
    net: Net,
    schedule: &Schedule,
    frames: &[Seen],
    tolerances: &Tolerances,
) -> Option<Told> {
    let case = Case::of(table, net, schedule, frames, tolerances)?;
    let mut tried: Vec<Vec<i64>> = Vec::new();
    for cut in 0..CUTS {
        let Some(offsets_ns) = case.first_offsets_ns(case.cut_ns(cut)?) else {
            continue;
        };
        if tried.iter().any(|before| is_shifted(before, &offsets_ns)) {
            continue;
        }
        if let Some(told) = case.placed(offsets_ns.clone()) {
            return Some(told);
        }
        tried.push(offsets_ns);
    }
    None
}

/// Whether two lists of the same frames differ by one shift of them all.
fn is_shifted(one_ns: &[i64], other_ns: &[i64]) -> bool {
    let mut shifts = one_ns.iter().zip(other_ns).map(|(a, b)| a.checked_sub(*b));
    let first = shifts.next();
    shifts.all(|shift| Some(shift) == first)
}

/// The entries of its VL at which a frame agrees with enough of the frames around it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Fitting {
    /// None.
    Nowhere,
    /// This one alone.
    At(i64),
    /// Two or more.
    Several,
}

impl Fitting {
    /// The one entry.
    fn entry(self) -> Option<i64> {
        match self {
            Fitting::At(entry) => Some(entry),
            Fitting::Nowhere | Fitting::Several => None,
        }
    }
}

/// The entries of a transmit VL, over all periods, each by its number from 0 for the first one of
/// the first period: one every BAG.
#[derive(Debug, Clone, Copy)]
pub(super) struct Sent<'a> {
    /// The time of the first one, us.
    first_us: i64,
    /// The BAG, us.
    bag_us: i64,
    /// The positions of those in the first of the parts that the schedule repeats.
    residues: &'a [usize],
}

impl<'a> Sent<'a> {
    /// Those of the VL `record`, the record of the index `vl`; `None` for one without an entry.
    pub(super) fn of(schedule: &'a Schedule, vl: usize, record: &VlDef) -> Option<Sent<'a>> {
        let residues = schedule.residues(vl);
        let first_us = schedule.e_us(schedule.position(*residues.first()?, 0)?)?;
        Some(Sent {
            first_us,
            // A BAG is a number of ms.
            bag_us: record.bag_ns().checked_div(NS_PER_US)?,
            residues,
        })
    }

    /// The last entry at `e_us` or before it, one before the first when it is below 0.
    pub(super) fn last_until(&self, e_us: i64) -> Option<i64> {
        (e_us.checked_sub(self.first_us)?).checked_div_euclid(self.bag_us)
    }

    /// The last entry at `e_ns` or before it, one before the first when it is below 0.
    fn last_until_ns(&self, e_ns: i64) -> Option<i64> {
        // The entries lie on whole us.
        self.last_until(e_ns.checked_div_euclid(NS_PER_US)?)
    }

    /// The time of `entry`, us.
    fn e_us(&self, entry: i64) -> Option<i64> {
        self.first_us.checked_add(entry.checked_mul(self.bag_us)?)
    }

    /// The time of `entry`, ns.
    fn e_ns(&self, entry: i64) -> Option<i64> {
        self.e_us(entry)?.checked_mul(NS_PER_US)
    }

    /// The position of `entry` in `schedule`; `None` for one before the first.
    pub(super) fn position(&self, schedule: &Schedule, entry: i64) -> Option<u64> {
        let entry = u64::try_from(entry).ok()?;
        let in_part = u64::try_from(self.residues.len()).ok()?;
        let residue = usize::try_from(entry.checked_rem(in_part)?).ok()?;
        schedule.position(*self.residues.get(residue)?, entry.checked_div(in_part)?)
    }
}

/// A capture whose placement may be told: it has the VLs and the frames that takes.
#[derive(Debug)]
pub(super) struct Case<'a> {
    /// The TX entries of the network.
    schedule: &'a Schedule,
    /// The entries of each VL record, where it is a transmit VL of the network.
    sent: Vec<Option<Sent<'a>>>,
    /// The time after which the schedule repeats, ns.
    repeat_ns: i64,
    /// The ES frames, in file order.
    frames: &'a [Seen],
    /// The stamp that lies at the time 0 of the entries, ns: whole repeats of the schedule after
    /// the smallest one, about half way to the largest. So stamps as far apart as they can be, and
    /// their entries by a clock that is faster, lie in range on both sides of it.
    origin_ns: i64,
    /// The repeats of the schedule from the position 0 of a placement told to that time.
    repeats_before: i64,
    /// The long frames and the VLs that count.
    numbers: Numbers,
    /// When two frames agree.
    agreement: Agreement,
    /// The bounds of the rates of both clocks.
    bounds: RateBounds,
    /// Ls, ns.
    ls_ns: i64,
    /// How far below the offset of a frame in range that of a long one after it can lie, ns.
    below_ns: i64,
    /// The indexes of the ES frames of the VLs that count.
    counting: Vec<usize>,
    /// Those of the long frames.
    long: Vec<usize>,
    /// The smallest stamp from each long frame on, ns after the origin.
    least_from_ns: Vec<i64>,
}

impl<'a> Case<'a> {
    /// The case of `frames`, as [`told`] takes them; `None` when no placement of it can be told,
    /// whatever the stamps: too few VLs count, or there are too few long frames or frames of VLs
    /// that count.
    ///
    /// Implements: TOR-TXCAP-146
    pub(super) fn of(
        table: &Table,
        net: Net,
        schedule: &'a Schedule,
        frames: &'a [Seen],
        tolerances: &Tolerances,
    ) -> Option<Case<'a>> {
        let numbers = Numbers::of(table, net, schedule, frames, tolerances)?;
        Case::with(numbers, table, net, schedule, frames, tolerances)
    }

    /// The case of `frames` as [`Case::of`] gives it, with the numbers of TOR-TXCAP-145 at hand.
    ///
    /// Implements: TOR-TXCAP-146
    pub(super) fn with(
        numbers: Numbers,
        table: &Table,
        net: Net,
        schedule: &'a Schedule,
        frames: &'a [Seen],
        tolerances: &Tolerances,
    ) -> Option<Case<'a>> {
        let transmit = |vl: &VlDef| vl.transmits_on(net.bit());
        let transmit_vls = table.vls.iter().filter(|vl| transmit(vl)).count();
        let counted = &numbers.counting.records;
        if !numbers.long.records.is_subset(counted) || counted.len() < transmit_vls.min(2) {
            return None;
        }
        let of_vls = |vls: &Vls| -> Vec<usize> {
            let frames = frames.iter().enumerate();
            let of = frames.filter(|(_, frame)| vls.has(frame.vl));
            of.map(|(index, _)| index).collect()
        };
        let (counting, long) = (of_vls(&numbers.counting), of_vls(&numbers.long));
        if long.len() < numbers.long.window() || counting.len() < numbers.counting.window() {
            return None;
        }
        let repeat_ns = schedule.repeat_us().checked_mul(NS_PER_US)?;
        let stamps_ns = || frames.iter().map(|frame| frame.stamp_ns);
        let smallest_ns = stamps_ns().min()?;
        let half_ns = stamps_ns().max()?.checked_sub(smallest_ns)? / 2;
        let repeats = half_ns.checked_div(repeat_ns)?;
        let vls = table.vls.iter().enumerate();
        let mut case = Case {
            schedule,
            sent: vls
                .map(|(vl, record)| Sent::of(schedule, vl, record).filter(|_| transmit(record)))
                .collect(),
            repeat_ns,
            frames,
            origin_ns: smallest_ns.checked_add(repeat_ns.checked_mul(repeats)?)?,
            repeats_before: repeats.checked_add(REPEATS_BEFORE)?,
            below_ns: below_ns(numbers.s_ns, tolerances)?,
            numbers,
            agreement: Agreement::of(tolerances),
            bounds: tolerances.rate_bounds(),
            ls_ns: tolerances.ls_ns,
            counting,
            long,
            least_from_ns: Vec::new(),
        };
        case.least_from_ns = case.least_from_ns()?;
        Some(case)
    }

    /// The smallest stamp from each long frame on, ns after the origin.
    fn least_from_ns(&self) -> Option<Vec<i64>> {
        let mut least_ns = i64::MAX;
        let from_last = self.long.iter().rev().map(|&frame| {
            least_ns = least_ns.min(self.s_ns(frame)?);
            Some(least_ns)
        });
        let mut all: Vec<i64> = from_last.collect::<Option<_>>()?;
        all.reverse();
        Some(all)
    }

    /// The cut `number` of [`CUTS`], ns.
    pub(super) fn cut_ns(&self, number: i64) -> Option<i64> {
        Some(self.repeat_ns.checked_mul(number)? / CUTS)
    }

    /// The VL of ES frame `frame`.
    fn vl(&self, frame: usize) -> Option<usize> {
        self.frames.get(frame)?.vl
    }

    /// The entries of the VL of ES frame `frame`.
    fn sent(&self, frame: usize) -> Option<&Sent<'a>> {
        self.sent.get(self.vl(frame)?)?.as_ref()
    }

    /// The stamp of ES frame `frame`, ns after the origin.
    fn s_ns(&self, frame: usize) -> Option<i64> {
        (self.frames.get(frame)?.stamp_ns).checked_sub(self.origin_ns)
    }

    /// The point of ES frame `frame` at `entry` of its VL.
    fn point(&self, frame: usize, entry: i64) -> Option<Point> {
        Some(Point {
            e_us: self.sent(frame)?.e_us(entry)?,
            s_ns: self.s_ns(frame)?,
        })
    }

    /// The placement that is told when the first long frames have the offsets `offsets_ns`; `None`
    /// when none is. It ends at the first condition that does not hold.
    ///
    /// Implements: TOR-TXCAP-146
    pub(super) fn placed(&self, offsets_ns: Vec<i64>) -> Option<Told> {
        let laid = self.lay(offsets_ns)?;
        // A frame that can be in range nowhere is out of range: often this ends it.
        if !self.are_most_in_range(&laid) {
            return None;
        }
        let counting = self.counting_in_range(&laid)?;
        #[cfg(test)]
        super::counts::counts_a_cut();
        drop(laid);
        if !self.are_most_in_range(&counting) || !are_ends_in_range(&counting) {
            return None;
        }
        let points = self.points(self.counting.iter().copied().zip(&counting))?;
        if !never_go_back(&points) {
            return None;
        }
        let map = self.map_in_limit(&points)?;
        let entries = self.all_in_range(&counting, &map, *points.first()?)?;
        let points = self.points((0..).zip(&entries))?;
        if !never_go_back(&points) {
            return None;
        }
        let map = self.map_in_limit(&points)?;
        let places = entries.iter().enumerate();
        Some(Told {
            places: places
                .map(|(frame, &entry)| self.place(frame, entry))
                .collect::<Option<_>>()?,
            map,
        })
    }

    /// The points of the frames that are in range, of `entries`: ES frames, each with its entry
    /// when it is in range.
    fn points<'b>(
        &self,
        entries: impl Iterator<Item = (usize, &'b Option<i64>)>,
    ) -> Option<Vec<Point>> {
        let in_range = entries.filter_map(|(frame, &entry)| Some((frame, entry?)));
        in_range
            .map(|(frame, entry)| self.point(frame, entry))
            .collect()
    }

    /// The place of ES frame `frame`, in range at `entry` when it has one.
    fn place(&self, frame: usize, entry: Option<i64>) -> Option<FramePlace> {
        Some(match (self.vl(frame), entry) {
            (None, _) => FramePlace::NoVl,
            (_, None) => FramePlace::OutOfRange,
            (_, Some(entry)) => {
                let sent = self.sent(frame)?;
                let in_part = i64::try_from(sent.residues.len()).ok()?;
                let before = self.repeats_before.checked_mul(in_part)?;
                FramePlace::InRange(sent.position(self.schedule, entry.checked_add(before)?)?)
            }
        })
    }

    /// The frames of the VLs that count around a frame, by their numbers among these frames: as
    /// many as the TX entries of a period before it and as many after it or, where one side has
    /// fewer, twice as many at that end of the capture. `before` is the number of them before the
    /// frame; one that `counts` is not one of them, but lies between them and is taken in here.
    ///
    /// Implements: TOR-TXCAP-147
    fn around(&self, before: usize, counts: bool) -> Option<Range<usize>> {
        let entries = self.numbers.counting.entries;
        let len = entries.checked_mul(2)?.checked_add(usize::from(counts))?;
        let last = self.counting.len().checked_sub(len)?;
        let start = before.saturating_sub(entries).min(last);
        Some(start..start.checked_add(len)?)
    }

    /// Of `laid`, the entry of each frame of a VL that counts at which it can be in range, those at
    /// which it is: it disagrees with at most as many of the frames around it as the schedule has
    /// entries of these VLs in a period.
    ///
    /// The order in the file stands here for that of the entries. It is the same for frames in
    /// range, and any other frame disagrees with more by it.
    ///
    /// Implements: TOR-TXCAP-146, TOR-TXCAP-147
    fn counting_in_range(&self, laid: &[Option<i64>]) -> Option<Vec<Option<i64>>> {
        let held = self.held(laid)?;
        let mut against = Against::new(self.agreement, &held)?;
        let judged = self.counting.iter().zip(laid).enumerate();
        let entry_in_range = |(number, (&frame, &entry)): (usize, (&usize, &Option<i64>))| {
            let Some(entry) = entry else {
                return Some(None);
            };
            let around = self.around(number, true)?;
            let earlier = held.among(&(around.start..number))?;
            let later = held.among(&(number.checked_add(1)?..around.end))?;
            let at = self.sides(frame, entry)?;
            let disagreeing = against.disagreeing(earlier, later, at)?;
            Some((disagreeing <= self.numbers.counting.entries).then_some(entry))
        };
        judged.map(entry_in_range).collect()
    }

    /// The frames of the VLs that count at `entries`, the entry of each that has one.
    fn held(&self, entries: &[Option<i64>]) -> Option<Held> {
        let mut held = Held::new();
        for (&frame, &entry) in self.counting.iter().zip(entries) {
            let e_ns = match entry {
                Some(entry) => Some(self.sent(frame)?.e_ns(entry)?),
                None => None,
            };
            held.push(&self.agreement, self.s_ns(frame)?, e_ns);
        }
        Some(held)
    }

    /// The numbers of ES frame `frame` at `entry` of its VL.
    fn sides(&self, frame: usize, entry: i64) -> Option<against::Sides> {
        let e_ns = self.sent(frame)?.e_ns(entry)?;
        Some(self.agreement.sides(self.s_ns(frame)?, e_ns))
    }

    /// The entry of each ES frame that is in range, when the frames of the VLs that count are so at
    /// the entries `counting`, `map` is the clock map of these and `one` the point of one of them;
    /// `None` when one of the other frames can be at a place more: a frame of a VL that counts and
    /// is out of range at any entry, one of another VL at two.
    ///
    /// Implements: TOR-TXCAP-147
    fn all_in_range(
        &self,
        counting: &[Option<i64>],
        map: &ClockMap,
        one: Point,
    ) -> Option<Vec<Option<i64>>> {
        let held = self.held(counting)?;
        let mut against = Against::new(self.agreement, &held)?;
        let mut before = 0_usize;
        let mut entries = Vec::with_capacity(self.frames.len());
        for (frame, seen) in self.frames.iter().enumerate() {
            let counts = self.numbers.counting.has(seen.vl);
            let own = if counts { *counting.get(before)? } else { None };
            let entry = if seen.vl.is_none() || own.is_some() {
                own
            } else {
                let around = held.among(&self.around(before, counts)?)?;
                let until_us = map.entry_us(one, self.s_ns(frame)?)?;
                let fitting = self.fitting(frame, until_us, &around, &held, &mut against)?;
                match fitting {
                    Fitting::Several => return None,
                    Fitting::At(_) if counts => return None,
                    fitting => fitting.entry(),
                }
            };
            entries.push(entry);
            before = before.checked_add(usize::from(counts))?;
        }
        Some(entries)
    }

    /// The entries of its VL at which ES frame `frame` disagrees with at most as many of the frames
    /// `around` it, of those `held`, as the schedule has entries of the VLs that count in a period;
    /// `None` when a number is out of range.
    ///
    /// `until_us` is an entry time at which the frame would agree with every frame held. The
    /// farther an entry is from it, to either side, the more of them disagree, so the search ends
    /// on each side at the first entry at which too many do.
    ///
    /// Implements: TOR-TXCAP-147
    fn fitting(
        &self,
        frame: usize,
        until_us: i64,
        around: &Range<usize>,
        held: &Held,
        against: &mut Against<'_>,
    ) -> Option<Fitting> {
        let sent = self.sent(frame)?;
        let last = sent.last_until(until_us)?;
        let mut found = Fitting::Nowhere;
        for (first, step) in [(last, -1), (last.checked_add(1)?, 1)] {
            let mut entry = first;
            loop {
                let middle = held.until(around, sent.e_ns(entry)?)?;
                let (earlier, later) = (around.start..middle, middle..around.end);
                let at = self.sides(frame, entry)?;
                let disagreeing = against.disagreeing(earlier, later, at)?;
                if disagreeing > self.numbers.counting.entries {
                    break;
                }
                if found != Fitting::Nowhere {
                    return Some(Fitting::Several);
                }
                found = Fitting::At(entry);
                entry = entry.checked_add(step)?;
            }
        }
        Some(found)
    }

    /// Whether of any 2 x m + 1 successive long frames and of any 2 x n + 1 successive frames of
    /// VLs that count more than half are in range: those that have an entry in `entries`, one per
    /// frame of a VL that counts.
    ///
    /// Implements: TOR-TXCAP-146
    fn are_most_in_range(&self, entries: &[Option<i64>]) -> bool {
        let of_counting = self.counting.iter().zip(entries);
        let of_long = of_counting.filter(|(frame, _)| self.numbers.long.has(self.vl(**frame)));
        let long: Vec<bool> = of_long.map(|(_, entry)| entry.is_some()).collect();
        let counting: Vec<bool> = entries.iter().map(Option::is_some).collect();
        are_most(&long, &self.numbers.long) && are_most(&counting, &self.numbers.counting)
    }

    /// The clock map of `points`, frames in range, with a rate within the bounds; `None` when their
    /// spread is above Ls.
    ///
    /// Implements: TOR-TXCAP-146
    fn map_in_limit(&self, points: &[Point]) -> Option<ClockMap> {
        let map = ClockMap::within(points.iter().copied(), &self.bounds)?;
        (!map.spread().above(self.ls_ns)).then_some(map)
    }
}

/// How far the offset of a frame can lie below that of one of an entry not after its own when they
/// agree and their stamps are at most `s_ns` apart, ns, rounded down.
fn below_ns(s_ns: i64, tolerances: &Tolerances) -> Option<i64> {
    let bounds = tolerances.rate_bounds();
    let widened_ns = i128::from(s_ns).checked_add(i128::from(tolerances.ls_ns))?;
    let longest_ns = widened_ns
        .checked_mul(i128::from(bounds.es_fast))?
        .checked_div_euclid(i128::from(bounds.stamps_slow))?;
    i64::try_from(longest_ns.checked_sub(i128::from(s_ns))?).ok()
}

/// Whether of any successive frames of `vls`, as many as their window has, more than half are in
/// range, by `in_range` for each frame of these VLs, and whether there are so many frames.
///
/// Implements: TOR-TXCAP-146
fn are_most(in_range: &[bool], vls: &Vls) -> bool {
    // At most the number of frames: never saturates.
    let count = |frames: &[bool]| frames.iter().filter(|&&is_in| is_in).count();
    let window = vls.window();
    let Some(first) = in_range.get(..window) else {
        return false;
    };
    let mut inside = count(first);
    let mut moves = in_range.iter().zip(in_range.iter().skip(window));
    inside > vls.entries
        && moves.all(|(&gone, &come)| {
            inside = (inside.saturating_add(usize::from(come))).saturating_sub(usize::from(gone));
            inside > vls.entries
        })
}

/// Whether of the first two and of the last two frames of the VLs that count one at least is in
/// range: has an entry in `entries`, one per such frame.
///
/// Implements: TOR-TXCAP-154
fn are_ends_in_range(entries: &[Option<i64>]) -> bool {
    let is_one =
        |two: Option<&[Option<i64>; 2]>| two.is_some_and(|two| two.iter().any(Option::is_some));
    is_one(entries.first_chunk()) && is_one(entries.last_chunk())
}

/// Whether no frame of `points`, in file order, has an entry before that of the frame before it.
///
/// Implements: TOR-TXCAP-146
fn never_go_back(points: &[Point]) -> bool {
    points.is_sorted_by_key(|point| point.e_us)
}
