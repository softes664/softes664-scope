// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Where the frames of the End System lie in the schedule of the table: the pauses of a capture,
//! its placement and its clock map (TOR-TXCAP-050, 052, 093, 099, 110 to 112, 114).
//!
//! [`of_run`] makes the [`Placement`] once per run, before the checks, which only read it. It asks
//! the check of the BAG (TOR-TXCAP-091) first: when that fails in a capture with a pause or of too
//! few frames, no placement is taken; else the input errors come in the order of [`place`]. The
//! positions of the schedule count its TX entries over consecutive periods from 0; position 0 is
//! the first entry of the period of the opening.

#[cfg(test)]
mod counts;
mod delays;
mod hull;
mod nearest;
mod passed;
mod region;
mod schedule;
mod search;
mod segments;
mod sizes;

use std::fmt;

use scope_decode::table::Table;

use delays::Delays;
use hull::{ClockMap, Hull, Point};
use nearest::{Held, most_points, nearest};
use schedule::{Schedule, TxEntry, tx_entries};
use search::{REMEMBERED_BYTES, Remembered, fitting};
use segments::{
    Chosen, LONGEST_PAUSE_NS, Segment, long_enough, long_segment_frames, pauses_between,
    pauses_in_range, segments,
};

pub(in crate::checks) use delays::Extent;
pub(in crate::checks) use passed::{LOST_OUT_OF_RANGE, Passed, passed_unplaced};

use super::board::Board;
use super::timing::early_frames;
use super::tolerances::Tolerances;
use crate::limits::Limits;
use crate::pcapng::Capture;

/// The placement of the frames of a run.
#[expect(
    clippy::large_enum_variant,
    reason = "a run has one, so its size does not count"
)]
#[derive(Debug, Clone)]
pub(crate) enum Placement {
    /// The capture has no ES frame.
    NoFrame,
    /// None is taken: ES frames of a VL come closer than its BAG allows, and the capture has a
    /// pause or too few ES frames (TOR-TXCAP-114). It holds the pauses, in file order, of no known
    /// size.
    NotTaken(Vec<Pause>),
    /// Every ES frame has its entry.
    Placed(Pauses),
}

/// Where every ES frame lies in the schedule, and the clock map of that placement.
#[expect(
    clippy::struct_field_names,
    reason = "the pauses are one part of it, as the frames are"
)]
#[derive(Debug, Clone)]
pub(crate) struct Pauses {
    /// The TX entries the positions count.
    pub schedule: Schedule,
    /// The entry of the first ES frame.
    pub opening: TxEntry,
    /// The ES frames, in file order.
    pub frames: Vec<PlacedFrame>,
    /// The pauses, in file order.
    pub pauses: Vec<Pause>,
    /// The clock map over all ES frames.
    pub map: ClockMap,
    /// The delays of the ES frames under the clock map, of all and per VL.
    pub delays: Delays,
}

/// An ES frame on its entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PlacedFrame {
    /// The position of its entry.
    pub position: u64,
    /// Its entry.
    pub entry: TxEntry,
    /// The time of its entry from that of the opening entry, over the periods between, us.
    pub e_us: i64,
    /// Its stamp from that of the first ES frame, ns.
    pub s_ns: i64,
}

/// A pause: losses marked between two consecutive ES frames.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Pause {
    /// The index of the ES frame before it.
    pub before: usize,
    /// The index of the ES frame after it.
    pub after: usize,
    /// The losses marked in it.
    pub losses: u64,
    /// The later stamp less the earlier one, ns.
    pub step_ns: i64,
    /// The number of TX entries that went by in it; `None` without a placement.
    pub size: Option<u64>,
}

/// An ES frame as the placement sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Seen {
    /// The index of its VL record; `None` for a frame of no VL.
    vl: Option<usize>,
    /// Its stamp, ns.
    stamp_ns: i64,
    /// The losses marked on the records after the ES frame before it, up to its own.
    losses_before: u64,
}

/// Why a capture has no placement to judge: an input error, shown as its cause. Segments and
/// pauses count from 1 in file order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PlacementError {
    /// A segment has fewer ES frames than the period has TX entries (TOR-TXCAP-110).
    SegmentTooShort {
        /// The segment.
        segment: usize,
        /// Its ES frames.
        frames: usize,
        /// The least number asked for.
        needed: usize,
    },
    /// No segment has two periods of ES frames and one more (TOR-TXCAP-110).
    NoLongSegment {
        /// The ES frames of the longest segment.
        longest: usize,
        /// The least number asked for.
        needed: usize,
    },
    /// The stamps on both sides of a pause lie too far apart (TOR-TXCAP-112).
    PauseTooLong {
        /// The pause.
        pause: usize,
        /// The later stamp less the earlier one, ns.
        step_ns: i64,
    },
    /// Two fitting placements give a VL another number of entries in a pause (TOR-TXCAP-099).
    NotUnique,
    /// A number left the range it is computed in.
    OutOfRange,
}

