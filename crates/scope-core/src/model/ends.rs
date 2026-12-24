// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The ends of a capture: ports start and stop at different times, in the middle of messages, so
//! a copy before the first or after the last frame of the other network, a message cut there, and a
//! frame that could still have come after the last one, are no fault of the End System.

use std::cell::OnceCell;
use std::collections::HashMap;
use std::ops::Range;

use scope_decode::jitter::JITTER_MOST_NS;

use super::parts::Stretches;
use super::skew::nearest_in_time;
use super::{Channel, Frame, FrameKind, Slot, VlRow, Warning, WarningKind};
use crate::fit::PERIOD_NS;
use crate::frame::Net;
use crate::jitter::allowed_jitter_ns;
use crate::table::{Table, VlDef};

/// One end of what a channel received.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum End {
    /// Before its first frame.
    First,
    /// After its last frame.
    Last,
}

/// When a channel received frames, on the run's axis; frames sent by the capturing host do not
/// count, as their stamps may come from another clock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    /// Start of the first frame, ns.
    pub first_ns: i64,
    /// Start of the last frame, ns.
    pub last_ns: i64,
    /// End of the last frame on the wire, ns; its start when the speed is unknown.
    pub end_ns: i64,
}

impl Span {
    /// The span of `frames`, which are in time order; `None` without a VL frame received.
    fn of(frames: &[Frame]) -> Option<Self> {
        let received = || frames.iter().filter(|f| !f.from_host);
        if !received().any(|f| f.kind == FrameKind::Data) {
            return None;
        }
        let (first, last) = (received().next()?, received().next_back()?);
        Some(Self {
            first_ns: first.t_ns,
            last_ns: last.t_ns,
            end_ns: last.t_ns.saturating_add(last.wire_ns.unwrap_or(0)),
        })
    }

    /// The end that a frame which starts at `t_ns` lies beyond; `None` between the ends.
    fn beyond(self, t_ns: i64) -> Option<End> {
        if t_ns < self.first_ns {
            Some(End::First)
        } else if t_ns > self.last_ns {
            Some(End::Last)
        } else {
            None
        }
    }
}

/// What [`super::Run::build`] leaves without a warning at the ends of the capture. The lists are
/// empty when the run has a known number of periods.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Ends {
    /// `None` for a channel that received no VL frame: none of its missing copies is left out.
    pub span: Option<Span>,
    /// Frames of this channel whose copy is not captured and not reported, in order, each with
    /// the end of the other channel ([`super::Channel::twins`]) that it lies beyond.
    pub no_copy: Vec<(u32, End)>,
    /// Frames of messages cut by an end of this channel and not reported, in order, each with
    /// that end; a frame whose message is cut by both is there twice.
    pub cut: Vec<(u32, End)>,
    /// Empty slots of this channel, as `(VL row, slot index)` in order, between its VL frames and
    /// not reported: the copy on the other channel is in its `no_copy`, or the frame could still
    /// have come within its allowed jitter at the end. They are [`super::Slot::outside`].
    pub slots: Vec<(u16, u32)>,
}

/// Fills the spans of `channels`, whose twins are paired.
pub(super) fn set_spans(channels: &mut [Channel]) {
    for ch in channels {
        ch.ends.span = Span::of(&ch.frames);
    }
}

/// Leaves out what the ends of their channels cut, for a run without a known period count: the
/// copies beyond an end ([`find_no_copy`], with a table) and the messages cut there
/// ([`take_cut_messages`]); the spans are filled.
pub(super) fn leave_out(
    channels: &mut [Channel],
    per_channel: &mut [Vec<Warning>],
    stretches: &Stretches,
    table: Option<&Table>,
    one_clock: bool,
) {
    if let Some(t) = table {
        find_no_copy(channels, t, one_clock);
    }
    take_cut_messages(channels, per_channel, stretches, table, one_clock);
}

/// Finds the frames of `channels` whose copy would lie beyond an end of the twinned channel
/// ([`Ends::no_copy`]); the spans are filled. `one_clock`: the stamps are on one time base.
fn find_no_copy(channels: &mut [Channel], table: &Table, one_clock: bool) {
    let alone = |f: &Frame| {
        f.kind == FrameKind::Data
            && f.slot.is_some()
            && f.twin.is_none()
            && f.copy_skew_ns.is_none()
            && table.vl_by_id(f.vl).is_some_and(VlDef::on_both)
    };
    for c in 0..channels.len() {
        if !channels[c].frames.iter().any(alone) {
            continue;
        }
        let Some((copies, span)) = Copies::new(channels, c, one_clock) else {
            continue;
        };
        let frames = (0u32..).zip(&copies.this.frames);
        let no_copy = frames
            .filter(|(_, f)| alone(f))
            .filter_map(|(i, f)| Some((i, span.beyond(copies.time_of(f)?)?)))
            .collect();
        channels[c].ends.no_copy = no_copy;
    }
}

