// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The recordings of the comparison's tests: a table with VLs of both networks and of one, the
//! frames an End System sends by it on both networks, and the capture of each network with a card
//! clock of its own.
//!
//! Every time here is one of the host; [`Recording::capture`] puts it on the clock of the card. A
//! frame with a reading at its moment, by a clock without an error ([`Recording::exact`]), has an
//! interval of one point, its host time, so a test of a limit is a sum of whole numbers.

use scope_decode::table::{Entry, NETWORK_A, NETWORK_B, Table};

use crate::agent_capture::{AgentCapture, COMMENT, Order, Packet, Statistics, Value, set_comment};
use crate::checks::testkit::{self, Sent, T0_NS};
use crate::cli::{Net, Role};
use crate::inputs;
use crate::pcapng::Capture;

/// The VL records of [`table`] sent on both networks.
pub(crate) const BOTH: [usize; 2] = [0, 1];
/// The one sent on network A only.
pub(crate) const A_ONLY: usize = 2;
/// The one sent on network B only.
pub(crate) const B_ONLY: usize = testkit::NETWORK_B_ONLY;

/// The time between the two host times of the first and the last reading, ns.
const READING_NS: i64 = 300;

/// A table of four transmit VLs: 17 and 18 on both networks, with a BAG of 16 and of 32 ms, 19 on
/// A and 21 on B only; and the receive VL 20, whose networks are both too.
pub(crate) fn table() -> Table {
    let mut t = testkit::sample();
    t.vls[1].networks = NETWORK_A | NETWORK_B;
    t.vls[testkit::RECEIVE_VL].networks = NETWORK_A | NETWORK_B;
    for (vl, bag_ms) in [(0, 16), (1, 32)] {
        t.vls[vl].bag_ms = bag_ms;
        let first = t.entries.remove(0);
        let times = (first.time_us..128_000).step_by(1000 * usize::from(bag_ms));
        t.entries
            .extend(times.map(|time_us| Entry { time_us, ..first }));
    }
    t.entries.sort_by_key(|e| e.time_us);
    inputs::table(&testkit::encode(&t)).unwrap()
}

/// The frames of `periods` periods of `t` on network `net`. A frame sent on both networks is the
/// same on both but for its source, whatever goes on one of them only.
pub(crate) fn sent(t: &Table, net: Net, periods: u32) -> Vec<Sent> {
    let mut everywhere = t.clone();
    for vl in &mut everywhere.vls {
        vl.networks = NETWORK_A | NETWORK_B;
    }
    let mut sent = testkit::run_on(&everywhere, net, periods);
    sent.retain(|s| t.vls[s.vl].transmits_on(net.bit()));
    sent
}

/// The first frame of VL record `vl` on network `net`.
pub(crate) fn frame(net: Net, vl: usize) -> Vec<u8> {
    let first = sent(&table(), net, 1).into_iter().find(|s| s.vl == vl);
    first.unwrap().data
}

/// [`frame`] with the sequence number `number`.
pub(crate) fn numbered(net: Net, vl: usize, number: u8) -> Vec<u8> {
    let mut data = frame(net, vl);
    *data.last_mut().unwrap() = number;
    data
}

/// What was recorded on one network.
#[derive(Debug, Clone)]
pub(crate) struct Recording {
    /// The frames in file order: when the first bit was on the wire, ns, and the bytes.
    pub frames: Vec<(i64, Vec<u8>)>,
    /// The host times before and after each reading of the card clock, ns.
    pub readings: Vec<(i64, i64)>,
    /// The time of the card clock at the host time 0, ns.
    pub offset_ns: i64,
    /// How much faster the card clock runs than that of the host, ppb.
    pub rate_ppb: i64,
    /// The accuracy of a stamp the set-up line gives, ns.
    pub acc_ns: i64,
    /// The accuracy of the card clock's rate it gives, ppb.
    pub timebase_ppb: i64,
    /// The losses marked on frames: the index of the frame, from the first on, and their number.
    pub marks: Vec<(usize, u32)>,
    /// The losses behind the last frame, which only the totals count.
    pub losses_behind: u32,
    /// The damaged frames the totals count.
    pub damaged: u32,
    /// The indices of the readings taken with the link down.
    pub down: Vec<usize>,
}

impl Recording {
    /// `frames` and the readings of a run: every 100 ms from 10 ms before the first frame on, and
    /// 10 ms after the last.
    fn of(frames: Vec<(i64, Vec<u8>)>, offset_ns: i64, rate_ppb: i64) -> Recording {
        let from = frames[0].0 - 10_000_000;
        let to = frames.last().unwrap().0 + 10_000_000;
        let times = (from..to).step_by(100_000_000).chain([to]);
        Recording {
            frames,
            readings: times.map(|p| (p, p + READING_NS)).collect(),
            offset_ns,
            rate_ppb,
            acc_ns: 2000,
            timebase_ppb: 20_000,
            marks: Vec::new(),
            losses_behind: 0,
            damaged: 0,
            down: Vec::new(),
        }
    }

    /// No frame, by a clock without an error, from the end of the first reading, `from_ns`, to the
    /// start of the last one, `to_ns`.
    pub(crate) fn exact(from_ns: i64, to_ns: i64) -> Recording {
        Recording {
            frames: Vec::new(),
            readings: vec![(from_ns - READING_NS, from_ns), (to_ns, to_ns + READING_NS)],
            offset_ns: 7_000_000_000,
            rate_ppb: 0,
            acc_ns: 0,
            timebase_ppb: 20_000,
            marks: Vec::new(),
            losses_behind: 0,
            damaged: 0,
            down: Vec::new(),
        }
    }

