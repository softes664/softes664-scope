// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Slot match and clock fit of one channel: the slot of each frame, the clock of the channel and
//! what the lateness of its frames counts from.
//!
//! Slots are the TX entries of the table in every period, at table time
//! `E(p, i) = p * 128 ms + ticks(t_us) * 1e6 / tpm` ns. The capture clock is fitted as
//! `y = a + b * E` (`y` the frame stamp relative to a channel reference stamp). The reference
//! channel of the run is anchored in its first period ([`Seed::Anchor`]), a channel of the other
//! network by frames paired with the reference channel ([`Seed::Pairs`]), and both again from
//! their lines ([`Seed::Line`]) when the run start moves back.
//!
//! From there each frame gets its slot by its SN and its time (`walk`), the slope is fitted to
//! groups of frames that did not move against each other (`slope`), and the references of the
//! channel, which lateness counts from, are found (`judge`).
//!
//! All fitting is done in `f64` on values relative to the reference stamp and centred on their
//! means; the caller rounds to `i64` ns.

use std::cmp::Ordering;

use crate::summary::ticks_to_ns;
use crate::table::PERIOD_MS;

use judge::Seat;
use slope::Lsq;
use walk::Place;

mod judge;
mod series;
mod slope;
mod vl_slots;
mod walk;

pub(crate) use series::Series;
pub(crate) use vl_slots::{VlSlots, steps};

/// One schedule period, ns.
pub const PERIOD_NS: i64 = PERIOD_MS * 1_000_000;

/// Table time of the TX entry at `t_us` in its period, ns: `t_us * tpm / 1000` ticks converted
/// with `ticks * 1e6 / tpm` (as the project's Python reference does); `t_us * 1000` without `tpm`.
#[must_use]
pub fn entry_ns(t_us: u32, tpm: Option<u32>) -> i64 {
    tpm.and_then(|tpm| ticks_to_ns(i64::from(t_us) * i64::from(tpm) / 1000, tpm))
        .unwrap_or(i64::from(t_us) * 1000)
}

/// `i64` ns as `f64` (exact below 2^53 ns, about 104 days).
#[allow(clippy::cast_precision_loss)]
pub(crate) fn f(v: i64) -> f64 {
    v as f64
}

/// A fitted line `y = a + b * x`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Line {
    /// Intercept: `y` at `x = 0`.
    pub a: f64,
    /// Slope.
    pub b: f64,
}

impl Line {
    /// `y` at `x`.
    #[must_use]
    pub fn at(&self, x: f64) -> f64 {
        self.a + self.b * x
    }

    /// `x` at `y`.
    #[must_use]
    pub fn x_of(&self, y: f64) -> f64 {
        (y - self.a) / self.b
    }
}

/// One entry of the slot template of a period.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TemplateEntry {
    /// Table time in the period, ns ([`entry_ns`]).
    pub e_ns: i64,
    /// Index of the entry in the table.
    pub entry: u16,
    /// VL row of the channel.
    pub row: u16,
}

/// A slot of the run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SlotDef {
    /// Table time from the start of period 0, ns.
    pub e_ns: i64,
    /// Period of the slot, from 0.
    pub period: u32,
    /// Index of the entry in the table.
    pub entry: u16,
    /// VL row of the channel.
    pub row: u16,
}

/// A frame as the match sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameIn {
    /// Stamp relative to the channel's reference stamp, ns: what its lateness is told from.
    pub y: i64,
    /// Time its slot is found at, relative to the same stamp, ns: `y`, or for a copy that strayed
    /// the time it would have had.
    pub at: i64,
    /// VL row; `None` for a frame that cannot have a slot (unparsed, or a VL without slots).
    pub row: Option<u16>,
    /// Sequence number.
    pub sn: u8,
}

/// A frame whose copy on the reference channel has a slot.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pair {
    /// Index of the frame in its channel.
    pub frame: u32,
    /// Period of the slot.
    pub period: u32,
    /// Table entry of the slot.
    pub entry: u16,
    /// How late the copy on the reference channel is by the reference in force where the pairs
    /// begin, ns: what both copies share says nothing about the phase.
    pub late_ns: f64,
}

