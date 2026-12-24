// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The steps of [`Run::build`] across channels: the reference channel, phasing, the slots of
//! dead and short channels, A/B twins and the slot and frame warnings.
//!
//! [`Run::build`]: super::Run::build

use std::collections::HashMap;
use std::ops::Range;

use super::ends::still_to_come;
use super::parts::{Division, Stretch, Stretches};
use super::work::{Part, Periods, SnIndex, Work};
use super::{Channel, Frame, FrameKind, Meta, Slot, Warning, WarningKind, idx16, idx32};
use crate::fit::{self, Line, Matched, Seed, TemplateEntry, f};
use crate::jitter::allowed_jitter_ns;
use crate::table::{Table, VlDef};

/// The slot template of each channel and the periods the run may be given slots for (a memory
/// bound, not the frames' span: a board that stopped early keeps its expected period count);
/// `PeriodsDropped` when the expected period count is more than that.
pub(super) fn templates_and_limit(
    work: &[Work],
    meta: &Meta,
    table: Option<&Table>,
    warnings: &mut Vec<Warning>,
) -> (Vec<Vec<TemplateEntry>>, u32) {
    let templates: Vec<Vec<TemplateEntry>> = work
        .iter()
        .map(|w| table.map_or_else(Vec::new, |t| w.template(meta, t)))
        .collect();
    let per_channel: Vec<(usize, usize)> = work
        .iter()
        .zip(&templates)
        .map(|(w, t)| (w.frames.len(), t.len()))
        .collect();
    let limit = fit::period_limit(&per_channel);
    if let Some(periods) = meta.periods
        && limit > 0
        && periods > limit
    {
        warnings.push(Warning::run(WarningKind::PeriodsDropped { periods, limit }));
    }
    (templates, limit)
}

/// What every part of the run is matched by.
pub(super) struct Plan<'a> {
    /// The slot template of each channel.
    pub(super) templates: &'a [Vec<TemplateEntry>],
    /// The expected number of periods, when it is known and used.
    pub(super) periods: Option<u32>,
    /// The run's [`fit::period_limit`].
    pub(super) limit: u32,
    /// The parts of the channels.
    pub(super) division: &'a Division,
}

/// Matches every part of the channels `work` to its slots and numbers their periods; returns the
/// reference channel.
pub(super) fn place(work: &mut [Work], plan: &Plan) -> usize {
    let ref_c = choose_reference(work, plan);
    let together: Vec<bool> = (0..work.len())
        .map(|c| {
            let pair = (ref_c, c);
            c == ref_c || plan.division.together(work, plan.templates, pair)
        })
        .collect();
    let scheduled: Vec<bool> = work.iter().map(Work::has_scheduled_frame).collect();
    let (parts, mut first_period) = (plan.division.parts, 0);
    for p in 0..parts {
        let step = Step {
            plan,
            ref_c,
            scheduled: &scheduled,
            p,
            goes_on: p + 1 < parts,
            // the parts share the room for slots
            periods: Periods {
                known: plan.periods,
                limit: plan.limit.saturating_sub(first_period),
            },
        };
        let phased = step.phase_others(work, &together);
        step.move_start_back(work, &phased);
        step.extend_to_reference(work, &phased);
        if step.goes_on {
            step.end_part(work, &phased);
        }
        step.schedule_dead(work);
        let of_part = work.iter_mut().filter_map(|w| w.parts[p].as_mut());
        first_period = of_part.fold(first_period, |next, part| {
            part.first_period = first_period;
            next.max(part.next_period())
        });
    }
    ref_c
}

