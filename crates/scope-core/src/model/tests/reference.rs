// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Frames out of time in whole runs: each frame keeps its own slot and its twin, and only those
//! that are late by the reference of their channel have a warning.

use std::collections::{BTreeMap, BTreeSet};

use super::skew::clock;
use super::*;

/// The allowed jitter of [`three_vls`], ns: 40 us and three frames of 84 bytes at 100 Mb/s.
const JITTER: i64 = 60_160;

/// VL 17 (BAG 4 ms), VL 18 (BAG 8 ms) and VL 19 (BAG 16 ms), one after the other by 1 ms, on
/// `networks`.
pub(super) fn three_vls(networks: u8) -> Table {
    let mut e: Vec<(u32, u16)> = (0..32).map(|k| (k * 4000, 0)).collect();
    e.extend((0..16).map(|k| (1000 + k * 8000, 1)));
    e.extend((0..8).map(|k| (2000 + k * 16000, 2)));
    e.sort_unstable();
    table(
        &[(17, 4, networks), (18, 8, networks), (19, 16, networks)],
        &e,
    )
}

/// The frames of one channel as the table has them, then moved by the test.
#[derive(Clone)]
pub(super) struct Sent {
    pub(super) raw: RawChannel,
    /// VL, number in its VL, period and table entry of each frame of `raw`.
    pub(super) of: Vec<(u16, usize, u32, u16)>,
}

/// `periods` periods of `t` on the network of `src`, its clock `ppm` off the table, without the
/// frames that `keep(period, VL, table time in the run)` drops.
pub(super) fn sent(
    t: &Table,
    periods: u32,
    src: u8,
    ppm: f64,
    keep: impl Fn(u32, u16, i64) -> bool,
) -> Sent {
    let entries: Vec<(u16, &Entry)> = (0u16..).zip(&t.entries).collect();
    let vl_of = |e: &Entry| t.vls[usize::from(e.vl)].vl_id;
    let kept = |p: u32, k: usize| {
        let e = entries[k].1;
        keep(
            p,
            vl_of(e),
            i64::from(p) * PERIOD + i64::from(e.time_us) * 1000,
        )
    };
    let raw = frames_of(t, periods, src, 0, ppm, 0, kept);
    let mut nth: BTreeMap<u16, usize> = BTreeMap::new();
    let mut of = Vec::new();
    for p in 0..periods {
        for (k, &(entry, e)) in entries.iter().enumerate() {
            let n = nth.entry(vl_of(e)).or_default();
            if kept(p, k) {
                of.push((vl_of(e), *n, p, entry));
            }
            *n += 1;
        }
    }
    Sent { raw, of }
}

/// [`sent`] with every frame and a clock that runs as the table.
pub(super) fn whole(t: &Table, periods: u32, src: u8) -> Sent {
    sent(t, periods, src, 0.0, |_, _, _| true)
}

impl Sent {
    /// Moves the frames that `which(VL, number)` names `by` ns later.
    pub(super) fn moved(mut self, by: i64, which: impl Fn(u16, usize) -> bool) -> Self {
        for (stamp, &(vl, nth, ..)) in self.raw.stamps.iter_mut().zip(&self.of) {
            if which(vl, nth) {
                *stamp += by;
            }
        }
        self
    }

    /// Moves frame `nth` of VL `vl` `by` ns later.
    pub(super) fn one(self, vl: u16, nth: usize, by: i64) -> Self {
        self.moved(by, |v, n| (v, n) == (vl, nth))
    }

    /// Without the frames that `left_out(VL, number)` names, which the SNs do not count: the End
    /// System sent nothing in their slots.
    pub(super) fn without(mut self, left_out: impl Fn(u16, usize) -> bool) -> Self {
        let mut sn: BTreeMap<u16, u8> = BTreeMap::new();
        let mut raw = RawChannel::new("eth0", None);
        let src = self.raw.data[self.raw.ranges[0].start + 11];
        let mut of = Vec::new();
        for (&stamp, &frame_of) in self.raw.stamps.iter().zip(&self.of) {
            let (vl, nth, ..) = frame_of;
            if !left_out(vl, nth) {
                let sn = sn.entry(vl).or_default();
                raw.push(stamp, &frame(vl, src, *sn));
                *sn = *sn % 255 + 1;
                of.push(frame_of);
            }
        }
        raw.clock = self.raw.clock.take();
        Self { raw, of }
    }