/// How the phase of a channel is found.
#[derive(Debug, Clone, PartialEq)]
pub enum Seed {
    /// Reference channel: of the first frame that the next one of its VL follows as their SNs
    /// count, try every slot in period 0 that fits both, keep the one with the most frames of the
    /// first period within the allowed jitter (ties: the most within half a BAG, then the smallest
    /// spread); when at most half are in time, the first such frame of each other VL is tried too.
    Anchor,
    /// Channel of the other network: frames whose slots are known from the reference channel, and
    /// the reference channel's [`Matched::start`].
    Pairs {
        /// The paired frames.
        pairs: Vec<Pair>,
        /// The reference channel's [`Matched::start`].
        start: Option<(i64, u16)>,
    },
    /// A channel already phased, again with the run start moved back: its [`Matched::walked`] and
    /// the new [`Matched::start`].
    Line {
        /// The channel's line, table time to [`FrameIn::at`], ns.
        line: Line,
        /// The new [`Matched::start`].
        start: Option<(i64, u16)>,
    },
}

/// What the slots begin at from one place of the table on: a slot's time is [`Matched::line`] at
/// its table time plus the zero in force there. A frame that starts more than the allowed jitter
/// later is late.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Zero {
    /// `(table time, entry)` of the slot it is in force after, up to the next one's and that slot
    /// included; `None` for the first one, in force from the start of the run.
    pub after: Option<(i64, u16)>,
    /// Its distance from the line, ns.
    pub ns: f64,
}

/// Result of [`run`].
#[derive(Debug, Clone, PartialEq)]
pub struct Matched {
    /// Slots of all periods, in table-time order.
    pub slots: Vec<SlotDef>,
    /// Slot index of each frame.
    pub slot_of: Vec<Option<u32>>,
    /// Final line, through the mean of the frames that keep the first reference of the channel;
    /// without a matched frame the seed line, else the first frame at table time 0.
    pub line: Line,
    /// The line the slots were found by, table time to [`FrameIn::at`]: a [`Seed::Line`] to find
    /// them by again.
    pub walked: Line,
    /// The references of the channel, in table-time order; empty without a matched frame.
    pub zeros: Vec<Zero>,
    /// Widest range of the frames that keep one reference, ns.
    pub spread: f64,
    /// Number of matched frames.
    pub matched: usize,
    /// Where the run starts in period 0: `(table time in the period, entry)` of its first slot
    /// (the first one a frame has, or the start given by [`Seed::Pairs`] or [`Seed::Line`]); the
    /// slots of period 0 before it are not part of the run.
    pub start: Option<(i64, u16)>,
    /// Schedule position of the first slot that a frame has, also before the start of the run, as
    /// `(period, table time in the period, entry)`; the period is negative before period 0.
    pub earliest: Option<(i64, i64, u16)>,
    /// [`Seed::Pairs`] was given but its pairs give no phase: no strict majority of them agree,
    /// or some disagree by less than half an SN cycle, or the agreeing ones have a slope off 1
    /// by more than [`MAX_DRIFT`] (see `pairs_line`): the channel was anchored on its own
    /// instead.
    pub pairs_rejected: bool,
    /// The start came from the anchor (no seed line) and its candidate matched more of the
    /// first period's frames than any other candidate: the channel's own phase is unique. A
    /// few frames of a regular VL fit many candidates equally and give no phase.
    pub anchor_unique: bool,
}

impl Matched {
    /// No slot, for `frames` frames none matched, on `line`, which is also [`Matched::walked`].
    pub(crate) fn empty(line: Line, frames: usize) -> Self {
        Self {
            slots: Vec::new(),
            slot_of: vec![None; frames],
            line,
            walked: line,
            zeros: Vec::new(),
            spread: 0.0,
            matched: 0,
            start: None,
            earliest: None,
            pairs_rejected: false,
            anchor_unique: false,
        }
    }

    /// Where the slot at table time `e_ns` of table entry `entry` begins, in the time of
    /// [`FrameIn::y`].
    #[must_use]
    pub fn begins(&self, e_ns: i64, entry: u16) -> f64 {
        self.line.a + in_force(&self.zeros, e_ns, entry) + self.line.b * f(e_ns)
    }

    /// Where each of `frames`, the frames this was matched from, is by the time its slot was found
    /// at.
    pub(crate) fn offsets(&self, frames: &[FrameIn], jitter_ns: i64) -> Vec<Option<Offset>> {
        let seat = |(fr, slot): (&FrameIn, &Option<u32>)| {
            let slot = self.slots[(*slot)? as usize];
            let place = Place {
                e_ns: slot.e_ns,
                entry: slot.entry,
                period: i64::from(slot.period),
            };
            Some(Seat::on(place, slot.row, fr.at, self.walked))
        };
        let seats: Vec<Option<Seat>> = frames.iter().zip(&self.slot_of).map(seat).collect();
        let zeros = zeros(&judge::judge(&seats, jitter_ns));
        let offset = |seat: Seat| Offset {
            ns: seat.off,
            zero: in_force(&zeros, seat.place.e_ns, seat.place.entry),
        };
        seats.into_iter().map(|s| s.map(offset)).collect()
    }
}