/// Fits channels anchored, A first, until one has a schedule, part after part; returns that
/// reference channel, the same for all parts (0 when none has).
///
/// The stamps of two ports never order the channels: without the offsets of the port clocks
/// ([`RawChannel::clock`]) they are not comparable, and with them the rule stays the same. The
/// reference channel is A when it has a schedule, else the next one that has; it is anchored,
/// the channels of the other network are phased by SN identity with it. A schedule: at least 2
/// frames matched anchored, and the anchor's phase unique (no other candidate slot matched as
/// many first-period frames) or at least one period's worth of slots matched within one period
/// (a full period pins the phase even where the table repeats inside the period; matches added
/// up over several periods do not). A few
/// frames of a near-dead link fit many phases; taking one would phase a healthy other channel
/// wrongly.
///
/// [`RawChannel::clock`]: super::RawChannel::clock
fn choose_reference(work: &mut [Work], plan: &Plan) -> usize {
    let templates = plan.templates;
    let periods = Periods {
        known: plan.periods,
        limit: plan.limit,
    };
    let channels = 0..work.len();
    let mut tried = (0..plan.division.parts).flat_map(|p| channels.clone().map(move |c| (p, c)));
    let tells = tried.find(|&(p, c)| {
        work[c].fit(p, &templates[c], periods, &Seed::Anchor);
        let full = templates[c].len().max(2);
        let tells = work[c]
            .matched(p)
            .is_some_and(|m| m.matched >= 2 && (m.anchor_unique || most_in_one_period(m) >= full));
        // each fit has the room of the whole run: one at a time; the parts are fitted again
        if !tells && let Some(part) = &mut work[c].parts[p] {
            part.matched = None;
        }
        tells
    });
    tells.map_or(0, |(_, c)| c)
}

/// Most frames matched within one period of the run (a period from the run start: period 0
/// from the start, then each `PERIOD_NS` after it), not over all periods: a few frames a period
/// add up to a period's worth over a long capture without pinning the phase.
fn most_in_one_period(m: &Matched) -> usize {
    let Some(start) = m.slots.first().map(|s| s.e_ns) else {
        return 0;
    };
    let mut per: HashMap<i64, usize> = HashMap::new();
    for &s in m.slot_of.iter().flatten() {
        let k = (m.slots[s as usize].e_ns - start).div_euclid(fit::PERIOD_NS);
        *per.entry(k).or_default() += 1;
    }
    per.into_values().max().unwrap_or(0)
}

/// The steps that match one part of the channels.
struct Step<'a> {
    plan: &'a Plan<'a>,
    /// The reference channel.
    ref_c: usize,
    /// Whether each channel has a data frame of a VL with slots ([`Work::has_scheduled_frame`]).
    scheduled: &'a [bool],
    /// The part.
    p: usize,
    /// Another part follows.
    goes_on: bool,
    /// How many periods the part is given slots for.
    periods: Periods,
}

