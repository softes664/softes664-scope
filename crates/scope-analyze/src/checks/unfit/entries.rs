// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! What the result file says of a placement that is told (TOR-TXCAP-148, 149, 151): the TX entry of
//! each ES frame and its distance from it, the entries without a frame and those of several.
//!
//! The stretches without a frame are found between the entries that have one, so a long silence
//! takes no more steps than a short one.

use std::collections::BTreeSet;
use std::ops::Range;

use scope_decode::table::Table;

use super::super::pauses::{ClockMap, Distance, Moments, Point, Schedule, Seen};
use super::told::{FramePlace, Sent, Told};
use crate::out::Stamp;
use crate::pcapng::Resolution;

/// The entries of a placement that is told, with the frames at them.
#[derive(Debug)]
pub(crate) struct Entries {
    /// How often the schedule repeats in a period.
    pub openings: usize,
    /// The clock map over the frames in range.
    pub map: ClockMap,
    /// The entry of each ES frame, in file order; `None` for a frame of no VL.
    pub frames: Vec<Option<Named>>,
    /// The stretches of entries without a frame where a loss of the link is marked, by their
    /// entries.
    pub lost: Vec<Stretch>,
    /// Those where none is marked.
    pub(super) missing: Vec<Stretch>,
    /// The entries of two or more frames in range, each with their number.
    pub(super) shared: Vec<Stretch>,
}

/// The entry that the line of a frame names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Named {
    /// The number of its period.
    pub period: u64,
    /// Its index in the entries of the table.
    pub entry: u16,
    /// The stamp of the frame less the moment of the entry, ns, rounded away from 0.
    pub delay_ns: i64,
    /// Whether the frame is in range there.
    pub(super) is_in_range: bool,
}

/// Successive TX entries without a frame, or one entry of several, by the first of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Stretch {
    /// The number of its period.
    pub period: u64,
    /// Its index in the entries of the table.
    pub entry: u16,
    /// The number of the entries, or that of the frames at the one entry.
    pub count: u64,
    /// The moment of the first entry; `None` for one below 0, which no stamp shows.
    pub at: Option<Stamp>,
    /// The VL record of the first entry.
    pub(super) vl: usize,
}

/// An ES frame in range: its index and the position of its entry.
#[derive(Debug, Clone, Copy)]
struct InRange {
    frame: usize,
    position: u64,
}

impl Entries {
    /// Those of the placement `told` of `frames`, the ES frames of a capture in file order with
    /// stamps written in `resolution`, on `schedule`, one of `table`; `None` when a number is out
    /// of range.
    pub(super) fn of(
        table: &Table,
        schedule: &Schedule,
        frames: &[Seen],
        told: &Told,
        resolution: Resolution,
    ) -> Option<Entries> {
        let laid = Laid::of(table, schedule, frames, told)?;
        let named = laid.named()?;
        let numbered = Numbered::of(&laid, &named, resolution)?;
        let mut entries = Entries {
            openings: schedule.repeats(),
            map: told.map,
            frames: numbered.frames(&named, &told.places)?,
            lost: Vec::new(),
            missing: Vec::new(),
            shared: numbered.shared(&laid.in_range)?,
        };
        for (stretch, is_marked) in without_frame(&laid, &named) {
            let count = stretch.end.checked_sub(stretch.start)?;
            let found = numbered.stretch(stretch.start, count)?;
            if is_marked {
                entries.lost.push(found);
            } else {
                entries.missing.push(found);
            }
        }
        Some(entries)
    }

    /// The VLs of `frames`, the ES frames these are the entries of, that have a frame out of range
    /// or two in range at one entry.
    ///
    /// Implements: TOR-TXCAP-152
    pub(super) fn vls_told(&self, frames: &[Seen]) -> BTreeSet<usize> {
        let of_frames = frames.iter().zip(&self.frames);
        let out = of_frames.filter(|(_, named)| named.is_some_and(|named| !named.is_in_range));
        let out = out.filter_map(|(frame, _)| frame.vl);
        out.chain(self.shared.iter().map(|entry| entry.vl))
            .collect()
    }
}