/// Where a frame is by the time its slot was found at.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Offset {
    /// Its distance from [`Matched::walked`], ns.
    pub(crate) ns: f64,
    /// That of the reference in force at its slot, ns.
    pub(crate) zero: f64,
}

/// The zero of `zeros` in force at table time `e_ns` of table entry `entry`; 0 without any.
fn in_force(zeros: &[Zero], e_ns: i64, entry: u16) -> f64 {
    let n = zeros.partition_point(|z| z.after.is_none_or(|after| after < (e_ns, entry)));
    n.checked_sub(1).map_or(0.0, |k| zeros[k].ns)
}

fn zeros(references: &[judge::Reference]) -> Vec<Zero> {
    let zeros = references.iter().map(|r| Zero {
        after: r.after.map(|p| (p.e_ns, p.entry)),
        ns: r.zero,
    });
    zeros.collect()
}

/// Largest clock drift a fitted line may have, as `|b - 1|` (1000 ppm; crystals are within
/// about 100 ppm). A seed line or a fitted slope off by more is not used (see `plausible`).
pub const MAX_DRIFT: f64 = 1e-3;

/// `line` is finite and its slope within [`MAX_DRIFT`] of 1: a capture clock against table
/// time. A few frames close in table time can fit any slope, even a negative one.
fn plausible(line: Line) -> bool {
    line.a.is_finite() && line.b.is_finite() && (line.b - 1.0).abs() <= MAX_DRIFT
}

/// Most periods a run is given slots for: 24 h.
pub const MAX_PERIODS: u32 = 675_000;

/// Slots a run (all channels together) is always given room for, whatever its frames: an
/// expected period count up to this many slots is kept even when the board stopped sending
/// early (about 2 h of `tx_100` on one network). Bounds the memory of a corrupt period count or
/// an outlier stamp to some 100 MB.
pub const MAX_SLOTS: usize = 1 << 20;

/// Periods a run may be given slots for: room for [`MAX_SLOTS`] slots over all its channels,
/// or more when a channel's frames need it (16 times the periods its `n` frames fill, room
/// for long gaps in the capture); plus 2, at most [`MAX_PERIODS`]. `channels` gives each
/// channel's `(frames, slots per period)`; channels without slots do not count. 0 without
/// slots.
///
/// It bounds the slots of an implausible expected period count (console, `meta` tag 12: one
/// above the limit is not used, see `WarningKind::PeriodsDropped` of the model) and of an
/// outlier stamp. It does not depend on the frame count alone, so a board that stopped early
/// on every channel keeps its expected periods and shows the rest of the run as missing.
#[must_use]
pub fn period_limit(channels: &[(usize, usize)]) -> u32 {
    let total: usize = channels.iter().map(|&(_, per)| per).sum();
    if total == 0 {
        return 0;
    }
    let by_frames = channels
        .iter()
        .filter(|&&(_, per)| per > 0)
        .map(|&(n, per)| n.saturating_mul(16) / per)
        .max()
        .unwrap_or(0);
    let p = by_frames.max(MAX_SLOTS / total);
    u32::try_from(p)
        .unwrap_or(u32::MAX)
        .saturating_add(2)
        .min(MAX_PERIODS)
}