impl Step<'_> {
    /// The template of channel `c`, in the order of the table.
    fn sorted(&self, c: usize) -> Vec<TemplateEntry> {
        let mut template = self.plan.templates[c].clone();
        template.sort_by_key(|e| (e.e_ns, e.entry));
        template
    }

    fn fit(&self, work: &mut [Work], c: usize, seed: &Seed) {
        work[c].fit(self.p, &self.plan.templates[c], self.periods, seed);
    }

    /// The fit of the reference channel, when it has one.
    fn reference<'w>(&self, work: &'w [Work]) -> Option<&'w Matched> {
        work.get(self.ref_c)?.matched(self.p)
    }

    /// Fits the channels other than the reference channel: anchored on its network, phased by SN
    /// identity with it on the other network; returns the phased channels. A part of the other
    /// network without one of the reference channel that belongs to it (`together`: whether the
    /// parts of each channel do) is anchored and ambiguous, and so is a part of the reference
    /// channel without one of any channel of the other network that sends at all.
    fn phase_others(&self, work: &mut [Work], together: &[bool]) -> Vec<usize> {
        let (p, ref_c) = (self.p, self.ref_c);
        // a fit of [`choose_reference`] had the room of the whole run, not what the parts before
        // left of it
        let roomier = self.periods.limit < self.plan.limit;
        if (roomier || self.reference(work).is_none()) && ref_c < work.len() {
            self.fit(work, ref_c, &Seed::Anchor);
        }
        let mut ref_index: Option<SnIndex> = None;
        let (mut phased, mut compared, mut alone) = (Vec::new(), false, false);
        for c in (0..work.len()).filter(|&c| c != ref_c) {
            if work[c].net == work[ref_c].net {
                self.fit(work, c, &Seed::Anchor);
                continue;
            }
            let sends = work[c].sends_in(p);
            let partner = together[c] && work[ref_c].sends_in(p);
            compared |= sends && partner;
            alone |= !(sends && partner) && self.scheduled[c];
            if sends && !partner {
                self.fit(work, c, &Seed::Anchor);
                if let Some(part) = &mut work[c].parts[p] {
                    part.ambiguous = true;
                }
                continue;
            }
            let known = ref_index
                .get_or_insert_with(|| work[ref_c].sn_index(p, &self.plan.templates[ref_c]));
            phased.push(c);
            let seed = Seed::Pairs {
                pairs: work[c].pairs(p, known, &self.plan.templates[c]),
                start: self.reference(work).and_then(|m| m.start),
            };
            self.fit(work, c, &seed);
        }
        if alone
            && !compared
            && work[ref_c].sends_in(p)
            && let Some(part) = &mut work[ref_c].parts[p]
        {
            part.ambiguous = true;
        }
        phased
    }

    /// A phased channel whose capture started first: the run starts back at the earliest schedule
    /// position its frames reach (by its line, not by comparing stamps); the reference channel and
    /// the phased channels are fitted again from their lines moved back.
    fn move_start_back(&self, work: &mut [Work], phased: &[usize]) {
        let p = self.p;
        let start = self.reference(work).and_then(|m| m.start);
        let earliest = phased
            .iter()
            .filter(|&&c| !work[c].ambiguous(p))
            .filter_map(|&c| {
                let m = work[c].matched(p).filter(|m| m.matched >= 2)?;
                m.earliest
            })
            .min();
        let (Some((s_e, s_entry)), Some((period, e_ns, entry))) = (start, earliest) else {
            return;
        };
        if (period, e_ns, entry) >= (0, s_e, s_entry) {
            return;
        }
        let back = u32::try_from(-period).unwrap_or(0);
        for c in std::iter::once(self.ref_c).chain(phased.iter().copied()) {
            if c != self.ref_c && work[c].ambiguous(p) {
                continue;
            }
            let Some(line) = work[c].matched(p).map(|m| m.walked) else {
                continue;
            };
            // the same line with period 0 moved `back` periods earlier
            let line = Line {
                a: line.a - line.b * f(i64::from(back) * fit::PERIOD_NS),
                b: line.b,
            };
            let start = Some((e_ns, entry));
            self.fit(work, c, &Seed::Line { line, start });
        }
    }

    /// Without a usable expected period count, a channel's slots end at its own last matched
    /// period; a channel phased against the reference channel (`phased`: the other network, on the
    /// reference channel's run) that ends early gets slots up to the reference channel's last
    /// period, so each frame there has the slot of its copy here: one this channel lost before its
    /// last frame, or one beyond it ([`mark_outside`]). Its own slots are a prefix of the longer
    /// schedule, so its frames keep their slots. A channel on the reference channel's own network
    /// is anchored on its own clock (its period 0 is its own first period), so it is never
    /// extended.
    fn extend_to_reference(&self, work: &mut [Work], phased: &[usize]) {
        if self.known_periods().is_some() {
            return;
        }
        let Some(m) = self.reference(work).filter(|m| m.matched >= 2) else {
            return;
        };
        let (start, Some(last)) = (m.start, m.slots.last().map(|s| s.period)) else {
            return;
        };
        for &c in phased {
            self.extend(work, c, start, last);
        }
    }

    /// Gives channel `c` slots up to the end of period `last`, when it has fewer and its run starts
    /// at `start`.
    fn extend(&self, work: &mut [Work], c: usize, start: Option<(i64, u16)>, last: u32) {
        let Some(part) = work[c].parts[self.p].as_mut().filter(|p| !p.ambiguous) else {
            return;
        };
        let Some(m) = part.matched.as_mut().filter(|m| m.start == start) else {
            return;
        };
        if m.slots.last().is_none_or(|s| s.period >= last) {
            return;
        }
        let slots = fit::schedule(&self.sorted(c), start, last + 1, false);
        debug_assert!(slots.starts_with(&m.slots));
        m.slots = slots;
    }

    /// The expected number of periods when it can be used.
    fn known_periods(&self) -> Option<u32> {
        let Periods { known, limit } = self.periods;
        known.filter(|&p| p <= limit)
    }

    /// Ends the slots of a part that another one follows: the End System stopped, so it has none
    /// after the last one with a frame. The reference channel and those phased against it end
    /// together, at the last such slot of any of them, any other channel by itself.
    fn end_part(&self, work: &mut [Work], phased: &[usize]) {
        let p = self.p;
        let last = |w: &Work| {
            let m = w.matched(p)?;
            let last = m.slot_of.iter().flatten().max()?;
            let s = m.slots[*last as usize];
            Some((s.e_ns, s.entry, s.period))
        };
        let start = self.reference(work).and_then(|m| m.start);
        let with_reference = |w: &Work, c: usize| {
            let phased = phased.contains(&c) && !w.ambiguous(p);
            (c == self.ref_c || phased) && w.matched(p).is_some_and(|m| m.start == start)
        };
        let shared: Vec<bool> = (0..work.len())
            .map(|c| with_reference(&work[c], c))
            .collect();
        let ends = work.iter().zip(&shared).filter(|(_, shared)| **shared);
        let end = ends.filter_map(|(w, _)| last(w)).max();
        for c in 0..work.len() {
            let end = if shared[c] { end } else { last(&work[c]) };
            if let Some((_, _, period)) = end.filter(|_| shared[c]) {
                self.extend(work, c, start, period);
            }
            if let Some(m) = work[c].parts[p].as_mut().and_then(|p| p.matched.as_mut()) {
                m.slots
                    .retain(|s| end.is_some_and(|end| (s.e_ns, s.entry, s.period) <= end));
            }
        }
    }

    /// A channel with a schedule but no frame of it (a dead link) beside a reference channel with a
    /// fit: the run's slots of its template, all empty, on the reference channel's line (it has no
    /// clock of its own), so its slots show as missing (`CopyMissing` where the paired reference
    /// channel has the copy, as a link that dies mid-run) instead of no slots at all.
    fn schedule_dead(&self, work: &mut [Work]) {
        let Some(m) = self.reference(work).filter(|m| m.matched >= 2) else {
            return;
        };
        // the reference channel's period count: as expected, else up to its last matched period
        let known = self.known_periods();
        let Some(last) = m.slots.last().copied() else {
            return;
        };
        let periods = known.unwrap_or(last.period + 1);
        let (line, start, zeros) = (m.line, m.start, m.zeros.clone());
        let y_ref = work[self.ref_c].parts[self.p]
            .as_ref()
            .map(|part| part.y_ref);
        for c in (0..work.len()).filter(|&c| c != self.ref_c) {
            if self.plan.templates[c].is_empty() || self.scheduled[c] {
                continue;
            }
            let mut slots = fit::schedule(&self.sorted(c), start, periods, known.is_some());
            slots.retain(|s| !self.goes_on || (s.e_ns, s.entry) <= (last.e_ns, last.entry));
            let part = work[c].parts[self.p].get_or_insert_with(|| Part::new(0..0, &[]));
            part.y_ref = y_ref.unwrap_or(0);
            part.matched = Some(Matched {
                slots,
                zeros: zeros.clone(),
                start,
                ..Matched::empty(line, part.frames.len())
            });
        }
    }
}

