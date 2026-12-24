// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! One frame added just before the first frame of a VL, at the beginning of a capture and after a
//! restart, or the first frame's SN changed: no other frame changes how late it is.

use std::collections::{BTreeMap, BTreeSet};

use super::reference::{Sent, late, run_of, sent, three_vls, whole};
use super::restart::{AFTER, GAP, STOP, joined};
use super::*;

/// The number in its VL of an added frame.
const ADDED: usize = usize::MAX;

/// Where the capture of [`at_the_beginning`] begins, ns: within period 2.
const FROM: i64 = 2 * PERIOD + 10 * MS + 500_000;

/// VL 17 (BAG 2 ms), VL 18 (BAG 32 ms, at 1.5 ms) and VL 19 (BAG 128 ms, at 0.7 ms) on `networks`:
/// half the BAG of VL 19 is a whole number of BAGs of the others, so a phase that far off keeps
/// them in their slots.
fn longest_bag_once(networks: u8) -> Table {
    let mut e: Vec<(u32, u16)> = (0..64).map(|k| (k * 2000, 0)).collect();
    e.extend((0..4).map(|k| (1500 + k * 32_000, 1)));
    e.push((700, 2));
    e.sort_unstable();
    table(
        &[(17, 2, networks), (18, 32, networks), (19, 128, networks)],
        &e,
    )
}

impl Sent {
    /// The first frame of VL `vl` numbered `from` or more: its number, stamp and SN.
    fn first_of(&self, vl: u16, from: usize) -> (usize, i64, u8) {
        let i = self.of.iter().position(|o| o.0 == vl && o.1 >= from);
        let i = i.expect("a frame");
        let sn = self.raw.data[self.raw.ranges[i].end - 1];
        (self.of[i].1, self.raw.stamps[i], sn)
    }

    /// With a frame of VL `vl` and SN `sn` stamped `at`, numbered [`ADDED`].
    fn added(self, at: i64, vl: u16, sn: u8) -> Self {
        let src = self.raw.data[self.raw.ranges[0].start + 11];
        let new = frame(vl, src, sn);
        // `None` is the added frame
        let mut order: Vec<Option<usize>> = (0..self.of.len()).map(Some).collect();
        order.push(None);
        order.sort_by_key(|i| i.map_or(at, |i| self.raw.stamps[i]));
        let mut raw = RawChannel::new(&self.raw.iface, None);
        raw.clock = self.raw.clock;
        let mut of = Vec::new();
        for i in order {
            let (stamp, bytes, frame_of) = i.map_or((at, &new[..], (vl, ADDED, 0, 0)), |i| {
                let bytes = &self.raw.data[self.raw.ranges[i].clone()];
                (self.raw.stamps[i], bytes, self.of[i])
            });
            raw.push(stamp, bytes);
            of.push(frame_of);
        }
        Self { raw, of }
    }

    /// With the SN of frame `nth` of VL `vl` set to `sn`.
    fn with_sn(mut self, vl: u16, nth: usize, sn: u8) -> Self {
        let i = self.of.iter().position(|o| (o.0, o.1) == (vl, nth));
        let end = self.raw.ranges[i.expect("the frame")].end;
        self.raw.data[end - 1] = sn;
        self
    }
}

/// How late each frame of `channels` is in `run` but the added ones, by channel, VL and number.
fn lateness(run: &Run, channels: &[Sent]) -> BTreeMap<(usize, u16, usize), Option<i64>> {
    let mut out = BTreeMap::new();
    for (c, sent) in channels.iter().enumerate() {
        let frames = run.channels[c].frames.iter();
        for (f, (vl, nth, ..)) in frames.zip(sent.in_order()) {
            if nth != ADDED {
                out.insert((c, vl, nth), f.late_ns);
            }
        }
    }
    out
}

/// A fault: what it is, what it does to the frames of a network, and the number of the frame it
/// changes in its VL.
type Fault = (String, Box<dyn Fn(Sent) -> Sent>, usize);

/// The faults tried on VL `vl` (BAG `bag`, ns) whose first frame is `(number, stamp, SN)`.
fn faults(vl: u16, bag: i64, first: (usize, i64, u8)) -> Vec<Fault> {
    let (nth, at, sn) = first;
    let before = if sn <= 1 { 255 } else { sn - 1 };
    let mut out: Vec<Fault> = Vec::new();
    for (by, sn) in [
        (bag, before),
        (2 * MS, before),
        (300_000, before),
        (bag, sn),
        (bag / 2, sn),
        (300_000, sn),
        (2 * MS, 0),
        (MS, 100),
    ] {
        let what = format!("VL {vl}: SN {sn} added {by} ns before its first frame");
        out.push((
            what,
            Box::new(move |s: Sent| s.added(at - by, vl, sn)),
            ADDED,
        ));
    }
    for sn in [sn % 255 + 1, before, 100] {
        let what = format!("VL {vl}: SN {sn} in its first frame");
        out.push((what, Box::new(move |s: Sent| s.with_sn(vl, nth, sn)), nth));
    }
    out
}