/// Matches the frames of one channel (in the order of [`FrameIn::at`]) to the slots of `template`
/// repeated over `periods` periods (`None`, or more than `limit` ([`period_limit`] of the run): up
/// to the last one with a frame, at most `limit`). The run starts at [`Matched::start`] and spans
/// `periods` whole periods from there: with a start other than the first entry, the last of
/// them wraps into period `periods`. With [`Seed::Anchor`] the start is the first slot that a frame
/// has; with another seed a frame before the given start has no slot.
/// `half_by_row` is BAG/2 of each row, `jitter_ns` the allowed jitter.
#[must_use]
pub fn run(
    frames: &[FrameIn],
    template: &[TemplateEntry],
    half_by_row: &[i64],
    periods: Option<u32>,
    limit: u32,
    jitter_ns: i64,
    seed: &Seed,
) -> Matched {
    let mut template = template.to_vec();
    template.sort_by_key(|e| (e.e_ns, e.entry));
    let first = frames.iter().position(|fr| fr.row.is_some());
    let first_at = frames.first().map_or(0.0, |fr| f(fr.at));
    let mut out = Matched {
        walked: Line { a: 0.0, b: 1.0 },
        ..Matched::empty(
            Line {
                a: first_at,
                b: 1.0,
            },
            frames.len(),
        )
    };
    if template.is_empty() || first.is_none() {
        return out;
    }

    // seed line
    let seed_line = match seed {
        Seed::Anchor => None,
        Seed::Pairs { pairs, start } => {
            let line = pairs_line(frames, &template, half_by_row, jitter_ns, pairs);
            out.pairs_rejected = line.is_none();
            line.map(|l| (*start, l))
        }
        Seed::Line { line, start } => Some((*start, *line)),
    };
    let anchored = seed_line.is_none();
    (out.start, out.line) = seed_line.unwrap_or_else(|| {
        let series = Series::new(frames, &template, half_by_row.len(), jitter_ns);
        let a = anchor(frames, &template, half_by_row, &series, jitter_ns);
        out.anchor_unique = a.unique;
        (None, a.line)
    });

    let channel = Matching {
        frames,
        template: &template,
        half_by_row,
        jitter_ns,
    };
    let mut places;
    (places, out.line) = channel.places(out.line, limit);

    let last = places.iter().flatten().map(|p| p.period).max();
    let last = last.unwrap_or(0).max(0);
    // no room for slots from a frame that far before the others (an outlier stamp)
    let within = |p: &&Place| last - p.period < i64::from(limit);
    if let Some(first) = places.iter().flatten().filter(within).min() {
        let in_period = first.e_ns - first.period * PERIOD_NS;
        out.earliest = Some((first.period, in_period, first.entry));
    }
    let mut back = 0;
    if let Some((period, e_ns, entry)) = out.earliest.filter(|_| anchored) {
        // the run starts there, in period 0
        back = -period;
        out.start = Some((e_ns, entry));
        out.earliest = Some((0, e_ns, entry));
        out.line.a -= out.line.b * f(back * PERIOD_NS);
        for p in places.iter_mut().flatten() {
            p.period += back;
            p.e_ns += back * PERIOD_NS;
        }
    }

    let known = periods.filter(|&p| p <= limit);
    let covered = u32::try_from(last + back + 1).unwrap_or(limit).min(limit);
    let n_periods = known.unwrap_or(covered);
    out.slots = schedule(&template, out.start, n_periods, known.is_some());
    let index = SlotIndex::new(&template, out.start, out.slots.len());
    out.slot_of = places.iter().map(|p| index.of(p.as_ref()?)).collect();
    for (place, slot) in places.iter_mut().zip(&out.slot_of) {
        *place = place.filter(|_| slot.is_some());
    }
    out.matched = out.slot_of.iter().flatten().count();
    out.walked = out.line;
    channel.settle(&places, &mut out);
    out
}

/// The frames of a channel and what its slots are found by.
struct Matching<'a> {
    frames: &'a [FrameIn],
    /// Sorted by `(e_ns, entry)`.
    template: &'a [TemplateEntry],
    /// BAG/2 of each row.
    half_by_row: &'a [i64],
    /// The allowed jitter.
    jitter_ns: i64,
}