/// The frames of a channel against their copies on the twinned channel.
struct Copies<'a> {
    this: &'a Channel,
    other: &'a Channel,
    /// The frames of `this` with a twin.
    paired: Vec<u32>,
    /// The stamps of both are on one time base.
    one_clock: bool,
}

impl<'a> Copies<'a> {
    /// Channel `c` of `channels` against its twinned channel, with the span of that one; `None`
    /// without a twinned channel or when it received no VL frame.
    fn new(channels: &'a [Channel], c: usize, one_clock: bool) -> Option<(Self, Span)> {
        let this = &channels[c];
        let other = &channels[this.twins?];
        let frames = (0u32..).zip(&this.frames);
        let copies = Self {
            this,
            other,
            paired: frames.filter_map(|(i, f)| f.twin.map(|_| i)).collect(),
            one_clock,
        };
        Some((copies, other.ends.span?))
    }

    /// When the copy of frame `f` of this channel was due on the other one: `f`'s time moved by the
    /// median time from a frame to its twin, over a period before and after the nearest frame with
    /// one. So near, this needs no common clock, and a copy that strayed does not move it. Without
    /// any twin the time of `f` on a common clock, else `None`.
    fn time_of(&self, f: &Frame) -> Option<i64> {
        let t = |i: u32| self.this.frames[i as usize].t_ns;
        let Some(&nearest) = nearest_in_time(&self.paired, f.t_ns, |&i| t(i)) else {
            return self.one_clock.then_some(f.t_ns);
        };
        let place = |at: i64| self.paired.partition_point(|&i| t(i) < at);
        let (from, to) = (t(nearest) - PERIOD_NS, t(nearest) + PERIOD_NS);
        let to_twin = |&i: &u32| {
            let twin = self.this.frames[i as usize].twin?;
            Some(self.other.frames[twin as usize].t_ns - t(i))
        };
        let around = self.paired[place(from)..place(to)].iter();
        let mut apart: Vec<i64> = around.filter_map(to_twin).collect();
        let middle = apart.len() / 2;
        let (_, median, _) = apart.select_nth_unstable(middle);
        Some(f.t_ns.saturating_add(*median))
    }
}

/// The latest a frame may start after its slot on `net`, ns; without a speed in the table the most
/// any table allows.
fn allowed_ns(table: Option<&Table>, net: Net) -> i64 {
    let allowed = table.and_then(|t| allowed_jitter_ns(t, net));
    allowed.unwrap_or(JITTER_MOST_NS)
}

/// The empty slots of channel `c`, as `(VL row, slot index)` in order, up to the last frame of
/// their part (`stretches` has those of each channel) and whose own frame could still have come
/// when the capture ended or the End System stopped: the allowed jitter after the slot was not over
/// when the last frame was received, neither here nor on the twinned channel after its slot of that
/// frame. A twinned channel without that slot tells nothing: the VL is not sent there; nor does one
/// in a part that is ambiguous on either channel.
pub(super) fn still_to_come(
    channels: &[Channel],
    c: usize,
    table: &Table,
    stretches: &Stretches,
) -> Vec<(u16, u32)> {
    let ch = &channels[c];
    let allowed = allowed_ns(Some(table), ch.net);
    let over = |s: &Slot, last_ns: i64| s.t_ns.saturating_add(allowed) <= last_ns;
    let parts = PartSpan::of_parts(channels, c, stretches);
    // only the few slots at an end ask the twinned channel
    let there = OnceCell::new();
    let over_there = |vl: u16, s: &Slot, span: Option<Span>| {
        let twin = ch.twins.zip(span);
        twin.is_some_and(|(o, span)| {
            let there = there.get_or_init(|| SlotsOf::new(&channels[o]));
            let slot = there.get(vl, s.period, s.entry);
            slot.is_some_and(|o| over(o, span.last_ns))
        })
    };
    let mut out = Vec::new();
    for (row, vl) in (0u16..).zip(&ch.vls) {
        for (k, s) in (0u32..).zip(&vl.slots) {
            let Some(span) = parts.get(s).filter(|_| s.frame.is_none()) else {
                continue;
            };
            // the slots after the last frame are outside the traffic, and may be many
            let at_end = s.t_ns <= span.here.end_ns && !over(s, span.here.last_ns);
            if at_end && !over_there(vl.vl_id, s, span.there) {
                out.push((row, k));
            }
        }
    }
    out
}