    /// Adds the frame `data` at `host_ns` and a reading at that moment, which takes no time.
    pub(crate) fn with(self, host_ns: i64, data: &[u8]) -> Recording {
        self.within((host_ns, host_ns), data)
    }

    /// Adds the frame `data` at the first of the host times `reading` and a reading between the
    /// two, which are its interval as long as no other reading is near. The frames are put in the
    /// order of time.
    pub(crate) fn within(mut self, reading: (i64, i64), data: &[u8]) -> Recording {
        self.frames.push((reading.0, data.to_vec()));
        self.frames.sort_by_key(|(at, _)| *at);
        self.readings.push(reading);
        self.readings.sort_unstable();
        self
    }

    /// The time of the card clock at `host_ns`, ns.
    fn card_ns(&self, host_ns: i64) -> u64 {
        let gained = host_ns * self.rate_ppb / 1_000_000_000;
        u64::try_from(host_ns + self.offset_ns + gained).unwrap()
    }

    /// Its capture: each frame stamped without an error, each reading behind the frames before it.
    pub(crate) fn capture(&self) -> AgentCapture {
        let packets = self.frames.iter();
        let packets = packets.map(|(host_ns, data)| Packet::at(self.card_ns(*host_ns), data));
        let mut capture = AgentCapture::new(Order::Little, packets.collect());
        testkit::set_clock(&mut capture, self.acc_ns, self.timebase_ppb);
        for &(at, losses) in &self.marks {
            capture.packets[at].mark(losses);
        }
        let marked: u32 = self.marks.iter().map(|(_, losses)| losses).sum();
        capture.set_totals(marked + self.losses_behind, self.damaged);
        for (i, &(before_ns, after_ns)) in self.readings.iter().enumerate() {
            let card_ns = self.card_ns(before_ns);
            let earlier = capture.packets.iter().rposition(|p| p.stamp < card_ns);
            let [before, after] = [before_ns, after_ns].map(|ns| u64::try_from(ns).unwrap());
            let mut clock = Statistics::clock(card_ns, before, after);
            if self.down.contains(&i) {
                reword(&mut clock, "link=up", "link=down");
            }
            capture.clocks.push((earlier.map_or(0, |i| i + 1), clock));
        }
        capture
    }
}

/// Puts `to` in place of `from` in the comment of the clock block `clock`.
pub(crate) fn reword(clock: &mut Statistics, from: &str, to: &str) {
    let comment = clock.options.iter().find(|o| o.code == COMMENT).unwrap();
    let Value::Bytes(text) = &comment.value else {
        panic!("{comment:?}")
    };
    let text = str::from_utf8(text).unwrap().replace(from, to);
    set_comment(&mut clock.options, &text);
}

/// A table and what was recorded on both networks.
#[derive(Debug, Clone)]
pub(crate) struct Pair {
    pub table: Table,
    pub a: Recording,
    pub b: Recording,
}

impl Pair {
    /// `periods` periods of [`table`], recorded whole on both networks, each frame of B 30 us after
    /// the time of its entry.
    pub(crate) fn right(periods: u32) -> Pair {
        let table = table();
        let frames = |net, late_ns| {
            let sent = sent(&table, net, periods).into_iter();
            sent.map(|s| (s.stamp_ns + late_ns, s.data)).collect()
        };
        let a = Recording::of(frames(Net::A, 0), 5_000_000_000, 10_000);
        let b = Recording::of(frames(Net::B, 30_000), 123_456_789, -8000);
        Pair { table, a, b }
    }

    /// `a` and `b` on [`table`].
    pub(crate) fn of(a: Recording, b: Recording) -> Pair {
        let table = table();
        Pair { table, a, b }
    }

    /// What `body` makes of the decoded files, which a run must take.
    pub(crate) fn with<T>(&self, body: impl FnOnce(&Table, &Capture<'_>, &Capture<'_>) -> T) -> T {
        let table = inputs::table(&testkit::encode(&self.table)).unwrap();
        let [a, b] = [&self.a, &self.b].map(|r| r.capture().bytes());
        let a = inputs::capture(&a, Role::CaptureA, &table).unwrap();
        let b = inputs::capture(&b, Role::CaptureB, &table).unwrap();
        body(&table, &a, &b)
    }
}

#[test]
fn the_kit_sends_each_frame_of_both_networks_twice() {
    let t = table();
    assert_eq!(t.vls[B_ONLY].networks, NETWORK_B);
    let [a, b] = Net::ALL.map(|net| sent(&t, net, 2));
    // Per period 8 frames of VL 17 and 4 of VL 18, 2 of VL 19 on A and 1 of VL 21 on B.
    assert_eq!((a.len(), b.len()), (28, 26));
    let of_both = |sent: &[Sent], byte| -> Vec<Vec<u8>> {
        let of_both = sent.iter().filter(|s| BOTH.contains(&s.vl));
        let frames: Vec<_> = of_both.map(|s| s.data.clone()).collect();
        assert!(frames.iter().all(|data| data[11] == byte));
        let without_source = |data: &Vec<u8>| [&data[..6], &data[12..]].concat();
        frames.iter().map(without_source).collect()
    };
    let frames = of_both(&a, 0x20);
    assert_eq!(frames.len(), 24);
    assert_eq!(frames, of_both(&b, 0x40));
    assert_eq!(a[0].stamp_ns, T0_NS + 1_000_000);
}