impl Matching<'_> {
    /// The slot of each frame, and the line they are found by: `seed` turned to the slope of the
    /// frames, about its point at the first frame. A slot more than `limit` periods from period 0
    /// is none.
    fn places(&self, seed: Line, limit: u32) -> (Vec<Option<Place>>, Line) {
        let on = |line: Line| {
            let half = self.half_by_row;
            let mut places = walk::walk(self.frames, self.template, half, line, self.jitter_ns);
            let within = |p: &Place| p.period.unsigned_abs() <= u64::from(limit);
            for place in &mut places {
                *place = place.filter(within);
            }
            places
        };
        let places = on(seed);
        let groups = slope::of_vls(&self.seats(&places, seed, |fr| fr.at), f(self.jitter_ns));
        let turned = slope::common_slope(&groups).map(|b| {
            let y = f(self.frames[0].at);
            let b = seed.b + b;
            Line {
                a: y - b * seed.x_of(y),
                b,
            }
        });
        match turned.filter(|&l| plausible(l) && l != seed) {
            Some(line) => (on(line), line),
            None => (places, seed),
        }
    }

    /// The frames in their `places`, `time(frame)` against `line`.
    fn seats(
        &self,
        places: &[Option<Place>],
        line: Line,
        time: impl Fn(&FrameIn) -> i64,
    ) -> Vec<Option<Seat>> {
        let seat = |(fr, place): (&FrameIn, &Option<Place>)| {
            Some(Seat::on((*place)?, fr.row?, time(fr), line))
        };
        self.frames.iter().zip(places).map(seat).collect()
    }

    /// Fits the line of `out` to the frames that keep one reference in their final `places`, and
    /// takes the references from it.
    fn settle(&self, places: &[Option<Place>], out: &mut Matched) {
        let seats = self.seats(places, out.line, |fr| fr.y);
        let groups = judge::judge(&seats, self.jitter_ns);
        let point = |&i: &usize| {
            let place = places[i]?;
            Some((f(place.e_ns), f(self.frames[i].y)))
        };
        let fitted = |followers: &[usize]| {
            let mut fit = Lsq::default();
            fit.extend(followers.iter().filter_map(point));
            fit
        };
        let groups: Vec<Lsq> = groups.iter().map(|r| fitted(&r.followers)).collect();
        let b = slope::common_slope(&groups).unwrap_or(out.line.b);
        let line = groups.first().and_then(|g| g.with_slope(b));
        out.line = line.filter(|&l| plausible(l)).unwrap_or(out.line);

        let seats = self.seats(places, out.line, |fr| fr.y);
        let references = judge::judge(&seats, self.jitter_ns);
        // through the mean of the first one again, whose frames the new slope can change
        let first = references.first().map(|r| fitted(&r.followers));
        let a = first.and_then(|g| g.with_slope(out.line.b)).map(|l| l.a);
        let by = a.map_or(0.0, |a| a - out.line.a);
        out.line.a += by;
        let offs = |r: &judge::Reference| {
            let offs = r.followers.iter().filter_map(|&i| Some(seats[i]?.off));
            offs.fold(0.0, |most: f64, off| most.max(off - r.zero))
        };
        out.spread = references.iter().map(offs).fold(0.0, f64::max);
        out.zeros = zeros(&references);
        for z in &mut out.zeros {
            z.ns -= by;
        }
    }
}

/// Tells the index in [`Matched::slots`] of a slot.
struct SlotIndex {
    /// Place of each table entry in a period.
    rank: Vec<Option<i64>>,
    per_period: i64,
    /// Slots of period 0 before the start of the run.
    before: i64,
    /// Slots of the run.
    slots: usize,
}

impl SlotIndex {
    /// For the `slots` slots of `template` (sorted) from `start` on.
    fn new(template: &[TemplateEntry], start: Option<(i64, u16)>, slots: usize) -> Self {
        let entries = template.iter().map(|e| usize::from(e.entry) + 1).max();
        let mut rank = vec![None; entries.unwrap_or(0)];
        for (k, e) in (0i64..).zip(template) {
            rank[usize::from(e.entry)] = Some(k);
        }
        let before = template.partition_point(|e| before(e, start));
        Self {
            rank,
            per_period: i64::try_from(template.len()).unwrap_or(i64::MAX),
            before: i64::try_from(before).unwrap_or(0),
            slots,
        }
    }

    /// `None` for a slot outside the run.
    fn of(&self, place: &Place) -> Option<u32> {
        let rank = self.rank.get(usize::from(place.entry)).copied()??;
        let k = place.period * self.per_period + rank - self.before;
        let k = usize::try_from(k).ok().filter(|&k| k < self.slots)?;
        u32::try_from(k).ok()
    }
}

/// Periods [`schedule`] generates slots in: `n_periods`, one more when the run is `known` to
/// span whole periods and starts after the first entry (it wraps into period `n_periods`).
fn periods_generated(
    template: &[TemplateEntry],
    start: Option<(i64, u16)>,
    n_periods: u32,
    known: bool,
) -> u32 {
    let wraps = known && template.first().is_some_and(|e| before(e, start));
    if wraps { n_periods + 1 } else { n_periods }
}

/// The entry is in period 0 before the run start `start`.
fn before(e: &TemplateEntry, start: Option<(i64, u16)>) -> bool {
    start.is_some_and(|s| (e.e_ns, e.entry) < s)
}