impl fmt::Display for PlacementError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PlacementError::SegmentTooShort {
                segment,
                frames,
                needed,
            } => write!(
                f,
                "segment {segment} of the capture has {frames} ES frames, expected at least \
                 {needed}, the TX entries of a period"
            ),
            PlacementError::NoLongSegment { longest, needed } => write!(
                f,
                "the longest segment of the capture has {longest} ES frames, expected at least \
                 {needed}, the TX entries of two periods + 1"
            ),
            PlacementError::PauseTooLong { pause, step_ns } => write!(
                f,
                "pause {pause} of the capture lasts {step_ns} ns, expected at most \
                 {LONGEST_PAUSE_NS}"
            ),
            PlacementError::NotUnique => f.write_str(
                "two fitting placements of the frames give a VL another number of TX entries in a \
                 pause",
            ),
            PlacementError::OutOfRange => {
                f.write_str("a number of the placement of the frames is out of range")
            }
        }
    }
}

impl std::error::Error for PlacementError {}

/// The placement of the ES frames of `board`, those of `capture`, on the TX entries of `table`;
/// none is taken when frames come closer than the BAG allows and the capture has a pause or fewer
/// frames than a long segment.
///
/// # Errors
/// An input error, as [`place`] gives it: with frames too close only
/// [`PlacementError::OutOfRange`], which no capture reaches.
///
/// Implements: TOR-TXCAP-114
pub(in crate::checks) fn of_run(
    table: &Table,
    capture: &Capture<'_>,
    limits: &Limits,
    board: &Board<'_>,
) -> Result<Placement, PlacementError> {
    let schedule = Schedule::new(tx_entries(table));
    let tolerances = Tolerances::of(limits, &capture.setup);
    let frames = seen(capture, board);
    let cut = segments(&frames);
    let has_pause = cut.len() > 1;
    if (has_pause || frames.len() < long_segment_frames(schedule.len()))
        && !early_frames(table, board, &tolerances).is_empty()
    {
        // The pauses alone: a segment may be a single frame here, and what `Segment` keeps of each
        // grows with the entries of the period.
        return Ok(Placement::NotTaken(pauses_between(&cut)));
    }
    place(schedule, &frames, &tolerances)
}

/// The placement a test gives the ES frames of `board`, those of `capture`: the first one on the TX
/// entry of `table` at position `opening`, and `sizes`, the TX entries that go by in each pause.
/// Nothing is searched and no input error of a run is judged, so a few frames do.
#[cfg(test)]
pub(in crate::checks) fn as_given(
    table: &Table,
    capture: &Capture<'_>,
    board: &Board<'_>,
    opening: usize,
    sizes: &[u64],
) -> Placement {
    let schedule = Schedule::new(tx_entries(table));
    let seen = seen(capture, board);
    if seen.is_empty() {
        return Placement::NoFrame;
    }
    Placement::Placed(Pauses::as_given(schedule, &seen, opening, sizes))
}

/// The ES frames of `board`, those of `capture`, as the placement sees them.
///
/// Implements: TOR-TXCAP-093
fn seen(capture: &Capture<'_>, board: &Board<'_>) -> Vec<Seen> {
    let mut frames = board.frames.iter().peekable();
    let mut seen = Vec::with_capacity(board.frames.len());
    let mut losses = 0_u64;
    for record in &capture.records {
        // The marks of a capture add up to its total at most, a number of 32 bits.
        losses = losses.saturating_add(u64::from(record.losses));
        if let Some(frame) = frames.next_if(|f| f.record.number == record.number) {
            seen.push(Seen {
                vl: frame.vl,
                stamp_ns: record.stamp_ns,
                losses_before: std::mem::take(&mut losses),
            });
        }
    }
    seen
}