/// `(channel, VL row, slot)` of an empty slot -> the frame `(channel, frame)` on the other
/// network that fills the same schedule position.
type CopyMissing = HashMap<(usize, u16, u32), (usize, u32)>;

/// A/B twins by schedule position between the reference channel `ref_c` (the one the other
/// network was phased with) and one channel of the other network (each with a part that is not
/// ambiguous, a table): the first one with a frame in a slot, else the first one with slots (a dead
/// link), else the first one. The periods of a part that is ambiguous on either channel give none:
/// its slots there need not be those of the same frames.
/// A frame's `twin` always indexes that one channel ([`Channel::twins`]); further channels of
/// the other network get no twins and no `CopyMissing`. Returns the slots whose copy is
/// missing.
pub(super) fn pair_twins(
    channels: &mut [Channel],
    ref_c: usize,
    stretches: &Stretches,
    table: Option<&Table>,
) -> CopyMissing {
    let mut copy_missing = CopyMissing::new();
    let compared = |c: usize| stretches[c].iter().flatten().any(|part| !part.ambiguous);
    if table.is_none() || ref_c >= channels.len() || !compared(ref_c) {
        return copy_missing;
    }
    let candidates: Vec<usize> = (0..channels.len())
        .filter(|&c| c != ref_c && channels[c].net != channels[ref_c].net && compared(c))
        .collect();
    let filled = |c: &usize| channels[*c].frames.iter().any(|f| f.slot.is_some());
    let slotted = |c: &usize| channels[*c].vls.iter().any(|r| !r.slots.is_empty());
    let Some(c) = (candidates.iter().copied().find(filled))
        .or_else(|| candidates.iter().copied().find(slotted))
        .or_else(|| candidates.first().copied())
    else {
        return copy_missing;
    };
    let (r, o) = if ref_c < c {
        let (head, tail) = channels.split_at_mut(c);
        (&mut head[ref_c], &mut tail[0])
    } else {
        let (head, tail) = channels.split_at_mut(ref_c);
        (&mut tail[0], &mut head[c])
    };
    r.twins = Some(c);
    o.twins = Some(ref_c);
    let ambiguous = [ref_c, c].map(|c| ambiguous_periods(&stretches[c]));
    let compared = |period: u32| !ambiguous.iter().any(|of| in_ranges(of, period));
    twins(r, o, table, compared, |side, row, s, other| {
        let (here, there) = if side == 0 { (ref_c, c) } else { (c, ref_c) };
        copy_missing.insert((here, row, s), (there, other));
    });
    copy_missing
}