/// The run's slots of `template` (sorted by `(e_ns, entry)`): `n_periods` periods from
/// `start`; period 0 before the start is not part of the run; with `known` periods the run
/// ends at the start of period `n_periods` (wrapping into it when it starts after the first
/// entry).
#[must_use]
pub fn schedule(
    template: &[TemplateEntry],
    start: Option<(i64, u16)>,
    n_periods: u32,
    known: bool,
) -> Vec<SlotDef> {
    let gen_periods = periods_generated(template, start, n_periods, known);
    let wraps = gen_periods > n_periods;
    slots_of(template, 0..gen_periods)
        .filter(|&(s, e)| {
            let early = s.period == 0 && before(e, start);
            let late = wraps && s.period == n_periods && !before(e, start);
            !early && !late
        })
        .map(|(s, _)| s)
        .collect()
}

/// Table time of the entry at `e_ns` in period `p`.
fn slot_e(p: u32, e_ns: i64) -> i64 {
    i64::from(p) * PERIOD_NS + e_ns
}

/// The slots of `template` (sorted) in `periods`, each with its template entry.
fn slots_of(
    template: &[TemplateEntry],
    periods: std::ops::Range<u32>,
) -> impl Iterator<Item = (SlotDef, &TemplateEntry)> {
    periods.flat_map(move |p| {
        template.iter().map(move |e| {
            let s = SlotDef {
                e_ns: slot_e(p, e.e_ns),
                period: p,
                entry: e.entry,
                row: e.row,
            };
            (s, e)
        })
    })
}

/// SN values in one cycle (an SN runs 1..=255 after its first 0).
pub(crate) const SN_CYCLE: i64 = 255;

/// Half the SN cycle of each of `rows` rows, ns: the shortest time 255 consecutive frames of
/// the row's VL take on the table (from any of its entries in `template` to the entry 255
/// frames later), halved. Two frames of one VL with the same SN less than this apart are the
/// same frame; farther apart, they can be frames of different SN cycles. The shortest span,
/// not 255 average frame intervals: on an uneven schedule (entries bunched in a period) the SN
/// cycle starting at the bunch is shorter than the average.
#[must_use]
pub fn sn_half_cycles(template: &[TemplateEntry], rows: usize) -> Vec<i64> {
    let mut per_row: Vec<Vec<i64>> = vec![Vec::new(); rows];
    for e in template {
        if let Some(v) = per_row.get_mut(usize::from(e.row)) {
            v.push(e.e_ns);
        }
    }
    per_row
        .into_iter()
        .map(|mut e| {
            if e.is_empty() {
                return SN_CYCLE * PERIOD_NS / 2;
            }
            e.sort_unstable();
            let n = e.len();
            let cycle = usize::try_from(SN_CYCLE).unwrap_or(255);
            let (whole, rest) = (cycle / n, cycle % n);
            let whole = i64::try_from(whole).unwrap_or(0) * PERIOD_NS;
            (0..n)
                .map(|i| {
                    let j = i + rest;
                    let wrap = if j >= n { PERIOD_NS } else { 0 };
                    whole + e[j % n] + wrap - e[i]
                })
                .min()
                .unwrap_or(SN_CYCLE * PERIOD_NS)
                / 2
        })
        .collect()
}

/// The line through the median offset `y - x` of the pairs, what the reference channel's copy is
/// late by ([`Pair::late_ns`]) taken off `y`, with the slope of those that agree with it (within
/// BAG/2 of their row), each VL by itself, as one that is out of time would tilt it. A pair off by
/// about an SN cycle of its row or more (255 frames of the VL) is a frame paired with the reference
/// channel's copy from another SN cycle, its own copy absent (lost, or not yet captured): it is
/// left out. `None` without pairs, when the agreeing pairs are not a strict majority, when a pair
/// is off by less than half an SN cycle but more than BAG/2 (the phases disagree), or when the line
/// of the agreeing pairs has a slope off 1 by more than [`MAX_DRIFT`] or leaves one of them farther
/// than BAG/2.
fn pairs_line(
    frames: &[FrameIn],
    template: &[TemplateEntry],
    half_by_row: &[i64],
    jitter_ns: i64,
    pairs: &[Pair],
) -> Option<Line> {
    let half_cycle = sn_half_cycles(template, half_by_row.len());
    let points: Vec<(Seat, i64, i64)> = pairs
        .iter()
        .filter_map(|pair| {
            let fr = frames.get(pair.frame as usize)?;
            let e = template.iter().find(|e| e.entry == pair.entry)?;
            let row = usize::from(e.row);
            let half = *half_by_row.get(row)?;
            let place = Place {
                e_ns: slot_e(pair.period, e.e_ns),
                entry: pair.entry,
                period: i64::from(pair.period),
            };
            let seat = Seat {
                place,
                row: e.row,
                off: f(fr.at) - pair.late_ns - f(place.e_ns),
            };
            Some((seat, half, half_cycle[row]))
        })
        .collect();
    let mut d: Vec<f64> = points.iter().map(|(s, ..)| s.off).collect();
    if d.is_empty() {
        return None;
    }
    d.sort_by(f64::total_cmp);
    let med = d[d.len() / 2];
    let mut agree = Vec::new();
    for &(seat, half, half_cycle) in &points {
        let off = (seat.off - med).abs();
        if off <= f(half) {
            agree.push(Some(seat));
        } else if off < f(half_cycle) {
            return None;
        }
    }
    if 2 * agree.len() <= points.len() {
        return None;
    }
    let mut all = Lsq::default();
    all.extend(agree.iter().flatten().map(|s| (f(s.place.e_ns), med)));
    let slope = slope::common_slope(&slope::of_vls(&agree, f(jitter_ns))).unwrap_or(0.0);
    let Line { a, b } = all.with_slope(slope)?;
    let line = Line { a, b: 1.0 + b };
    let fits = plausible(line)
        && points.iter().all(|&(s, half, _)| {
            let (x, y) = (f(s.place.e_ns), s.off + f(s.place.e_ns));
            (s.off - med).abs() > f(half) || (y - line.at(x)).abs() <= f(half)
        });
    fits.then_some(line)
}

