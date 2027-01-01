// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The seeded pairs of captures of the oracle test: a short run of an End System on both networks
//! as the two cards record it, with links cut, frames lost, sent twice, changed or late, a reset,
//! and clock blocks of any distance and width.
//!
//! One pair in three is on a grid: stamps and readings without an error, most frames with a reading
//! at their moment, and steps of just the limits of the texts or 1 ns beside them. Elsewhere the
//! clocks run at any rate they may have and the stamps are off by up to acc.

use scope_decode::table::{ACT_TX, Entry, NETWORK_A, NETWORK_B, Table};

use crate::agent_capture::{AgentCapture, BOOT, Order, Packet, SETUP, Statistics};
use crate::checks::testkit::{self, RECEIVE_VL, Random};
use crate::compare::tests::kit::reword;

/// The most frames of a run.
const MOST_FRAMES: i64 = 60;

/// The host time at the start of a run, ns.
const HOST_START_NS: i64 = 40_000_000_000;

/// The transmit VLs of the table.
const TRANSMIT: [usize; 4] = [0, 1, 2, 4];

/// The interface byte of the source address on network A and B.
const INTERFACES: [u8; 2] = [0x20, 0x40];

/// Another boot of the host than [`BOOT`].
const OTHER_BOOT: &str = "9f3c1f3e-9a27-4d10-8e6b-2f4a7c9d0e13";

/// The limits of 119, 124, 125 and 132 and 1 ns beyond them.
const NEAR_NS: [i64; 6] = [499_974, 499_975, 499_976, 500_024, 500_025, 500_026];

/// A record of a capture.
#[derive(Debug, Clone)]
pub(super) struct Record {
    pub stamp_ns: i64,
    pub data: Vec<u8>,
    /// The losses marked on it.
    pub losses: u32,
}

/// A clock block.
#[derive(Debug, Clone)]
pub(super) struct Reading {
    /// The index of the record it stands before.
    pub before_record: usize,
    pub card_ns: i64,
    pub p_ns: i64,
    pub q_ns: i64,
    pub link_up: bool,
    pub boot: &'static str,
}

impl Reading {
    /// The time of the card and the two of the host, ns.
    pub(super) fn times(&self) -> [i128; 3] {
        [self.card_ns, self.p_ns, self.q_ns].map(i128::from)
    }
}

/// What a capture holds.
#[derive(Debug, Clone)]
pub(super) struct File {
    pub acc_ns: i64,
    pub t_ppb: i64,
    pub records: Vec<Record>,
    pub readings: Vec<Reading>,
    /// The losses behind the last record.
    pub losses_behind: u32,
    pub damaged: u32,
}

impl File {
    /// The losses of the totals.
    pub(super) fn losses(&self) -> u32 {
        self.records.iter().map(|r| r.losses).sum::<u32>() + self.losses_behind
    }

    /// The fields of its set-up line.
    pub(super) fn setup_fields(&self) -> String {
        let fields = SETUP.split_once(' ').unwrap().1;
        fields
            .replace("ns=2000", &format!("ns={}", self.acc_ns))
            .replace("ppb=5000", &format!("ppb={}", self.t_ppb))
    }

    /// The capture that holds this.
    pub(super) fn capture(&self) -> AgentCapture {
        let packets = self.records.iter().map(|r| {
            let mut packet = Packet::at(r.stamp_ns.cast_unsigned(), &r.data);
            if r.losses > 0 {
                packet.mark(r.losses);
            }
            packet
        });
        let mut capture = AgentCapture::new(Order::Little, packets.collect());
        testkit::set_clock(&mut capture, self.acc_ns, self.t_ppb);
        capture.set_totals(self.losses(), self.damaged);
        let clocks = self.readings.iter().map(|r| {
            let [card, before, after] = [r.card_ns, r.p_ns, r.q_ns].map(i64::cast_unsigned);
            let mut clock = Statistics::clock(card, before, after);
            reword(&mut clock, BOOT, r.boot);
            if !r.link_up {
                reword(&mut clock, "link=up", "link=down");
            }
            (r.before_record, clock)
        });
        capture.clocks = clocks.collect();
        capture
    }
}

/// A table and the captures of network A and B.
pub(super) struct Case {
    pub table: Table,
    pub files: [File; 2],
}

/// A number from 0 to `most`.
fn up_to(r: &mut Random, most: i64) -> i64 {
    i64::from(r.below(u32::try_from(most + 1).unwrap()))
}

/// A number from -`most` to `most`.
fn about(r: &mut Random, most: i64) -> i64 {
    up_to(r, 2 * most) - most
}

/// A size from 0 to `most`.
fn up_to_len(r: &mut Random, most: usize) -> usize {
    size(r.below(u32::try_from(most + 1).unwrap()))
}

