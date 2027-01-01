// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The values of a comparison for the run record, in the order of their lines (TOR-TXCAP-126), and
//! the length of a gap (133).

use super::frames::{CommonTime, Side};
use super::gaps::Gap;
use super::judge::VlPairs;
use crate::host::Interval;
use crate::out::Value;

/// The values of the comparison of `sides`, A first, over the time `common`: `excused` holds for
/// each gap of either the judged frames of the other it excuses, `vls` the pairs of each VL.
///
/// Implements: TOR-TXCAP-126
pub(super) fn values(
    common: &CommonTime,
    sides: [&Side<'_, '_>; 2],
    excused: [&[usize]; 2],
    vls: &[VlPairs],
) -> Vec<Value> {
    let setups = sides.iter().map(|side| Value::SetupOf {
        net: side.net,
        fields: side.capture.setup.fields.to_owned(),
    });
    let files = sides.iter().map(|side| file(side));
    let time = Value::CommonTime {
        length_ns: common.to_ns.saturating_sub(common.from_ns),
    };
    let gaps = sides.iter().zip(excused).flat_map(|(side, excused)| {
        let gaps = side.gaps.iter().zip(excused);
        gaps.map(|(gap, no_copy)| Value::Gap {
            net: side.net,
            before: gap.before.map(|g| g.record),
            after: gap.after.map(|h| h.record),
            losses: gap.losses,
            length_ns: length_ns(gap, common),
            no_copy: *no_copy,
        })
    });
    let copies = vls.iter().map(|vl| Value::Copies {
        vl_id: vl.vl_id,
        pairs: vl.count,
        skew_ns: vl.skew.map(|skew| (skew.least_ns, skew.most_ns)),
    });
    let of_files = setups.chain(files).chain([time]);
    of_files.chain(gaps).chain(copies).collect()
}

/// What the capture of `side` holds.
fn file(side: &Side<'_, '_>) -> Value {
    Value::File {
        net: side.net,
        skipped: side.skipped,
        frames: side.frames.len(),
        judged: side.frames.iter().filter(|frame| frame.judged).count(),
        readings: side.capture.readings.len(),
        losses: side.capture.losses,
        damaged: side.capture.damaged,
    }
}

/// For each of `gaps` gaps of the other capture the number of judged frames of `own` it excuses:
/// those without a copy in `copies` for which `beside` names it.
///
/// Implements: TOR-TXCAP-126, TOR-TXCAP-132
pub(super) fn excused(
    own: &Side<'_, '_>,
    copies: &[Option<usize>],
    beside: &[Option<usize>],
    gaps: usize,
) -> Vec<usize> {
    let mut excused = vec![0_usize; gaps];
    let frames = own.frames.iter().zip(copies).zip(beside);
    let alone = frames.filter(|((frame, copy), _)| frame.judged && copy.is_none());
    for gap in alone.filter_map(|(_, gap)| *gap) {
        if let Some(count) = excused.get_mut(gap) {
            *count = count.saturating_add(1);
        }
    }
    excused
}

/// The length of `gap` in host time, ns: from the middle of the host times of the frame before it
/// to that of the frame behind it, an end of `common` in place of a missing one; 0 when they lie
/// the other way round.
///
/// Implements: TOR-TXCAP-133
pub(super) fn length_ns(gap: &Gap, common: &CommonTime) -> i128 {
    let point = |ns| Interval {
        low_ns: ns,
        high_ns: ns,
    };
    let from = gap.before.map_or(point(common.from_ns), |g| g.interval);
    let to = gap.after.map_or(point(common.to_ns), |h| h.interval);
    let twice = to.twice_middle_ns().saturating_sub(from.twice_middle_ns());
    twice.max(0).wrapping_div(2)
}