    /// With the offset of its port clock known, when `known`.
    pub(super) fn clock(mut self, known: bool) -> Self {
        self.raw.clock = known.then(|| clock(0));
        self
    }

    /// The frames in the order of their stamps, as the run has them.
    pub(super) fn in_order(&self) -> Vec<(u16, usize, u32, u16)> {
        let mut order: Vec<usize> = (0..self.of.len()).collect();
        order.sort_by_key(|&i| self.raw.stamps[i]);
        order.into_iter().map(|i| self.of[i]).collect()
    }
}

/// The run of `channels` with table `t` and the number of periods, when known.
pub(super) fn run_of(t: &Table, channels: &[Sent], periods: Option<u32>) -> Run {
    let raw = channels.iter().map(|s| s.raw.clone()).collect();
    let meta = Meta {
        periods,
        ..Meta::default()
    };
    Run::build(meta, Some(t.clone()), raw)
}

/// Asserts that each frame of `channels` is in its own slot, and that the two copies of each
/// frame captured on both networks are twins.
pub(super) fn assert_own_slots(run: &Run, channels: &[Sent], what: &str) {
    let orders: Vec<_> = channels.iter().map(Sent::in_order).collect();
    for (c, order) in orders.iter().enumerate() {
        let ch = &run.channels[c];
        assert_eq!(ch.frames.len(), order.len(), "{what}");
        for (i, (f, &(vl, nth, period, entry))) in (0u32..).zip(ch.frames.iter().zip(order)) {
            let frame = format!("{what}: VL {vl} frame {nth} of channel {c}");
            assert!(f.slot.is_some(), "{frame} has no slot");
            let s = slot(ch, i);
            assert_eq!((s.period, s.entry), (period, entry), "{frame}");
            assert_eq!(s.frame, Some(i), "{frame}");
            assert_eq!(f.late_ns, Some(f.t_ns - s.t_ns), "{frame}");
            let Some(other) = orders.get(1 - c) else {
                continue;
            };
            let copy = other.iter().position(|o| (o.0, o.1) == (vl, nth));
            assert_eq!(f.twin.map(|t| t as usize), copy, "{frame}");
        }
    }
}

/// The frames with a `late` warning, as `(channel, VL, number)`.
pub(super) fn late(run: &Run, channels: &[Sent]) -> BTreeSet<(usize, u16, usize)> {
    let orders: Vec<_> = channels.iter().map(Sent::in_order).collect();
    let of = run.warnings.iter().filter(|w| w.kind == WarningKind::Late);
    let name = |w: &Warning| {
        let c = w.channel.expect("a channel");
        let (vl, nth, ..) = orders[c][w.frame.expect("a frame") as usize];
        (c, vl, nth)
    };
    of.map(name).collect()
}

/// The kinds of warning of `run` beside those of `but`.
pub(super) fn other_kinds(run: &Run, but: &[&str]) -> BTreeSet<&'static str> {
    let keys = run.warnings.iter().map(|w| w.kind.key());
    keys.filter(|k| !but.contains(k)).collect()
}

/// The frames `late` names of every channel.
fn on_each(channels: usize, late: &[(u16, usize)]) -> BTreeSet<(usize, u16, usize)> {
    let of = |c| late.iter().map(move |&(vl, nth)| (c, vl, nth));
    (0..channels).flat_map(of).collect()
}

/// Ways to capture a run: on A only, on both networks with and without the offsets of their port
/// clocks; each with and without the number of periods.
fn captures(periods: u32) -> [(u8, bool, Option<u32>); 6] {
    [
        (0x01, false, None),
        (0x01, false, Some(periods)),
        (0x03, false, None),
        (0x03, false, Some(periods)),
        (0x03, true, None),
        (0x03, true, Some(periods)),
    ]
}

/// Runs `fault` on every network of each of the [`captures`] of 8 periods: every frame keeps its
/// own slot, the frames `late` names are late on each network, and no other warning but those of
/// `but` comes.
fn assert_on_every_capture(
    what: &str,
    fault: impl Fn(Sent) -> Sent,
    late_ones: &[(u16, usize)],
    but: &[&str],
) {
    for (networks, clocks, periods) in captures(8) {
        let t = three_vls(networks);
        let srcs = [SRC_NET_A, SRC_NET_B];
        let srcs = &srcs[..if networks == 0x03 { 2 } else { 1 }];
        let of = |&src: &u8| fault(whole(&t, 8, src)).clock(clocks);
        let channels: Vec<Sent> = srcs.iter().map(of).collect();
        let run = run_of(&t, &channels, periods);
        let what = format!("{what}, networks {networks}, clocks {clocks}, periods {periods:?}");
        assert_own_slots(&run, &channels, &what);
        assert_eq!(
            late(&run, &channels),
            on_each(srcs.len(), late_ones),
            "{what}"
        );
        let but = [&["late"], but].concat();
        assert_eq!(other_kinds(&run, &but), BTreeSet::new(), "{what}");
    }
}