/// The frames of a placement that is told, on the schedule and in the time of the recording.
struct Laid<'a> {
    table: &'a Table,
    schedule: &'a Schedule,
    /// The ES frames, in file order.
    frames: &'a [Seen],
    /// Their places.
    places: &'a [FramePlace],
    /// Those in range, in file order, which is also that of their entries.
    in_range: Vec<InRange>,
    /// The moments of the entries.
    moments: Moments,
}

impl<'a> Laid<'a> {
    /// The `frames` with the places of `told`.
    fn of(
        table: &'a Table,
        schedule: &'a Schedule,
        frames: &'a [Seen],
        told: &'a Told,
    ) -> Option<Laid<'a>> {
        let places = told.places.iter().enumerate();
        let in_range: Vec<InRange> = places
            .filter_map(|(frame, place)| match *place {
                FramePlace::InRange(position) => Some(InRange { frame, position }),
                FramePlace::OutOfRange | FramePlace::NoVl => None,
            })
            .collect();
        let points = in_range
            .iter()
            .map(|at| point(schedule, frames.get(at.frame)?, at.position));
        let points: Vec<Point> = points.collect::<Option<_>>()?;
        Some(Laid {
            table,
            schedule,
            frames,
            places: &told.places,
            in_range,
            moments: Moments::of(told.map, points)?,
        })
    }

    /// The position of the entry of each ES frame and its distance from it; `None` for a frame of
    /// no VL.
    fn named(&self) -> Option<Vec<Option<(u64, Distance)>>> {
        let places = self.frames.iter().zip(self.places);
        places
            .map(|(frame, place)| {
                Some(match *place {
                    FramePlace::InRange(position) => Some(self.at(frame, position)?),
                    FramePlace::OutOfRange => Some(self.beside(frame)?),
                    FramePlace::NoVl => None,
                })
            })
            .collect()
    }

    /// The entry at `position` with the distance of `frame` from it.
    fn at(&self, frame: &Seen, position: u64) -> Option<(u64, Distance)> {
        let point = point(self.schedule, frame, position)?;
        Some((position, self.moments.distance(point)?))
    }

    /// The entry that `frame`, one out of range, is told by: of the last one of its VL before its
    /// stamp and the first one after it that without a frame in range, when the other has one, else
    /// the nearer, at the same distance the earlier.
    ///
    /// Implements: TOR-TXCAP-151
    fn beside(&self, frame: &Seen) -> Option<(u64, Distance)> {
        let vl = frame.vl?;
        let sent = Sent::of(self.schedule, vl, self.table.vls.get(vl)?)?;
        let last = sent.last_until(self.moments.entry_us(frame.stamp_ns)?)?;
        let at = |entry: i64| self.at(frame, sent.position(self.schedule, entry)?);
        let (before, after) = (at(last)?, at(last.checked_add(1)?)?);
        let has_frame = |(position, _): (u64, Distance)| {
            let found = self
                .in_range
                .binary_search_by_key(&position, |f| f.position);
            found.is_ok()
        };
        Some(match (has_frame(before), has_frame(after)) {
            (true, false) => after,
            (false, true) => before,
            _ if before.1.is_longer(after.1) => after,
            _ => before,
        })
    }
}

/// `frame` as a point of the clock map at the entry of `position`.
fn point(schedule: &Schedule, frame: &Seen, position: u64) -> Option<Point> {
    Some(Point {
        e_us: schedule.e_us(position)?,
        s_ns: frame.stamp_ns,
    })
}