/// The periods of the ambiguous parts among `parts`, in order.
pub(super) fn ambiguous_periods(parts: &[Option<Stretch>]) -> Vec<Range<u32>> {
    let ambiguous = parts.iter().flatten().filter(|part| part.ambiguous);
    ambiguous.map(|part| part.periods.clone()).collect()
}

/// Whether `period` lies in one of `ranges`, which are in order and do not overlap.
pub(super) fn in_ranges(ranges: &[Range<u32>], period: u32) -> bool {
    let k = ranges.partition_point(|r| r.end <= period);
    ranges.get(k).is_some_and(|r| r.contains(&period))
}

/// Flags the empty slots outside the channel's traffic ([`Slot::outside`]). A known period count
/// (`known`) keeps every slot. Without one, the slots run to the reference channel's last period or
/// the capture's end, and an empty slot is inside only when its time lies in the channel's traffic
/// window of its part ([`traffic_window`]). An empty slot whose schedule
/// position is filled on the twinned channel (`copy_missing`) is inside unless that frame's copy
/// would lie beyond an end of this channel ([`Ends::no_copy`] of the twinned one). Any other one is
/// outside too when its frame could still have come ([`still_to_come`]). The slots left out so go
/// to [`Ends::slots`]. Without a `table` there are no slots.
///
/// [`Slot::outside`]: super::Slot::outside
/// [`Ends::no_copy`]: super::Ends::no_copy
/// [`Ends::slots`]: super::Ends::slots
pub(super) fn mark_outside(
    channels: &mut [Channel],
    copy_missing: &CopyMissing,
    table: Option<&Table>,
    known: bool,
    stretches: &Stretches,
) {
    let Some(table) = table.filter(|_| !known) else {
        return;
    };
    for c in 0..channels.len() {
        let mut left_out: Vec<(u16, u32)> = copy_missing
            .iter()
            .filter(|&(&(here, ..), &(there, f))| {
                let no_copy = &channels[there].ends.no_copy;
                here == c && no_copy.binary_search_by_key(&f, |n| n.0).is_ok()
            })
            .map(|(&(_, row, k), _)| (row, k))
            .collect();
        left_out.sort_unstable();
        let to_come = still_to_come(channels, c, table, stretches);
        let ch = &mut channels[c];
        let parts = stretches[c].iter().flatten();
        let windows = parts.map(|part| {
            let window = traffic_window(&ch.frames[part.frames.clone()]);
            (part.periods.end, window)
        });
        let windows: Vec<(u32, Option<(i64, i64)>)> = windows.collect();
        let part_of = |s: &Slot| windows.partition_point(|&(end, _)| end <= s.period);
        let in_window = |s: &Slot| {
            let window = windows.get(part_of(s)).and_then(|w| w.1);
            window.is_some_and(|(lo, hi)| (lo..=hi).contains(&s.t_ns))
        };
        let mut at_end = Vec::new();
        for (row_i, row) in ch.vls.iter_mut().enumerate() {
            for (k, s) in row.slots.iter_mut().enumerate() {
                let slot = (idx16(row_i), idx32(k));
                s.outside = if s.frame.is_some() {
                    false
                } else if copy_missing.contains_key(&(c, slot.0, slot.1)) {
                    left_out.binary_search(&slot).is_ok()
                } else if in_window(s) && to_come.binary_search(&slot).is_ok() {
                    // before a restart it is no end of the capture
                    if part_of(s) + 1 == windows.len() {
                        at_end.push(slot);
                    }
                    true
                } else {
                    !in_window(s)
                };
            }
        }
        left_out.extend(at_end);
        left_out.sort_unstable();
        ch.ends.slots = left_out;
    }
}