/// The spans of one part of a channel: its own, and that of the twinned channel when it compares.
struct PartSpan {
    /// The periods of the part.
    periods: Range<u32>,
    here: Span,
    there: Option<Span>,
}

impl PartSpan {
    /// The parts of channel `c` that received a VL frame, in order.
    fn of_parts(channels: &[Channel], c: usize, stretches: &Stretches) -> PartSpans {
        let span = |c: usize, p: usize| {
            let part = stretches[c].get(p)?.as_ref()?;
            Span::of(&channels[c].frames[part.frames.clone()])
        };
        let ambiguous = |c: usize, p: usize| {
            let part = stretches[c].get(p).and_then(Option::as_ref);
            part.is_some_and(|part| part.ambiguous)
        };
        let compared = |o: usize, p: usize| !ambiguous(c, p) && !ambiguous(o, p);
        let parts = stretches[c].iter().enumerate().filter_map(|(p, part)| {
            let part = part.as_ref()?;
            // one that received nothing does not tell either
            let there = channels[c].twins.filter(|&o| compared(o, p));
            Some(Self {
                periods: part.periods.clone(),
                here: span(c, p)?,
                there: there.and_then(|o| span(o, p)),
            })
        });
        PartSpans(parts.collect())
    }
}

/// The [`PartSpan`] of each part of a channel, in order.
struct PartSpans(Vec<PartSpan>);

impl PartSpans {
    /// That of the part that slot `s` is in.
    fn get(&self, s: &Slot) -> Option<&PartSpan> {
        let k = self.0.partition_point(|part| part.periods.end <= s.period);
        let part = self.0.get(k)?;
        part.periods.contains(&s.period).then_some(part)
    }
}

/// The slots of a channel by VL, period and table entry.
struct SlotsOf<'a>(HashMap<(u16, u32, u16), &'a Slot>);

impl<'a> SlotsOf<'a> {
    fn new(ch: &'a Channel) -> Self {
        let mut of = HashMap::new();
        for row in &ch.vls {
            for s in row.slots.iter().rev() {
                of.entry((row.vl_id, s.period, s.entry)).or_insert(s);
            }
        }
        Self(of)
    }

    /// The slot of VL `vl` at `entry` of `period`.
    fn get(&self, vl: u16, period: u32, entry: u16) -> Option<&'a Slot> {
        self.0.get(&(vl, period, entry)).copied()
    }
}

/// Takes the `IncompleteMessage` warnings of the messages that an end of their channel cut out of
/// `per_channel` (the warnings of each channel) and keeps their frames in [`Ends::cut`]. A message
/// ends with the part of its channel (`stretches` has those of each channel), and only one in the
/// channel's last part can be cut by its end: before that, a restart cut it.
fn take_cut_messages(
    channels: &mut [Channel],
    per_channel: &mut [Vec<Warning>],
    stretches: &Stretches,
    table: Option<&Table>,
    one_clock: bool,
) {
    for (c, warnings) in per_channel.iter_mut().enumerate() {
        let of_message = |w: &Warning| w.kind == WarningKind::IncompleteMessage;
        if !warnings.iter().any(of_message) {
            continue;
        }
        let parts = stretches[c]
            .iter()
            .flatten()
            .map(|part| part.frames.clone());
        let messages = Messages::new(channels, c, parts.collect(), table, one_clock);
        let mut cut = Vec::new();
        warnings.retain(|w| {
            let by_end = w
                .frame
                .filter(|_| of_message(w))
                .and_then(|i| messages.cut_by_end(i));
            cut.extend(by_end.iter().flatten());
            by_end.is_none()
        });
        cut.sort_unstable();
        channels[c].ends.cut = cut;
    }
}

/// The messages of a channel, and what tells when a fragment that is not there was due.
struct Messages<'a> {
    channels: &'a [Channel],
    ch: &'a Channel,
    /// The frames of each part of the channel that has frames, in order.
    parts: Vec<Range<usize>>,
    /// The twinned channel's frames against this channel's.
    copies: Option<Copies<'a>>,
    /// The latest a frame may start after its slot, ns.
    allowed_ns: i64,
}

impl<'a> Messages<'a> {
    fn new(
        channels: &'a [Channel],
        c: usize,
        parts: Vec<Range<usize>>,
        table: Option<&Table>,
        one_clock: bool,
    ) -> Self {
        let ch = &channels[c];
        let twins = ch.twins.and_then(|o| Copies::new(channels, o, one_clock));
        Self {
            channels,
            ch,
            parts,
            copies: twins.map(|(copies, _)| copies),
            allowed_ns: allowed_ns(table, ch.net),
        }
    }