/// The stretches of positions between those of the frames in range of `laid` that are not `named`,
/// rising, each with whether a loss is marked between the frames in range around it.
///
/// Implements: TOR-TXCAP-149
fn without_frame(laid: &Laid<'_>, named: &[Option<(u64, Distance)>]) -> Vec<(Range<u64>, bool)> {
    let is_out = |place: &FramePlace| *place == FramePlace::OutOfRange;
    let out = laid.places.iter().zip(named);
    let out = out.filter(|(place, _)| is_out(place));
    let mut out: Vec<u64> = out.filter_map(|(_, named)| Some((*named)?.0)).collect();
    out.sort_unstable();
    let mut out = out.into_iter().peekable();
    // The losses marked up to each ES frame. Those of a capture are a number of 32 bits.
    let mut sum = 0_u64;
    let losses = laid.frames.iter().map(|frame| {
        sum = sum.saturating_add(frame.losses_before);
        sum
    });
    let losses: Vec<u64> = losses.collect();
    let mut found = Vec::new();
    for (before, after) in laid.in_range.iter().zip(laid.in_range.iter().skip(1)) {
        let is_marked = losses.get(before.frame) != losses.get(after.frame);
        let mut add = |stretch: Range<u64>| {
            if !stretch.is_empty() {
                found.push((stretch, is_marked));
            }
        };
        let mut from = before.position.saturating_add(1);
        while let Some(at) = out.next_if(|&at| at < after.position) {
            add(from..at);
            // An entry named may lie before this step.
            from = from.max(at.saturating_add(1));
        }
        add(from..after.position);
    }
    found
}

/// The schedule with its periods counted for the lines of a placement that is told.
struct Numbered<'a> {
    schedule: &'a Schedule,
    moments: Moments,
    resolution: Resolution,
    /// The position that the lines begin to count from.
    zero: u64,
}

impl<'a> Numbered<'a> {
    /// The periods count so that the earliest entry `named` lies in the first of the parts that the
    /// schedule repeats.
    ///
    /// Implements: TOR-TXCAP-148
    fn of(
        laid: &Laid<'a>,
        named: &[Option<(u64, Distance)>],
        resolution: Resolution,
    ) -> Option<Numbered<'a>> {
        let first = named.iter().flatten().map(|at| at.0).min()?;
        let part = first.checked_rem(u64::try_from(laid.schedule.repeat_len()).ok()?)?;
        Some(Numbered {
            schedule: laid.schedule,
            moments: laid.moments,
            resolution,
            zero: first.checked_sub(part)?,
        })
    }

    /// The period of the entry at `position` and its index in the entries of the table.
    fn number(&self, position: u64) -> Option<(u64, u16)> {
        let position = position.checked_sub(self.zero)?;
        let entry = u16::try_from(self.schedule.entry(position)?.index).ok()?;
        Some((self.schedule.period(position)?, entry))
    }

    /// The entries of the frames, `named` with the distance of each, whose places are `places`.
    fn frames(
        &self,
        named: &[Option<(u64, Distance)>],
        places: &[FramePlace],
    ) -> Option<Vec<Option<Named>>> {
        let frames = named.iter().zip(places).map(|(named, place)| {
            let Some((position, distance)) = *named else {
                return Some(None);
            };
            let (period, entry) = self.number(position)?;
            Some(Some(Named {
                period,
                entry,
                delay_ns: distance.away_from_0_ns()?,
                is_in_range: *place != FramePlace::OutOfRange,
            }))
        });
        frames.collect()
    }

    /// The stretch of `count` that begins with the entry at `position`.
    ///
    /// Implements: TOR-TXCAP-149
    fn stretch(&self, position: u64, count: u64) -> Option<Stretch> {
        let (period, entry) = self.number(position)?;
        let ns = self.moments.stamp_ns(self.schedule.e_us(position)?)?;
        let resolution = self.resolution;
        Some(Stretch {
            period,
            entry,
            count,
            at: (ns >= 0).then_some(Stamp { ns, resolution }),
            vl: self.schedule.entry(position)?.vl,
        })
    }

    /// The entries at which two or more of `in_range` lie, each with their number.
    ///
    /// Implements: TOR-TXCAP-149
    fn shared(&self, in_range: &[InRange]) -> Option<Vec<Stretch>> {
        let at_one = in_range.chunk_by(|one, next| one.position == next.position);
        let several = at_one.filter(|frames| frames.len() > 1);
        several
            .map(|frames| {
                let count = u64::try_from(frames.len()).ok()?;
                self.stretch(frames.first()?.position, count)
            })
            .collect()
    }
}