/// The result of [`anchor`].
struct Anchor {
    line: Line,
    /// No other candidate slot matched as many first-period frames.
    unique: bool,
}

/// First-period anchor: the line of slope 1 through a frame in one of its slots, by how the frames
/// of the first period fit it.
///
/// The frame is the first one that the next one of its VL follows as their SNs count (`series`), as
/// the first frame of all can be late; without one it is the first frame. Of its slots the one with
/// the most frames in time is taken, of equal ones the one that matches the most frames, then the
/// one with the smallest spread. When at most half of the frames are in time then, its VL can be
/// the one that is off: the first such frame of each other VL is tried too.
fn anchor(
    frames: &[FrameIn],
    template: &[TemplateEntry],
    half_by_row: &[i64],
    series: &Series,
    jitter_ns: i64,
) -> Anchor {
    let of_row = |row: u16| template.iter().filter(move |e| e.row == row);
    let mut seen = vec![false; half_by_row.len()];
    let followed = |i: usize| {
        let row = frames[i].row?;
        let seen = seen.get_mut(usize::from(row)).filter(|seen| !**seen)?;
        let entries = of_row(row).filter(|e| series.next_in_time(i, e.entry));
        let entries: Vec<&TemplateEntry> = entries.collect();
        *seen = !entries.is_empty();
        seen.then_some((i, entries))
    };
    let mut pivots = (0..frames.len()).filter_map(followed).peekable();
    let first = || {
        let i = frames.iter().position(|fr| fr.row.is_some())?;
        Some((i, of_row(frames[i].row?).collect()))
    };
    let alone = if pivots.peek().is_none() {
        first()
    } else {
        None
    };
    let mut pivots = pivots.chain(alone).peekable();
    let begin = pivots.peek().map_or(0, |p| p.0);
    let y0 = frames[begin].at;
    let beyond = frames.partition_point(|fr| fr.at < y0 + PERIOD_NS);
    let period = &frames[begin..beyond];
    let scheduled = period.iter().filter(|fr| fr.row.is_some()).count();

    // a frame of the period can be nearer to a slot after the second period
    let slots: Vec<SlotDef> = slots_of(template, 0..3).map(|(s, _)| s).collect();
    let mut best: Option<(Phase, bool)> = None;
    for (i, entries) in pivots {
        let tried = entries.iter().map(|s| {
            // with the first frame in period 0
            let zero = frames[i].at - s.e_ns;
            let a = zero + (y0 - zero).div_euclid(PERIOD_NS) * PERIOD_NS;
            let line = Line { a: f(a), b: 1.0 };
            Phase::new(period, &slots, half_by_row, jitter_ns, line)
        });
        let tried: Vec<Phase> = tried.collect();
        let most = tried.iter().map(|p| p.matched).max();
        let alone = tried.iter().filter(|p| Some(p.matched) == most).count() == 1;
        // of equally good ones the first
        let here = tried.into_iter().min_by(Phase::better_first);
        if let Some(here) = here
            && best
                .as_ref()
                .is_none_or(|(b, _)| here.better_first(b).is_lt())
        {
            let unique = alone && Some(here.matched) == most;
            best = Some((here, unique));
        }
        if best
            .as_ref()
            .is_some_and(|(b, _)| 2 * b.in_time > scheduled)
        {
            break;
        }
    }
    let (line, unique) = best.map_or((Line { a: f(y0), b: 1.0 }, false), |(p, u)| (p.line, u));
    Anchor { line, unique }
}