/// `n` as a size.
fn size(n: impl TryInto<usize, Error: std::fmt::Debug>) -> usize {
    n.try_into().unwrap()
}

/// Whether one of `n` came up.
fn one_in(r: &mut Random, n: u32) -> bool {
    r.below(n) == 0
}

/// One of `from`.
fn pick<T: Copy>(r: &mut Random, from: &[T]) -> T {
    from[index(r, from)]
}

/// An index into `list`, which is not empty.
fn index<T>(r: &mut Random, list: &[T]) -> usize {
    up_to_len(r, list.len() - 1)
}

/// A table of four transmit VLs, each on both networks or on one, and a receive VL on both.
fn table(r: &mut Random) -> Table {
    let mut t = testkit::sample();
    t.vls[RECEIVE_VL].networks = NETWORK_A | NETWORK_B;
    t.entries.clear();
    for (vl, first_us) in TRANSMIT.into_iter().zip((0..).step_by(100)) {
        let both = NETWORK_A | NETWORK_B;
        t.vls[vl].networks = pick(r, &[both, both, both, NETWORK_A, NETWORK_B]);
        t.vls[vl].bag_ms = pick(r, &[1, 1, 2, 16]);
        let step_us = 1000 * usize::from(t.vls[vl].bag_ms);
        t.entries
            .extend((first_us..128_000).step_by(step_us).map(|time_us| Entry {
                time_us,
                vl: u16::try_from(vl).unwrap(),
                action: ACT_TX,
            }));
    }
    t.entries.sort_by_key(|e| e.time_us);
    t
}

/// A frame on the wire of one network.
#[derive(Debug, Clone)]
struct Sent {
    /// When, ns from the start of the run.
    at_ns: i64,
    data: Vec<u8>,
    losses: u32,
}

/// A frame of VL `vl_id` with the sequence number `number` from the End System `user_id` of the
/// table `t` on the network of `interface`.
fn frame(t: &Table, vl_id: u16, interface: u8, content: &[u8], number: u8) -> Vec<u8> {
    let [user_high, user_low] = t.user_id.to_be_bytes();
    let mut data = t.mac_const.to_vec();
    data.extend(vl_id.to_be_bytes());
    data.extend([2, 0, 0, user_high, user_low, interface, 8, 0]);
    data.extend(content);
    data.push(number);
    data
}

/// The time to the next frame, ns.
fn step_ns(r: &mut Random, on_grid: bool) -> i64 {
    if !on_grid {
        let long = if one_in(r, 12) { 90_000_000 } else { 2_500_000 };
        return 60_000 + up_to(r, long);
    }
    let step = if one_in(r, 12) {
        pick(r, &[127_000_000, 254_000_000])
    } else {
        pick(
            r,
            &[499_975, 500_025, 500_025, 500_025, 1_000_050, 2_000_000],
        )
    };
    step + pick(r, &[-1, 0, 0, 1])
}

/// The frames of a right End System on both networks, `lead_ns` after the start of the run.
fn frames(r: &mut Random, t: &Table, on_grid: bool, lead_ns: i64) -> [Vec<Sent>; 2] {
    let count = 2 + up_to(r, MOST_FRAMES - 6);
    let skew_ns = match (one_in(r, 4), on_grid) {
        (true, true) => pick(r, &NEAR_NS) * pick(r, &[-1, 1]),
        (false, true) => pick(r, &[0, 0, 0, 0, 100, -100_000, 250_013]),
        (true, false) => about(r, 700_000),
        (false, false) => about(r, 250_000),
    };
    let reset = one_in(r, 6).then(|| up_to(r, count));
    let from_reset = one_in(r, 3);
    let is_even = on_grid && one_in(r, 4);
    let first = |r: &mut Random| pick(r, &[0, 1, 100, 250, 254]);
    let mut numbers = [0; 5].map(|_| if from_reset { 0 } else { first(r) });
    let mut sent = [Vec::new(), Vec::new()];
    let mut at_ns = lead_ns;
    for i in 0..count {
        if reset == Some(i) {
            numbers = [0; 5];
        }
        // The receive VL too: a frame no End System of this table sends.
        let vl = if one_in(r, 25) {
            RECEIVE_VL
        } else {
            pick(r, &TRANSMIT)
        };
        let content: Vec<u8> = (0..=r.below(6))
            .map(|_| r.next().to_le_bytes()[0])
            .collect();
        let number = numbers[vl];
        numbers[vl] = if number == 255 { 1 } else { number + 1 };
        for (on, interface) in INTERFACES.into_iter().enumerate() {
            let is_sent = t.vls[vl].networks & [NETWORK_A, NETWORK_B][on] != 0;
            if !is_sent {
                continue;
            }
            let late_ns = if on == 0 { 0 } else { skew_ns };
            let jitter_ns = if on_grid { 0 } else { up_to(r, 20_000) };
            sent[on].push(Sent {
                at_ns: at_ns + late_ns + jitter_ns,
                data: frame(t, t.vls[vl].vl_id, interface, &content, number),
                losses: 0,
            });
        }
        // A frame just at the limit of a gap beside it needs all steps of that length.
        at_ns += if is_even {
            500_025
        } else {
            step_ns(r, on_grid)
        };
    }
    sent
}