/// The placement of `frames`, in file order, on the entries of `schedule`: the fitting one, or the
/// nearest when none fits.
///
/// # Errors
/// The first of these: a segment too short or none long enough, a pause too long, two fitting
/// placements that differ in the entries of a pause; or a number out of range.
///
/// Implements: TOR-TXCAP-050, TOR-TXCAP-099, TOR-TXCAP-110, TOR-TXCAP-111, TOR-TXCAP-112
fn place(
    schedule: Schedule,
    frames: &[Seen],
    tolerances: &Tolerances,
) -> Result<Placement, PlacementError> {
    if frames.is_empty() {
        return Ok(Placement::NoFrame);
    }
    let cut = segments(frames);
    long_enough(&cut, schedule.len())?;
    pauses_in_range(&cut)?;
    let segments = Segment::all(&cut, &schedule).ok_or(PlacementError::OutOfRange)?;
    // What the search remembers goes before the other placement needs memory.
    let mut remembered = Remembered::new(REMEMBERED_BYTES);
    let found = fitting(&schedule, &segments, tolerances, &mut remembered)?;
    drop(remembered);
    let chosen = if let Some(chosen) = found {
        chosen
    } else {
        let mut held = Held::new(most_points(frames.len(), schedule.repeat_len()));
        nearest(&schedule, &segments, tolerances, &mut held).ok_or(PlacementError::OutOfRange)?
    };
    let pauses = Pauses::new(schedule, &segments, pauses_between(&cut), chosen);
    pauses
        .map(Placement::Placed)
        .ok_or(PlacementError::OutOfRange)
}

impl Pauses {
    /// The frames of `segments` on the entries of `schedule` that the placement chosen gives them,
    /// and `pauses`, those between the segments, with their sizes; `None` without a frame, without
    /// one size for each pause, or when a number is out of range, that of a delay among them.
    fn new(
        schedule: Schedule,
        segments: &[Segment],
        mut pauses: Vec<Pause>,
        Chosen { opening, sizes }: Chosen,
    ) -> Option<Pauses> {
        // A size too few would leave the frames after its pause out, unseen by every check.
        if sizes.len() != pauses.len() {
            return None;
        }
        let zero_ns = segments.first()?.frames.first()?.stamp_ns;
        let mut next = u64::try_from(opening).ok()?;
        let opening = schedule.entry(next)?;
        let start_us = schedule.e_us(next)?;
        let mut frames: Vec<PlacedFrame> = Vec::new();
        let mut hull = Hull::new();
        // No pause before the first segment, then one of each size.
        let sized = pauses.iter_mut().zip(sizes).map(Some);
        for (segment, pause) in segments.iter().zip(std::iter::once(None).chain(sized)) {
            if let Some((pause, size)) = pause {
                pause.size = Some(size);
                next = next.checked_add(size)?;
            }
            for frame in segment.frames {
                let placed = PlacedFrame {
                    position: next,
                    entry: schedule.entry(next)?,
                    e_us: schedule.e_us(next)?.checked_sub(start_us)?,
                    s_ns: frame.stamp_ns.checked_sub(zero_ns)?,
                };
                hull.push(placed.point())?;
                frames.push(placed);
                next = next.checked_add(1)?;
            }
        }
        let map = hull.clock_map()?;
        let delays = Delays::of(&frames, map.slope)?;
        Some(Pauses {
            schedule,
            opening,
            frames,
            pauses,
            map,
            delays,
        })
    }

    /// The placement of `frames`, one at least, the first on position `opening`, with `sizes` TX
    /// entries in the pauses.
    #[cfg(test)]
    fn as_given(schedule: Schedule, frames: &[Seen], opening: usize, sizes: &[u64]) -> Pauses {
        let cut = segments(frames);
        let pauses = pauses_between(&cut);
        assert_eq!(pauses.len(), sizes.len(), "a size for each pause");
        let sizes = sizes.to_vec();
        let segments = Segment::all(&cut, &schedule).unwrap();
        Pauses::new(schedule, &segments, pauses, Chosen { opening, sizes }).unwrap()
    }

    /// The number of TX entries of VL record `vl` from the first to the last placed entry, those of
    /// the pauses included.
    ///
    /// Implements: TOR-TXCAP-010
    pub(in crate::checks) fn entries_placed(&self, vl: usize) -> Option<u64> {
        self.entries_until(vl, self.frames.last()?.position)
    }

    /// The number of TX entries of VL record `vl` from the first placed entry to that at
    /// `position`, those of the pauses included.
    fn entries_until(&self, vl: usize, position: u64) -> Option<u64> {
        let first = self.frames.first()?.position;
        let count = position.checked_sub(first)?.checked_add(1)?;
        self.schedule.entry_count(vl, first, count)
    }

    /// The delays computed again, for a test that measures the time of their pass.
    #[cfg(test)]
    pub(in crate::checks) fn delays_anew(&self) -> Option<Delays> {
        Delays::of(&self.frames, self.map.slope)
    }
}

impl PlacedFrame {
    /// The frame as a point of the clock map.
    fn point(&self) -> Point {
        Point {
            e_us: self.e_us,
            s_ns: self.s_ns,
        }
    }
}

#[cfg(test)]
#[expect(
    clippy::arithmetic_side_effects,
    reason = "test arithmetic on the entries, positions and random numbers it draws"
)]
mod tests;