/// Asserts for each table, capture and fault on VL 17, 18 and 19 that only the frame of the fault
/// can be late and that the other frames are as late as without it. `base(table, network)` gives
/// the frames of a network; the faults are at the first frames numbered `from` or more.
fn assert_late_alone(from: usize, base: impl Fn(&Table, u8) -> Sent) {
    let tables: [fn(u8) -> Table; 2] = [three_vls, longest_bag_once];
    for (k, table) in tables.iter().enumerate() {
        for (networks, clocks) in [(0x01, false), (0x03, false), (0x03, true)] {
            let t = table(networks);
            let srcs = [SRC_NET_A, SRC_NET_B];
            let srcs = &srcs[..if networks == 0x03 { 2 } else { 1 }];
            let clean: Vec<Sent> = srcs.iter().map(|&s| base(&t, s).clock(clocks)).collect();
            let want = lateness(&run_of(&t, &clean, None), &clean);
            for (r, vl) in [17, 18, 19].into_iter().enumerate() {
                let bag = i64::from(t.vls[r].bag_ms) * MS;
                for (what, fault, nth) in faults(vl, bag, clean[0].first_of(vl, from)) {
                    for on in [0b01, 0b10, 0b11]
                        .into_iter()
                        .filter(|on| on >> srcs.len() == 0)
                    {
                        let faulty: Vec<Sent> = (0..srcs.len())
                            .map(|c| {
                                let sent = clean[c].clone();
                                if on >> c & 1 == 1 { fault(sent) } else { sent }
                            })
                            .collect();
                        let run = run_of(&t, &faulty, None);
                        let what = format!(
                            "table {k}, networks {networks}, clocks {clocks}, on {on:b}, {what}"
                        );
                        let got = lateness(&run, &faulty);
                        let other =
                            |&(_, v, n): &(usize, u16, usize)| (v, n) != (vl, nth) && n != ADDED;
                        let changed: Vec<_> = want
                            .iter()
                            .filter(|(k, late)| other(k) && got.get(k) != Some(late))
                            .map(|(k, late)| (*k, *late, got.get(k).copied().flatten()))
                            .collect();
                        assert_eq!(changed, vec![], "{what}");
                        let late: BTreeSet<_> =
                            late(&run, &faulty).into_iter().filter(other).collect();
                        assert_eq!(late, BTreeSet::new(), "{what}");
                    }
                }
            }
        }
    }
}

#[test]
fn first_frames_one_added_or_renumbered_at_the_beginning_of_a_capture_is_late_alone() {
    assert_late_alone(0, |t, src| sent(t, 8, src, 0.0, |_, _, at| at >= FROM));
}

#[test]
fn first_frames_one_added_or_renumbered_after_a_restart_is_late_alone() {
    assert_late_alone(AFTER, |t, src| {
        let before = sent(t, 6, src, 0.0, |_, _, at| at < STOP);
        joined(&[(0, before), (STOP + GAP, whole(t, 4, src))], &[6, 4])
    });
}

#[test]
fn first_frames_one_added_on_one_network_after_a_restart_leaves_the_parts_together() {
    // without the offsets of the port clocks the parts of both networks belong together by their
    // starts
    let t = three_vls(0x03);
    let base = |src: u8| {
        let before = sent(&t, 6, src, 0.0, |_, _, at| at < STOP);
        joined(&[(0, before), (STOP + GAP, whole(&t, 4, src))], &[6, 4])
    };
    let clean = [base(SRC_NET_A), base(SRC_NET_B)];
    for (r, vl) in [17, 18, 19].into_iter().enumerate() {
        let bag = i64::from(t.vls[r].bag_ms) * MS;
        let (_, at, sn) = clean[0].first_of(vl, AFTER);
        for (by, sn) in [(bag, sn), (bag / 2, sn), (300_000, sn), (bag, sn + 1)] {
            for c in 0..2 {
                let mut channels = clean.clone();
                channels[c] = channels[c].clone().added(at - by, vl, sn);
                let run = run_of(&t, &channels, None);
                let what = format!("VL {vl}: SN {sn} added {by} ns before its first frame on {c}");
                let ambiguous = run
                    .warnings
                    .iter()
                    .filter(|w| w.kind == WarningKind::PhaseAmbiguous);
                assert_eq!(ambiguous.count(), 0, "{what}");
                let order = channels[c].in_order();
                let frames = run.channels[c].frames.iter().zip(&order);
                let alone = frames.filter(|(f, o)| o.1 != ADDED && f.twin.is_none());
                assert_eq!(alone.count(), 0, "{what}");
            }
        }
    }
}