#[test]
fn reference_a_frame_out_of_time_at_the_beginning_is_late_alone() {
    let late = |by| move |s: Sent| s.one(17, 0, by);
    assert_on_every_capture("2.2 ms late", late(2_200_000), &[(17, 0)], &[]);
    assert_on_every_capture("1 ms early", late(-MS), &[], &[]);
    // the first frame of another VL
    let late = |s: Sent| s.one(18, 0, 4_200_000);
    assert_on_every_capture("VL 18 4.2 ms late", late, &[(18, 0)], &[]);
}

#[test]
fn reference_a_late_frame_in_the_first_period_leaves_the_phase() {
    for (vl, nth, by) in [(17, 5, 2_200_000), (17, 0, 2_200_000), (19, 3, 8_200_000)] {
        let fault = |s: Sent| s.one(vl, nth, by);
        let what = format!("VL {vl} frame {nth} late on both");
        assert_on_every_capture(&what, fault, &[(vl, nth)], &[]);
        for (c, clocks) in [(0, false), (1, false), (0, true), (1, true)] {
            let t = three_vls(0x03);
            let mut channels = [SRC_NET_A, SRC_NET_B].map(|src| whole(&t, 8, src).clock(clocks));
            channels[c] = channels[c].clone().one(vl, nth, by);
            let run = run_of(&t, &channels, None);
            let what = format!("VL {vl} frame {nth} late on channel {c}, clocks {clocks}");
            assert_own_slots(&run, &channels, &what);
            assert_eq!(
                late(&run, &channels),
                BTreeSet::from([(c, vl, nth)]),
                "{what}"
            );
            let kinds = other_kinds(&run, &["late", "copy_skew"]);
            assert_eq!(kinds, BTreeSet::new(), "{what}");
        }
    }
}

#[test]
fn reference_a_channel_that_moves_in_the_first_period_keeps_the_phase() {
    // by more than BAG/2 of VL 17, from 40 ms on
    let from = |vl: u16| [10, 5, 3][usize::from(vl - 17)];
    for by in [2_200_000, 6_200_000] {
        let all = |s: Sent| s.moved(by, |vl, nth| nth >= from(vl));
        assert_on_every_capture("the channel", all, &[(17, 10)], &[]);
    }
}

#[test]
fn reference_frames_moved_later_in_the_run() {
    let one = |vl, nth, by| move |s: Sent| s.one(vl, nth, by);
    assert_on_every_capture("held up", one(17, 100, 2_200_000), &[(17, 100)], &[]);
    let overtaken = one(17, 100, 6_000_000);
    assert_on_every_capture("overtaken", overtaken, &[(17, 100)], &["sn_rejected"]);
    assert_on_every_capture("early", one(18, 30, -400_000), &[], &[]);

    let alone = |s: Sent| s.moved(2_200_000, |vl, nth| vl == 17 && nth >= 100);
    let frames: Vec<(u16, usize)> = (100..8 * 32).map(|nth| (17, nth)).collect();
    assert_on_every_capture("one VL", alone, &frames, &[]);

    // from 400 ms on: VL 17 frame 100 comes first
    let from = |vl: u16| [100, 50, 25][usize::from(vl - 17)];
    let all = |s: Sent| s.moved(2 * MS, |vl, nth| nth >= from(vl));
    assert_on_every_capture("the channel", all, &[(17, 100)], &[]);
}

#[test]
fn reference_a_vl_always_out_of_time() {
    let behind = |s: Sent| s.moved(300_000, |vl, _| vl == 18);
    let frames: Vec<(u16, usize)> = (0..8 * 16).map(|nth| (18, nth)).collect();
    assert_on_every_capture("behind", behind, &frames, &[]);
    let ahead = |s: Sent| s.moved(-300_000, |vl, _| vl == 18);
    assert_on_every_capture("ahead", ahead, &[], &[]);
}