    /// The frames of the incomplete message whose first frame is `first`, each with the end of
    /// the channel that cut the message; `None` when something else is missing in it.
    ///
    /// The beginning is cut off when the message is the first of its VL here and the fragment
    /// before it was not due after the channel's first frame; the rest, when it is the last of its
    /// VL in the channel's last part and the fragment after it was not due before the channel's
    /// last frame. A message ends with its part.
    fn cut_by_end(&self, first: u32) -> Option<Vec<(u32, End)>> {
        let span = self.ch.ends.span?;
        let frame = |i: u32| &self.ch.frames[i as usize];
        let row = row_of(self.ch, frame(first).vl)?;
        let start = row.frames.binary_search(&first).ok()?;
        let at = first as usize;
        let part = self.parts.iter().position(|p| p.contains(&at))?;
        let in_part = |i: u32| (i as usize) < self.parts[part].end;
        let later = row.frames[start + 1..].iter();
        let mut message = vec![first];
        for &i in later.take_while(|&&i| in_part(i) && frame(i).frag_off != 0) {
            if !frame(message[message.len() - 1]).more_frags {
                break;
            }
            message.push(i);
        }
        // their stamps do not compare with those of the frames received
        if message.iter().any(|&i| frame(i).from_host) {
            return None;
        }
        let last = message[message.len() - 1];
        let mut ends = Vec::new();
        if frame(first).frag_off != 0 {
            let begins = self.was_due(frame(first), End::First, span);
            if start != 0 || begins {
                return None;
            }
            ends.push(End::First);
        }
        if frame(last).more_frags {
            let goes_on = self.was_due(frame(last), End::Last, span);
            let in_last = part + 1 == self.parts.len();
            if !in_last || row.frames.last() != Some(&last) || goes_on {
                return None;
            }
            ends.push(End::Last);
        }
        let with_ends = |&i: &u32| ends.iter().map(move |&end| (i, end)).collect::<Vec<_>>();
        Some(message.iter().flat_map(with_ends).collect())
    }

    /// Whether the fragment before `f` (`End::First`) or after it (`End::Last`) was due for
    /// certain while the channel received frames (in `span`). Its copy on the other network tells
    /// the time; without one its slot and the allowed jitter; without a slot the longest time
    /// between two fragments of a message of the VL. Nothing known: not for certain.
    fn was_due(&self, f: &Frame, side: End, span: Span) -> bool {
        if let Some(t) = self.copy_beside(f, side) {
            return span.beyond(t).is_none();
        }
        let slot = f.slot.and_then(|(row, k)| {
            let slots = &self.ch.vls[usize::from(row)].slots;
            slots.get(beside(k, side)?)
        });
        let (earliest, latest) = if let Some(s) = slot {
            (s.t_ns, s.t_ns.saturating_add(self.allowed_ns))
        } else {
            let Some(step) = self.longest_step(f.vl) else {
                return false;
            };
            let t = match side {
                End::First => f.t_ns.saturating_sub(step),
                End::Last => f.t_ns.saturating_add(step),
            };
            (t, t)
        };
        span.beyond(earliest).is_none() && span.beyond(latest).is_none()
    }

    /// When the copy here of the frame that the other network has in the slot beside that of `f`
    /// was due; `None` when it has none.
    fn copy_beside(&self, f: &Frame, side: End) -> Option<i64> {
        let copies = self.copies.as_ref()?;
        let there = copies.this;
        let (row, k) = there.frames[f.twin? as usize].slot?;
        let slot = there.vls[usize::from(row)].slots.get(beside(k, side)?)?;
        copies.time_of(&there.frames[slot.frame? as usize])
    }

    /// The longest time between two successive fragments of one message of VL `vl` on any channel.
    fn longest_step(&self, vl: u16) -> Option<i64> {
        let step = |ch: &Channel, pair: &[u32]| {
            let [a, b] = [pair[0], pair[1]].map(|i| &ch.frames[i as usize]);
            let follows = a.more_frags && b.frag_off > a.frag_off && a.ip_id == b.ip_id;
            (follows && !a.from_host && !b.from_host).then(|| b.t_ns - a.t_ns)
        };
        let of_channel = |ch: &Channel| {
            let pairs = row_of(ch, vl)?.frames.windows(2);
            pairs.filter_map(|p| step(ch, p)).max()
        };
        self.channels.iter().filter_map(of_channel).max()
    }
}

/// The row of `ch` that holds the frames of VL `vl`.
fn row_of(ch: &Channel, vl: u16) -> Option<&VlRow> {
    ch.vls
        .iter()
        .find(|r| r.vl_id == vl && !r.frames.is_empty())
}

/// The index beside `k` on `side`.
fn beside(k: u32, side: End) -> Option<usize> {
    let k = k as usize;
    match side {
        End::First => k.checked_sub(1),
        End::Last => k.checked_add(1),
    }
}