/// Puts a fault of the End System, or a record of another station, into `sent`, the frames of the
/// network of `interface`.
fn spoil(r: &mut Random, sent: &mut Vec<Sent>, interface: u8, on_grid: bool) {
    if sent.is_empty() {
        return;
    }
    let at = index(r, sent);
    match r.below(9) {
        0 | 1 => _ = sent.remove(at),
        2 => {
            // At one moment, or with the copy on the other network between the two, as near to
            // one as to the other.
            let mut again = sent[at].clone();
            let most_ns = if on_grid { 1000 } else { up_to(r, 300_000) };
            let apart_ns = pick(r, &[0, most_ns]);
            again.at_ns += apart_ns;
            sent[at].at_ns -= apart_ns;
            sent.push(again);
        }
        3 => {
            let byte = index(r, &sent[at].data);
            sent[at].data[byte] ^= 1 << r.below(8);
        }
        4 => {
            let number = *sent[at].data.last().unwrap();
            sent[at].data.push(number);
        }
        5 => {
            let short = 5 + up_to_len(r, 10);
            sent[at].data.truncate(short);
        }
        6 | 7 => {
            let late_ns = match (r.below(3), on_grid) {
                (0, true) => pick(r, &[127_000_000, 254_000_000]) + pick(r, &[-1, 0, 1]),
                (_, true) => pick(r, &NEAR_NS),
                (0, false) => 120_000_000 + up_to(r, 20_000_000),
                (_, false) => up_to(r, 4_000_000),
            };
            sent[at].at_ns += late_ns;
        }
        _ => {
            let mut other = sent[at].clone();
            let interface = pick(r, &[INTERFACES[0] ^ INTERFACES[1] ^ interface, 0x60]);
            // A frame cut short before may end within its addresses.
            if let Some(byte) = other.data.get_mut(11) {
                *byte = interface;
            }
            sent.push(other);
        }
    }
}

/// Cuts the link of the network with the frames `sent` once: those of a while are gone, and the
/// next one has the losses, or `behind` when there is none. One time in two another frame is
/// gone without a loss: the last but one before the gap or the second behind it.
fn cut(r: &mut Random, sent: &mut Vec<Sent>, behind: &mut u32) {
    let losses = 1 + r.below(5);
    let from = if one_in(r, 5) {
        0
    } else {
        up_to_len(r, sent.len())
    };
    let most = sent.len() - from;
    let long = if one_in(r, 10) { most } else { most.min(8) };
    let count = if one_in(r, 10) {
        most
    } else {
        up_to_len(r, long)
    };
    sent.drain(from..from + count);
    match sent.get_mut(from) {
        Some(next) => next.losses += losses,
        None => *behind += losses,
    }
    let near = if one_in(r, 2) {
        from.checked_sub(2)
    } else {
        Some(from + 1)
    };
    if let Some(near) = near.filter(|&near| near < sent.len() && one_in(r, 2)) {
        sent.remove(near);
    }
}

/// The time a clock shows that stood at `start_ns` at the start of the run and is `ppb` fast.
fn clock_ns(start_ns: i64, ppb: i64, at_ns: i64) -> i64 {
    start_ns + at_ns + (at_ns * ppb).div_euclid(1_000_000_000)
}

/// The moments a card is read, ns from the start of the run, `end_ns` its last one.
fn moments(r: &mut Random, sent: &[Sent], on_grid: bool, end_ns: i64) -> Vec<i64> {
    let mut moments = vec![0, end_ns];
    if on_grid {
        let few = one_in(r, 4);
        for frame in sent {
            if !few || one_in(r, 3) {
                moments.push(frame.at_ns.clamp(0, end_ns));
            }
        }
    } else {
        let step_ns = pick(r, &[3_000_000, 20_000_000, 100_000_000, end_ns]);
        let step_ns = step_ns.max(end_ns / 40);
        moments.extend((0..end_ns).step_by(size(step_ns)));
    }
    moments.sort_unstable();
    moments.dedup();
    if one_in(r, 60) {
        moments.truncate(1);
    }
    moments
}