#[test]
fn reference_a_vl_always_out_of_time_that_comes_first_leaves_the_others_their_slots() {
    // VL 18 is 2.2 ms behind, more than BAG/2 of VL 17, and the capture begins with it
    let t = three_vls(0x03);
    let of = |src| {
        let s = sent(&t, 8, src, 0.0, |_, vl, at| at >= 4 * MS || vl == 18);
        s.moved(2_200_000, |vl, _| vl == 18)
    };
    let channels = [SRC_NET_A, SRC_NET_B].map(of);
    let run = run_of(&t, &channels, None);
    let frames: Vec<(u16, usize)> = (0..8 * 16).map(|nth| (18, nth)).collect();
    let of_table = |ch: &Channel, i: u32| {
        // the run starts with VL 18, at 1 ms
        let s = slot(ch, i);
        (s.period, s.entry)
    };
    for (ch, s) in run.channels.iter().zip(&channels) {
        for (i, own) in (0u32..).zip(s.in_order()) {
            assert_eq!(
                of_table(ch, i),
                (own.2, own.3),
                "VL {} frame {}",
                own.0,
                own.1
            );
        }
    }
    assert_eq!(late(&run, &channels), on_each(2, &frames));
    assert_eq!(other_kinds(&run, &["late"]), BTreeSet::new());
}

#[test]
fn reference_a_step_does_not_tilt_the_drift_of_the_clock() {
    let t = three_vls(0x01);
    let from = |vl: u16| [100, 50, 25][usize::from(vl - 17)];
    for by in [2 * MS, 50 * MS, -1_500_000] {
        let s = sent(&t, 8, SRC_NET_A, 50.0, |_, _, _| true);
        let channels = [s.moved(by, |vl, nth| nth >= from(vl))];
        let run = run_of(&t, &channels, None);
        assert_own_slots(&run, &channels, &format!("{by} ns"));
        let first: &[(u16, usize)] = if by > 0 { &[(17, 100)] } else { &[] };
        assert_eq!(late(&run, &channels), on_each(1, first), "{by} ns");
        let fit = run.channels[0].fit.expect("a fit");
        assert!(
            (fit.drift_ppm - 50.0).abs() < 0.01,
            "{by} ns: {}",
            fit.drift_ppm
        );
        assert!(fit.spread_ns <= 2, "{by} ns: {}", fit.spread_ns);
    }
}

#[test]
fn reference_a_late_frame_at_the_end_does_not_tilt_a_short_capture() {
    for clocks in [false, true] {
        let t = three_vls(0x03);
        // VL 19 frame 20 is due at 322 ms and the last one of the capture
        let of = |src| {
            let s = sent(&t, 3, src, 0.0, |_, vl, at| {
                at <= 329 * MS && (vl != 19 || at <= 322 * MS)
            });
            s.one(19, 20, 7_900_000).clock(clocks)
        };
        let channels = [SRC_NET_A, SRC_NET_B].map(of);
        let run = run_of(&t, &channels, None);
        assert_own_slots(&run, &channels, "7.9 ms late");
        assert_eq!(late(&run, &channels), on_each(2, &[(19, 20)]));
        assert_eq!(other_kinds(&run, &["late"]), BTreeSet::new());
        for (ch, s) in run.channels.iter().zip(&channels) {
            assert_eq!(ch.frames.len(), s.of.len());
            for slot in ch.vls.iter().flat_map(|r| &r.slots) {
                assert!((slot.t_ns - due(&t, slot)).abs() <= 1_000, "{slot:?}");
            }
        }
    }
}

/// The table time of `slot` from the start of the run, ns.
pub(super) fn due(t: &Table, slot: &Slot) -> i64 {
    let in_period = i64::from(t.entries[usize::from(slot.entry)].time_us) * 1000;
    i64::from(slot.period) * PERIOD + in_period
}

#[test]
fn reference_slots_stay_in_the_order_of_time_when_the_channel_comes_back() {
    for clocks in [false, true] {
        let t = three_vls(0x03);
        // 6 ms later in periods 3 to 5
        let of = |src| {
            let s = whole(&t, 8, src);
            let per = |vl: u16| [32, 16, 8][usize::from(vl - 17)];
            s.moved(6 * MS, |vl, nth| (3..6).contains(&(nth / per(vl))))
                .clock(clocks)
        };
        let channels = [SRC_NET_A, SRC_NET_B].map(of);
        let run = run_of(&t, &channels, None);
        assert_own_slots(&run, &channels, "6 ms later for three periods");
        assert_eq!(late(&run, &channels), on_each(2, &[(17, 96)]));
        // the frames of VL 17 pass each other on the way back
        assert_eq!(other_kinds(&run, &["late", "sn_rejected"]), BTreeSet::new());
        for row in run.channels.iter().flat_map(|ch| &ch.vls) {
            let sorted = row.slots.is_sorted_by_key(|s| s.t_ns);
            assert!(sorted, "VL {}", row.vl_id);
        }
        let by_table = |row: &VlRow| row.slots.is_sorted_by_key(|s| (s.period, s.entry));
        assert!(!run.channels[0].vls.iter().all(by_table));
    }
}

