// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The segments of a capture, the ES frames between two pauses, and these pauses
//! (TOR-TXCAP-093): whether they can be judged (TOR-TXCAP-110, 112), and where in the schedule a
//! segment fits.

use super::schedule::Schedule;
use super::{Pause, PlacementError, Seen};

/// The longest step of the stamps over a pause, one hour (TOR-TXCAP-112).
pub(super) const LONGEST_PAUSE_NS: i64 = 3_600_000_000_000;

/// The segments of `frames`: a pause lies before each frame, except the first, with losses before
/// it.
///
/// Implements: TOR-TXCAP-093
pub(super) fn segments(frames: &[Seen]) -> Vec<&[Seen]> {
    let together = |_: &Seen, next: &Seen| next.losses_before == 0;
    frames.chunk_by(together).collect()
}

/// The pauses between `segments`, in file order, their sizes not known.
///
/// Implements: TOR-TXCAP-010, TOR-TXCAP-093
pub(super) fn pauses_between(segments: &[&[Seen]]) -> Vec<Pause> {
    let mut frames = 0_usize;
    let pause = |(before, after): (&&[Seen], &&[Seen])| {
        // The frames of a capture: never saturates.
        frames = frames.saturating_add(before.len());
        // A segment has a frame, so no pause is left out.
        let (last, first) = (before.last()?, after.first()?);
        Some(Pause {
            before: frames.checked_sub(1)?,
            after: frames,
            losses: first.losses_before,
            // Two stamps from 0 to below 2^63 ns (TOR-TXCAP-106): never saturates.
            step_ns: first.stamp_ns.saturating_sub(last.stamp_ns),
            size: None,
        })
    };
    let later = segments.iter().skip(1);
    segments.iter().zip(later).filter_map(pause).collect()
}

/// The step of the stamps over the pause between two segments, ns; `None` when it is out of range.
pub(super) fn step_ns(before: &[Seen], after: &[Seen]) -> Option<i64> {
    after.first()?.stamp_ns.checked_sub(before.last()?.stamp_ns)
}

/// The least number of ES frames of a long segment: two periods of `entries` TX entries and one
/// more.
///
/// Implements: TOR-TXCAP-110, TOR-TXCAP-114
pub(super) fn long_segment_frames(entries: usize) -> usize {
    // Entries of a table: never saturates.
    entries.saturating_mul(2).saturating_add(1)
}

/// Checks that every one of `segments` has a frame for each of the `entries` TX entries of a
/// period, and one of them two periods of frames and one more.
///
/// Implements: TOR-TXCAP-110
pub(super) fn long_enough(segments: &[&[Seen]], entries: usize) -> Result<(), PlacementError> {
    let lengths = || segments.iter().map(|segment| segment.len());
    if let Some((segment, frames)) = (1..).zip(lengths()).find(|&(_, length)| length < entries) {
        return Err(PlacementError::SegmentTooShort {
            segment,
            frames,
            needed: entries,
        });
    }
    let needed = long_segment_frames(entries);
    let longest = lengths().max().unwrap_or_default();
    if longest < needed {
        return Err(PlacementError::NoLongSegment { longest, needed });
    }
    Ok(())
}

/// Checks that no pause between two of `segments` is longer than an hour.
///
/// Implements: TOR-TXCAP-112
pub(super) fn pauses_in_range(segments: &[&[Seen]]) -> Result<(), PlacementError> {
    for (pause, (before, after)) in (1..).zip(segments.iter().zip(segments.iter().skip(1))) {
        let step_ns = step_ns(before, after).ok_or(PlacementError::OutOfRange)?;
        if step_ns > LONGEST_PAUSE_NS {
            return Err(PlacementError::PauseTooLong { pause, step_ns });
        }
    }
    Ok(())
}

/// A segment and where it fits in the schedule.
#[derive(Debug, Clone)]
pub(super) struct Segment<'a> {
    /// Its frames, one at least.
    pub frames: &'a [Seen],
    /// Per position of the repeated part the frames on an entry of another VL ([`mismatches`]).
    pub mismatches: Vec<usize>,
    /// The step of the stamps over the pause before it, ns; 0 for the first segment.
    pub step_ns: i64,
}

/// A placement as the search for it gives it: what every position follows from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Chosen {
    /// The position of the first frame in the first period.
    pub opening: usize,
    /// Per pause the number of entries that went by in it.
    pub sizes: Vec<u64>,
}

impl<'a> Segment<'a> {
    /// The segments `cut` in `schedule`; `None` when a step is out of range.
    pub(super) fn all(cut: &[&'a [Seen]], schedule: &Schedule) -> Option<Vec<Segment<'a>>> {
        let mut segments = Vec::with_capacity(cut.len());
        let mut before: Option<&[Seen]> = None;
        for &frames in cut {
            segments.push(Segment {
                frames,
                mismatches: mismatches(frames, schedule),
                step_ns: match before {
                    Some(before) => step_ns(before, frames)?,
                    None => 0,
                },
            });
            before = Some(frames);
        }
        Some(segments)
    }

    /// The position of its last frame when the first lies on `position`.
    pub(super) fn last(&self, position: u64) -> Option<u64> {
        let frames = u64::try_from(self.frames.len()).ok()?;
        position.checked_add(frames.checked_sub(1)?)
    }

    /// The position in the repeated part at which every frame lies on an entry of its VL; `None`
    /// when there is none.
    pub(super) fn residue(&self) -> Option<usize> {
        self.mismatches.iter().position(|&count| count == 0)
    }
}

/// Per position of the repeated part of `schedule` the number of frames of `segment` that lie on an
/// entry of another VL when its first frame lies there.
///
/// For a segment of at least a period of frames the number is 0 at no more than one position: with
/// two, the VLs of the schedule would repeat sooner than its repeated part does.
fn mismatches(segment: &[Seen], schedule: &Schedule) -> Vec<usize> {
    #[cfg(test)]
    super::counts::makes_mismatches();
    let len = schedule.repeat_len();
    let mut counts = vec![segment.len(); len];
    // `from` is the distance of the frame from the first one, counted within the repeated part.
    for (frame, from) in segment.iter().zip((0..len).cycle()) {
        let Some(vl) = frame.vl else { continue };
        for &entry in schedule.residues(vl) {
            let first = match entry.checked_sub(from) {
                Some(first) => first,
                // Below twice the entries of a table, and `from` is below `len`: never saturates.
                None => entry.saturating_add(len).saturating_sub(from),
            };
            if let Some(count) = counts.get_mut(first) {
                // A frame counts once at most at each position: never saturates.
                *count = count.saturating_sub(1);
            }
        }
    }
    counts
}
