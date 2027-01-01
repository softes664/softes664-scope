// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! What the result file says of a capture without a placement to judge: every segment too short and
//! every pause too long (TOR-TXCAP-110, 112), or every pause in doubt (TOR-TXCAP-099).
//!
//! Two fitting placements begin on the same entry of the repeated part, and every segment lies on
//! one entry of it. So a pause of the same size in both has the same entries gone by, and one of
//! another size has not: the pauses in doubt are those of more than one size.

use super::schedule::Schedule;
use super::search::Search;
use super::segments::{Chosen, LONGEST_PAUSE_NS, Segment, long_segment_frames, pauses_between};
use super::{Board, Certain, PlacementError, Reasons, Seen};
use crate::result::codes::Code;
use crate::result::reasons::{Place, Value};

/// The pauses in doubt of a capture that several placements fit.
#[derive(Debug, Default)]
pub(super) struct Doubt {
    /// Their indices, rising; none when no placement or one alone fits.
    pub pauses: Vec<usize>,
    /// The places before the first of them.
    pub certain: Certain,
}

impl Doubt {
    /// Those of `segments` on `schedule`, of which `search` found the fitting placement `first` and
    /// one with the sizes `second`.
    ///
    /// Each pause not yet seen in doubt is searched for a placement with another size, which marks
    /// every pause it differs in: one search per pause at most.
    ///
    /// # Errors
    /// [`PlacementError::OutOfRange`], which no capture reaches.
    ///
    /// Implements: TOR-TXCAP-099, TOR-TXCAP-159
    pub(super) fn of(
        search: &mut Search<'_>,
        schedule: &Schedule,
        segments: &[Segment<'_>],
        first: &Chosen,
        second: &[u64],
    ) -> Result<Doubt, PlacementError> {
        let mut in_doubt = vec![false; first.sizes.len()];
        let mark = |in_doubt: &mut [bool], other: &[u64]| {
            for (is, (size, other)) in in_doubt.iter_mut().zip(first.sizes.iter().zip(other)) {
                *is |= size != other;
            }
        };
        mark(&mut in_doubt, second);
        for (pause, &size) in first.sizes.iter().enumerate() {
            if in_doubt.get(pause) == Some(&false)
                && let Some(other) = search.another(pause, size)?
            {
                mark(&mut in_doubt, &other);
            }
        }
        let marked = in_doubt.iter().enumerate().filter(|(_, is)| **is);
        let pauses: Vec<usize> = marked.map(|(pause, _)| pause).collect();
        // The first pause has a segment before it, and each of those before the first in doubt.
        let before = pauses.first().map_or(0, |pause| pause.saturating_add(1));
        let places = places(schedule, segments.iter().take(before), first);
        Ok(Doubt {
            pauses,
            certain: Certain {
                openings: schedule.repeats(),
                places: places.ok_or(PlacementError::OutOfRange)?,
            },
        })
    }
}

/// The period and the entry of each frame of `segments`, the first ones, under the placement
/// `chosen`.
///
/// Implements: TOR-TXCAP-139, TOR-TXCAP-159
fn places<'a>(
    schedule: &Schedule,
    segments: impl Iterator<Item = &'a Segment<'a>>,
    chosen: &Chosen,
) -> Option<Vec<(u64, usize)>> {
    let mut places = Vec::new();
    let mut next = u64::try_from(chosen.opening).ok()?;
    // The last pause of a capture has a segment after it, so there is a size for each one here.
    for (segment, &size) in segments.zip(&chosen.sizes) {
        for _ in segment.frames {
            places.push((schedule.period(next)?, schedule.entry(next)?.index));
            next = next.checked_add(1)?;
        }
        next = next.checked_add(size)?;
    }
    Some(places)
}

/// Adds to `reasons` why the frames of `board`, in the segments `cut`, have no placement to judge
/// on a schedule of `entries` TX entries a period: the segments too short or none long enough and
/// the pauses too long, or if there is none, the pauses of `doubt`.
///
/// Implements: TOR-TXCAP-099, TOR-TXCAP-110, TOR-TXCAP-112, TOR-TXCAP-158
pub(super) fn unjudged(
    cut: &[&[Seen]],
    entries: usize,
    doubt: &Doubt,
    board: &Board<'_>,
    reasons: &mut Reasons,
) {
    // A frame of the board is always found: its index comes from the same frames.
    let record = |index: usize| board.frames.get(index).map_or(0, |f| f.record.number);
    let pauses = pauses_between(cut);
    let firsts = std::iter::once(0).chain(pauses.iter().map(|pause| pause.after));
    for (segment, first) in cut.iter().zip(firsts) {
        if segment.len() < entries {
            let values = [Value::count(segment.len()), Value::count(entries)];
            reasons.add(Code::Time007, Place::Frame(record(first)), &values);
        }
    }
    let longest = cut.iter().map(|segment| segment.len()).max();
    let (longest, needed) = (longest.unwrap_or_default(), long_segment_frames(entries));
    if longest < needed {
        let values = [Value::count(longest), Value::count(needed)];
        reasons.add(Code::Time008, Place::Run, &values);
    }
    for pause in pauses.iter().filter(|p| p.step_ns > LONGEST_PAUSE_NS) {
        let values = [record(pause.before).into(), pause.step_ns.into()];
        reasons.add(Code::Time009, Place::Frame(record(pause.after)), &values);
    }
    for pause in doubt.pauses.iter().filter_map(|&i| pauses.get(i)) {
        let values = [record(pause.before).into()];
        reasons.add(Code::Time010, Place::Frame(record(pause.after)), &values);
    }
}