#[test]
fn reference_a_vl_without_a_frame_has_its_slots_at_their_times() {
    let from = |vl: u16| [100, 50, 25][usize::from(vl - 17)];
    for periods in [None, Some(8)] {
        for (silent, key, n) in [
            ([true, true], "missing", 2),
            ([false, true], "copy_missing", 1),
        ] {
            let t = three_vls(0x03);
            let of = |(src, silent): (u8, bool)| {
                let s = sent(&t, 8, src, 0.0, |_, vl, _| !(silent && vl == 19));
                s.moved(2 * MS, |vl, nth| nth >= from(vl))
            };
            let channels = [(SRC_NET_A, silent[0]), (SRC_NET_B, silent[1])].map(of);
            let run = run_of(&t, &channels, periods);
            let what = format!("{key}, periods {periods:?}");
            assert_own_slots(&run, &channels, &what);
            assert_eq!(other_kinds(&run, &["late", key]), BTreeSet::new(), "{what}");
            let empty: Vec<&Warning> = run.warnings.iter().filter(|w| w.slot.is_some()).collect();
            assert_eq!(empty.len(), n * 8 * 8, "{what}");
            for w in empty {
                let ch = &run.channels[w.channel.expect("a channel")];
                let (row, k) = w.slot.expect("a slot");
                let row = &ch.vls[usize::from(row)];
                assert_eq!(row.vl_id, 19, "{what}");
                let s = row.slots[k as usize];
                // the slot of VL 19 at 402 ms is the first one after the move
                let by = if due(&t, &s) >= 402 * MS { 2 * MS } else { 0 };
                assert!((s.t_ns - due(&t, &s) - by).abs() <= 1_000, "{what}: {s:?}");
            }
        }
    }
}

#[test]
fn reference_a_link_lost_for_a_while_leaves_empty_slots_and_the_reference() {
    for gap in [400 * MS, 3_000 * MS] {
        for lost in [[true, true], [false, true], [true, false]] {
            for (clocks, periods) in [(false, None), (true, None), (false, Some(32))] {
                let t = three_vls(0x03);
                let from = 500 * MS;
                let of = |(src, lost): (u8, bool)| {
                    sent(&t, 32, src, 0.0, |_, _, at| {
                        !(lost && (from..from + gap).contains(&at))
                    })
                    .clock(clocks)
                };
                let channels = [(SRC_NET_A, lost[0]), (SRC_NET_B, lost[1])].map(of);
                let run = run_of(&t, &channels, periods);
                let what = format!("{gap} ns on {lost:?}, clocks {clocks}, periods {periods:?}");
                assert_own_slots(&run, &channels, &what);
                let key = if lost == [true, true] {
                    "missing"
                } else {
                    "copy_missing"
                };
                let kinds = other_kinds(&run, &[key, "sn_rejected"]);
                assert_eq!(kinds, BTreeSet::new(), "{what}");
                let all = 32 * t.entries.len();
                let dropped: usize = channels.iter().map(|s| all - s.of.len()).sum();
                let empty = run.warnings.iter().filter(|w| w.kind.key() == key).count();
                assert_eq!(empty, dropped, "{what}");
                for ch in &run.channels {
                    for s in ch.vls.iter().flat_map(|r| &r.slots) {
                        assert_eq!(s.t_ns, due(&t, s), "{what}");
                        assert!(!s.outside, "{what}");
                    }
                }
            }
        }
    }
}

#[test]
fn reference_a_frame_at_the_allowed_jitter_is_not_late() {
    for (by, frames) in [(JITTER, vec![]), (JITTER + 1, vec![(18, 60)])] {
        let fault = |s: Sent| s.one(18, 60, by);
        let t = three_vls(0x01);
        let channels = [fault(whole(&t, 8, SRC_NET_A))];
        let run = run_of(&t, &channels, None);
        assert_eq!(run.allowed_jitter_ns(Net::A), Some(JITTER));
        assert_own_slots(&run, &channels, "at the limit");
        assert_eq!(late(&run, &channels), on_each(1, &frames), "{by} ns");
    }
}