/// `[first, last + wire]` of the VL frames of `frames` (`t_ns` of the first and the last one; the
/// last frame's wire time when known); `None` without a VL frame. The frames are in time order.
fn traffic_window(frames: &[Frame]) -> Option<(i64, i64)> {
    let mut data = frames.iter().filter(|f| f.kind == FrameKind::Data);
    let first = data.next()?;
    let last = data.next_back().unwrap_or(first);
    Some((
        first.t_ns,
        last.t_ns.saturating_add(last.wire_ns.unwrap_or(0)),
    ))
}

/// Slot warnings (`Missing`, `CopyMissing`) and frame warnings (`Late`, `Unmatched`) of each
/// channel, after the channel's own warnings `per_channel`, into `warnings`. Outside slots
/// ([`Slot::outside`]) give none.
///
/// [`Slot::outside`]: super::Slot::outside
pub(super) fn slot_frame_warnings(
    channels: &[Channel],
    table: Option<&Table>,
    copy_missing: &CopyMissing,
    mut per_channel: Vec<Vec<Warning>>,
    warnings: &mut Vec<Warning>,
) {
    for (c, ch) in channels.iter().enumerate() {
        let allowed = table.and_then(|t| allowed_jitter_ns(t, ch.net));
        let mut ws = std::mem::take(&mut per_channel[c]);
        for (row_i, row) in ch.vls.iter().enumerate() {
            for (k, s) in row.slots.iter().enumerate() {
                if s.frame.is_some() || s.outside {
                    continue;
                }
                let slot = (idx16(row_i), idx32(k));
                let other = copy_missing.get(&(c, slot.0, slot.1)).copied();
                let kind = if other.is_some() {
                    WarningKind::CopyMissing
                } else {
                    WarningKind::Missing
                };
                ws.push(Warning {
                    slot: Some(slot),
                    other,
                    ..Warning::at(kind, ch.net, c, s.t_ns, None)
                });
            }
        }
        for (i, f) in ch.frames.iter().enumerate() {
            let at = |kind| Warning::at(kind, ch.net, c, f.t_ns, Some(idx32(i)));
            if f.is_late(allowed) {
                ws.push(at(WarningKind::Late));
            }
            if table.is_some() && f.kind == FrameKind::Data && f.slot.is_none() {
                ws.push(at(WarningKind::Unmatched));
            }
        }
        warnings.extend(ws);
    }
}

/// Twins of the frames of `a` and `b` by `(period, entry)`, in the periods that are `compared`;
/// `copy_missing(side, row, slot, frame)` for a slot empty on one side (0 = `a`, 1 = `b`) and
/// filled by `frame` on the other, its VL on both networks.
fn twins(
    a: &mut Channel,
    b: &mut Channel,
    table: Option<&Table>,
    compared: impl Fn(u32) -> bool,
    mut copy_missing: impl FnMut(u8, u16, u32, u32),
) {
    let mut pos: HashMap<(u32, u16), (u16, u32)> = HashMap::new();
    for (r, row) in b.vls.iter().enumerate() {
        for (k, s) in row.slots.iter().enumerate() {
            if compared(s.period) {
                pos.insert((s.period, s.entry), (idx16(r), idx32(k)));
            }
        }
    }
    for (r, row) in a.vls.iter().enumerate() {
        let both = table
            .and_then(|t| t.vl_by_id(row.vl_id))
            .is_some_and(VlDef::on_both);
        for (k, s) in row.slots.iter().enumerate() {
            let Some(&(rb, kb)) = pos.get(&(s.period, s.entry)) else {
                continue;
            };
            let sb = b.vls[usize::from(rb)].slots[kb as usize];
            match (s.frame, sb.frame) {
                (Some(fa), Some(fb)) => {
                    a.frames[fa as usize].twin = Some(fb);
                    b.frames[fb as usize].twin = Some(fa);
                }
                (None, Some(fb)) if both => copy_missing(0, idx16(r), idx32(k), fb),
                (Some(fa), None) if both => copy_missing(1, rb, kb, fa),
                _ => {}
            }
        }
    }
}