/// How the frames of the first period fit one place on the table.
struct Phase {
    line: Line,
    /// Frames within the allowed jitter of a slot of their own.
    in_time: usize,
    /// Frames within BAG/2 of a slot of their own. A late frame can make them more at a wrong
    /// place.
    matched: usize,
    /// Widest range of their distances from the slots, ns.
    spread: f64,
}

impl Phase {
    fn new(
        frames: &[FrameIn],
        slots: &[SlotDef],
        half_by_row: &[i64],
        jitter_ns: i64,
        line: Line,
    ) -> Self {
        let mut m = Matcher::new(slots, half_by_row);
        let mut offs = Vec::new();
        let mut take = |m: &mut Matcher, k: u32, at: i64| {
            m.used[k as usize] = true;
            offs.push(f(at) - line.at(f(slots[k as usize].e_ns)));
        };
        // the frames in time first: a frame out of time before one in time would take its slot
        let mut rest = Vec::new();
        for fr in frames {
            let Some(row) = fr.row else {
                continue;
            };
            match m.nearest(row, fr.at, line, Some(jitter_ns)) {
                Some(k) => take(&mut m, k, fr.at),
                None => rest.push((row, fr.at)),
            }
        }
        for (row, at) in rest {
            if let Some(k) = m.nearest(row, at, line, None) {
                take(&mut m, k, at);
            }
        }
        let least = offs.iter().copied().fold(f64::INFINITY, f64::min);
        let greatest = offs.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        Self {
            line,
            in_time: offs.iter().filter(|r| r.abs() <= f(jitter_ns)).count(),
            matched: offs.len(),
            spread: greatest - least,
        }
    }

    /// The order of the places, the best one first.
    fn better_first(&self, other: &Self) -> Ordering {
        let frames = |p: &Self| (p.in_time, p.matched);
        let by_frames = frames(other).cmp(&frames(self));
        by_frames.then(self.spread.total_cmp(&other.spread))
    }
}

/// Nearest unused slot of a row within BAG/2, or a shorter reach, of the predicted time.
struct Matcher<'a> {
    slots: &'a [SlotDef],
    /// Slot indices of each row, in table-time order.
    by_row: Vec<Vec<u32>>,
    half: &'a [i64],
    used: Vec<bool>,
}

impl<'a> Matcher<'a> {
    fn new(slots: &'a [SlotDef], half: &'a [i64]) -> Self {
        let mut by_row = vec![Vec::new(); half.len()];
        for (i, s) in slots.iter().enumerate() {
            if let Some(r) = by_row.get_mut(usize::from(s.row)) {
                r.push(u32::try_from(i).unwrap_or(u32::MAX));
            }
        }
        Self {
            slots,
            by_row,
            half,
            used: vec![false; slots.len()],
        }
    }

    /// The unused slot of `row` nearest to `y` on `line`, within `reach` ns, BAG/2 of the row
    /// when `None`.
    fn nearest(&self, row: u16, y: i64, line: Line, reach: Option<i64>) -> Option<u32> {
        let list = self.by_row.get(usize::from(row))?;
        let half = f(reach.or_else(|| self.half.get(usize::from(row)).copied())?);
        let y = f(y);
        let x = line.x_of(y);
        let pos = list.partition_point(|&s| f(self.slots[s as usize].e_ns) < x);
        let pred = |s: u32| line.at(f(self.slots[s as usize].e_ns));
        let left = list[..pos]
            .iter()
            .rev()
            .take_while(|&&s| y - pred(s) <= half)
            .find(|&&s| !self.used[s as usize])
            .map(|&s| (y - pred(s), s));
        let right = list[pos..]
            .iter()
            .take_while(|&&s| pred(s) - y <= half)
            .find(|&&s| !self.used[s as usize])
            .map(|&s| (pred(s) - y, s));
        match (left, right) {
            (Some(l), Some(r)) => Some(if r.0 < l.0 { r.1 } else { l.1 }),
            (l, r) => l.or(r).map(|(_, s)| s),
        }
    }
}

#[cfg(test)]
mod tests;
