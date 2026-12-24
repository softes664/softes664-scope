// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! [`Run::build`]: parses the channels, matches and fits them, and collects the warnings.

use super::parts::divide;
use super::schedule::{
    Plan, mark_outside, pair_twins, place, slot_frame_warnings, templates_and_limit,
};
use super::skew::{Copies, CopySkew};
use super::work::Work;
use super::{Channel, Meta, RawChannel, Run, Table, Warning, WarningKind, speed_of};
use super::{checks, ends, skew, sn};
use crate::wire;

/// Puts the stamps of all channels on interface 0's clock when the offset of every port clock is
/// known. Otherwise no stamp changes and every [`RawChannel::clock`] is cleared, so that a channel
/// has one exactly when the run is on one time base.
fn one_time_base(raw: &mut [RawChannel]) {
    let known = raw.iter().all(|r| r.clock.is_some());
    for r in raw {
        r.clock = r.clock.filter(|_| known);
        if let Some(clock) = r.clock {
            r.move_to_common_clock(clock);
        }
    }
}

/// What [`match_channels`] finds besides the slots.
struct Matching {
    /// The reference channel.
    ref_c: usize,
    /// [`Run::periods_used`].
    periods_used: bool,
    copy_skew: CopySkew,
    copies: Copies,
}

/// Divides the channels at the restarts of the End System, pairs the copies of both networks and
/// matches the frames to the slots of `table`; without a table there are no slots and no phase to
/// find.
fn match_channels(
    work: &mut [Work],
    meta: &Meta,
    table: Option<&Table>,
    warnings: &mut Vec<Warning>,
) -> Matching {
    let (templates, limit) = templates_and_limit(work, meta, table, warnings);
    let division = divide(work, &templates);
    let (copy_skew, copies) = skew::measure(work, table);
    skew::match_stray_copies(work, &copies, &templates, limit);
    // a known number of periods is that of one run of the End System
    let periods = meta.periods.filter(|_| division.parts == 1);
    let plan = Plan {
        templates: &templates,
        periods,
        limit,
        division: &division,
    };
    Matching {
        ref_c: table.map_or(0, |_| place(work, &plan)),
        // without slots (`limit` 0) no period count is too large
        periods_used: periods.is_some_and(|p| p <= limit || limit == 0),
        copy_skew,
        copies,
    }
}

/// The warnings about the whole run that come first: implausible limits of `meta` (dropped from it)
/// and an unknown `speed`.
fn first_warnings(meta: &mut Meta, speed: Option<u32>) -> Vec<Warning> {
    let mut warnings = Vec::new();
    if meta.drop_implausible_limits() {
        warnings.push(Warning::run(WarningKind::LimitsImplausible));
    }
    if wire::wire_ns(0, speed).is_none() {
        warnings.push(Warning::run(WarningKind::SpeedUnknown));
    }
    warnings
}

impl Run {
    /// Parses the frames, matches them to the slots of the table and fits the clocks.
    #[must_use]
    pub fn build(meta: Meta, table: Option<Table>, raw: Vec<RawChannel>) -> Self {
        let mut meta = meta;
        let speed = speed_of(table.as_ref(), &meta);
        let mut warnings = first_warnings(&mut meta, speed);
        let mac = table.as_ref().map(|t| t.mac_const);
        let mut raw = raw;
        one_time_base(&mut raw);
        let dropped: u64 = raw
            .iter_mut()
            .map(RawChannel::drop_implausible_stamps)
            .sum();
        if dropped > 0 {
            warnings.push(Warning::run(WarningKind::StampsDropped { n: dropped }));
        }
        // no time base without a frame: no slots are invented, one red run-wide warning (first)
        if raw.iter().all(|r| r.stamps.is_empty()) {
            warnings.insert(
                0,
                Warning::run(WarningKind::NoFrames {
                    periods: meta.periods,
                }),
            );
        }
        let mut work: Vec<Work> = raw
            .into_iter()
            .map(|r| Work::parse(r, mac, speed, table.as_ref()))
            .collect();
        work.sort_by_key(|w| w.net); // stable: A first
        let Matching {
            ref_c,
            periods_used,
            copy_skew,
            copies,
        } = match_channels(&mut work, &meta, table.as_ref(), &mut warnings);

        // time origin: the reference channel's first slot, else the first frame
        let from_slot = work.get(ref_c).and_then(Work::run_start_abs);
        let origin_channel = from_slot.is_some().then_some(ref_c);
        let origin = from_slot
            .or_else(|| work.iter().find_map(|w| w.frames.first().map(|f| f.t_ns)))
            .unwrap_or(0);

        let one_clock = work.iter().all(|w| w.clock.is_some());
        let stretches: Vec<_> = work.iter().map(Work::stretches).collect();
        let mut channels: Vec<Channel> = Vec::with_capacity(work.len());
        let mut per_channel: Vec<Vec<Warning>> = Vec::new();
        let mut from_iface: Option<Warning> = None;
        for (c, w) in work.into_iter().enumerate() {
            let (ch, ws, fi) = w.finish(c, origin, table.is_some());
            from_iface = from_iface.or(fi);
            channels.push(ch);
            per_channel.push(ws);
        }
        warnings.extend(from_iface);

        let copy_missing = pair_twins(&mut channels, ref_c, &stretches, table.as_ref());
        ends::set_spans(&mut channels);
        if !periods_used {
            let ws = &mut per_channel;
            ends::leave_out(&mut channels, ws, &stretches, table.as_ref(), one_clock);
        }
        mark_outside(
            &mut channels,
            &copy_missing,
            table.as_ref(),
            periods_used,
            &stretches,
        );
        slot_frame_warnings(
            &channels,
            table.as_ref(),
            &copy_missing,
            per_channel,
            &mut warnings,
        );
        // the SN warnings first: a `CopySnDiffers` goes on a copy without one
        let sn_warnings = sn::warnings(&channels);
        let sn_warned = sn_warnings.iter().filter_map(|w| w.channel.zip(w.frame));
        warnings.extend(skew::warnings(&copies, &channels, &sn_warned.collect()));
        warnings.extend(sn_warnings);
        warnings.extend(checks::warnings(&channels, table.as_ref()));
        let fixed = warnings
            .iter()
            .take_while(|w| w.net.is_none() || w.kind == WarningKind::NetworkFromInterface)
            .count();
        warnings[fixed..].sort_by_key(|w| w.t_ns);

        Self {
            meta,
            table,
            channels,
            warnings,
            stats: None,
            table_file: None,
            origin_channel,
            copy_skew,
            periods_used,
        }
    }
}