/// The capture of `sent` by a card, the host clock `host_ppb` fast.
fn record(r: &mut Random, sent: &[Sent], on_grid: bool, end_ns: i64, host_ppb: i64) -> File {
    let t_ppb = pick(r, &[0, 5000, 20_000, 100_000]);
    let acc_ns = if on_grid {
        0
    } else {
        pick(r, &[0, 2000, 2000, 60_000, 1_000_000])
    };
    let ppb = if on_grid { 0 } else { about(r, t_ppb) };
    let start_ns = 5_000_000_000 + up_to(r, 1_000_000_000);
    let records = sent.iter().map(|s| Record {
        stamp_ns: clock_ns(start_ns, ppb, s.at_ns) + about(r, acc_ns),
        data: s.data.clone(),
        losses: s.losses,
    });
    let records = records.collect();
    let is_behind = one_in(r, 2);
    let last = moments(r, sent, on_grid, end_ns);
    let readings = last.iter().map(|&at_ns| {
        let is_exact = on_grid && at_ns != 0 && at_ns != end_ns;
        let width_ns = |r: &mut Random| match (is_exact, on_grid) {
            (true, _) => 0,
            (_, true) => pick(r, &[0, 5000]),
            _ => up_to(r, 5000),
        };
        let host_ns = clock_ns(HOST_START_NS, host_ppb, at_ns);
        Reading {
            before_record: sent.partition_point(|s| s.at_ns < at_ns + i64::from(is_behind)),
            card_ns: clock_ns(start_ns, ppb, at_ns),
            p_ns: host_ns - width_ns(r),
            q_ns: host_ns + width_ns(r),
            link_up: !one_in(r, 40),
            boot: BOOT,
        }
    });
    File {
        acc_ns,
        t_ppb,
        readings: readings.collect(),
        records,
        losses_behind: 0,
        damaged: r.below(4),
    }
}

/// Makes `file` one whose clock blocks may be refused: a reading off, another boot, or none.
fn disturb(r: &mut Random, file: &mut File) {
    let at = index(r, &file.readings);
    let by_ns = pick(r, &[-200_000, -11_000, -3000, 3000, 11_000, 200_000]);
    match r.below(5) {
        0 => file.readings.clear(),
        1 => file.readings.iter_mut().for_each(|r| r.boot = OTHER_BOOT),
        2 => file.readings[at].boot = OTHER_BOOT,
        3 => file.readings[at].card_ns += by_ns,
        _ => {
            file.readings[at].p_ns += by_ns;
            file.readings[at].q_ns += by_ns;
        }
    }
}

/// The pair of captures of seed `seed`.
pub(super) fn case(seed: u64) -> Case {
    let mut r = Random(seed);
    let r = &mut r;
    let on_grid = one_in(r, 3);
    let table = table(r);
    // The first and the last frame lie about where the judged ones begin and end.
    let margin = |r: &mut Random| {
        if on_grid {
            // The first and the last reading are 5000 ns wide or not at all.
            pick(r, &NEAR_NS) + pick(r, &[0, 5000, 1_000_000])
        } else {
            300_000 + up_to(r, 3_000_000)
        }
    };
    let lead_ns = margin(r);
    let mut sent = frames(r, &table, on_grid, lead_ns);
    let faults = pick(r, &[0, 0, 0, 1, 1, 2, 4]);
    for _ in 0..faults {
        let on = up_to_len(r, 1);
        spoil(r, &mut sent[on], INTERFACES[on], on_grid);
    }
    let last_ns = sent.iter().flatten().map(|s| s.at_ns).max();
    let end_ns = last_ns.unwrap_or(lead_ns).max(lead_ns) + margin(r);
    let host_ppb = if on_grid { 0 } else { about(r, 50_000) };
    let files = [0, 1].map(|on| {
        let sent = &mut sent[on];
        sent.sort_by_key(|s| s.at_ns);
        let mut behind = 0;
        for _ in 0..pick(r, &[0, 0, 0, 1, 1, 2]) {
            cut(r, sent, &mut behind);
        }
        if one_in(r, 10) {
            // Short losses all the time: the gaps stand so close that a frame is beside several.
            sent.retain(|_| !one_in(r, 5));
            for frame in &mut *sent {
                frame.losses += r.below(2);
            }
        }
        let is_down = one_in(r, 8);
        if is_down {
            let gone = up_to_len(r, sent.len().min(6));
            sent.drain(..gone);
        }
        let mut file = record(r, sent, on_grid, end_ns, host_ppb);
        file.losses_behind = behind;
        file.readings[0].link_up = !is_down;
        if one_in(r, 20) {
            disturb(r, &mut file);
        }
        file
    });
    Case { table, files }
}