/// Checks that slots left out give each channel of `channels` an empty slot for each frame less
/// than `all`, and nothing else.
fn assert_only_missing(t: &Table, channels: &[Sent], all: usize, periods: Option<u32>, what: &str) {
    let run = run_of(t, channels, periods);
    assert_own_slots(&run, channels, what);
    assert_eq!(late(&run, channels), BTreeSet::new(), "{what}");
    let kinds = other_kinds(&run, &["missing"]);
    assert_eq!(kinds, BTreeSet::new(), "{what}");
    let left_out: usize = channels.iter().map(|s| all - s.of.len()).sum();
    assert_eq!(run.warnings.len(), left_out, "{what}");
    for ch in &run.channels {
        let fit = ch.fit.expect("a fit");
        assert!(fit.drift_ppm.abs() < 1e-6, "{what}: {} ppm", fit.drift_ppm);
        for s in ch.vls.iter().flat_map(|r| &r.slots) {
            assert_eq!(s.t_ns, due(t, s), "{what}");
        }
    }
}

#[test]
fn reference_slots_left_out_are_missing_and_make_no_frame_late() {
    // VL 17 alone, and all VLs; a slot at the beginning, in the middle, several places and 3 s
    let in_3_s = |vl: u16, nth: usize| {
        let per = [32, 16, 8][usize::from(vl - 17)];
        (4 * per..4 * per + 3000 * per / 128).contains(&nth)
    };
    type LeftOut = fn(usize) -> bool;
    let cases: [(&str, LeftOut); 4] = [
        ("slot 1", |n| n == 1),
        ("slot 40", |n| n == 40),
        ("slots 3, 20 to 23 and 50", |n| {
            matches!(n, 3 | 20..=23 | 50)
        }),
        ("every third slot", |n| n % 3 == 1),
    ];
    for (networks, clocks, periods) in captures(32) {
        let t = three_vls(networks);
        let srcs = [SRC_NET_A, SRC_NET_B];
        let srcs = &srcs[..if networks == 0x03 { 2 } else { 1 }];
        for alone in [true, false] {
            let what = format!("alone {alone}, networks {networks}, {clocks}, {periods:?}");
            let check = |name: &str, left_out: &dyn Fn(u16, usize) -> bool| {
                let of = |&src: &u8| {
                    let s = whole(&t, 32, src);
                    s.without(|vl, n| (vl == 17 || !alone) && left_out(vl, n))
                        .clock(clocks)
                };
                let channels: Vec<Sent> = srcs.iter().map(of).collect();
                let all = 32 * t.entries.len();
                assert_only_missing(&t, &channels, all, periods, &format!("{name}, {what}"));
            };
            for (name, left_out) in cases {
                check(name, &|_, n| left_out(n));
            }
            check("3 s", &in_3_s);
        }
    }
}

#[test]
fn reference_a_frame_held_up_by_whole_bags_is_late() {
    for (nth, bags) in [(5, 1), (5, 2), (100, 1), (100, 2)] {
        let held_up = |s: Sent| s.one(17, nth, bags * 4 * MS);
        let what = format!("frame {nth}, {bags} BAGs");
        assert_on_every_capture(&what, held_up, &[(17, nth)], &["sn_rejected"]);
        // on one network, with the phase from the pairs in the first period
        for (c, clocks) in [(0, false), (1, false), (0, true), (1, true)] {
            let t = three_vls(0x03);
            let mut channels = [SRC_NET_A, SRC_NET_B].map(|src| whole(&t, 8, src).clock(clocks));
            channels[c] = held_up(channels[c].clone());
            let run = run_of(&t, &channels, None);
            let what = format!("{what} on channel {c}, clocks {clocks}");
            assert_own_slots(&run, &channels, &what);
            let want = BTreeSet::from([(c, 17, nth)]);
            assert_eq!(late(&run, &channels), want, "{what}");
            let kinds = other_kinds(&run, &["late", "copy_skew", "sn_rejected"]);
            assert_eq!(kinds, BTreeSet::new(), "{what}");
        }
    }
    let four = |s: Sent| {
        (0..4).fold(s, |s, k| {
            let n = 100 + usize::try_from(k).unwrap();
            s.one(17, n, (4 - k) * 4 * MS - 50_000 + k * 10_000)
        })
    };
    let frames: Vec<(u16, usize)> = (100..104).map(|n| (17, n)).collect();
    assert_on_every_capture("four sent together", four, &frames, &[]);
}
