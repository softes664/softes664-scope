// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! How the placement of a run ends, by the text of TOR-TXCAP-114, 091, 093, 099, 110 and 112 over
//! all pairs of frames, against random captures: no ES frame, a placement, none taken, or which
//! input error.
//!
//! Not reached: a frame of another `EtherType`, stamps in us, schedules of more than 8 entries a
//! period, more than three segments.

use scope_decode::table::{Entry, NETWORK_A, PortDef, Table, VlDef};

use super::super::schedule::{Schedule, tx_entries};
use super::super::{Placement, PlacementError, Seen, Tolerances};
use super::captures::one_of;
use super::oracle::Text;
use super::*;
use crate::checks::testkit::{
    HOUR_NS, T0_NS, decoded, frame, inputs_of, least_step_ns, marked_capture, rec, sample,
    set_clock,
};
use crate::cli::Net;

/// How the placement of a run ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// The capture has no ES frame.
    NoFrame,
    /// Every ES frame has its entry.
    Placed,
    /// None is taken; the capture has so many pauses.
    NotTaken(usize),
    /// A segment too short, or none long enough (110).
    Short,
    /// A pause too long (112).
    Long,
    /// Two fitting sizes of a pause (099).
    NotUnique,
}

/// Who sent a record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sender {
    /// Another station.
    Other,
    /// The End System, a frame of no VL.
    NoVl,
    /// The End System, a frame of this VL record.
    Vl(usize),
}

/// A record of a random capture.
#[derive(Debug, Clone, Copy)]
struct Record {
    /// Who sent it.
    sender: Sender,
    /// Its stamp, from that of the first entry of the schedule, ns.
    stamp_ns: i64,
    /// The losses marked on it.
    losses: u32,
}

/// A random capture and what it is judged by.
struct Drawn {
    table: Table,
    schedule: Schedule,
    tolerances: Tolerances,
    records: Vec<Record>,
}

/// A table of the VLs `vls` as [`entries_of`] takes them, at 100 Mb/s.
fn table_of(vls: &[(u32, u32)]) -> Table {
    let mut t = sample();
    let (vl, port, entry) = (t.vls[0], t.ports[0], t.entries[0]);
    (t.vls, t.ports) = (Vec::new(), Vec::new());
    for (record, &(bag_us, _)) in (0..).zip(vls) {
        t.vls.push(VlDef {
            vl_id: 17 + record,
            lmax: 107,
            bag_ms: u8::try_from(bag_us / 1000).unwrap(),
            networks: NETWORK_A,
            ..vl
        });
        t.ports.push(PortDef { vl: record, ..port });
    }
    let entries = entries_of(vls).unwrap().into_iter();
    t.entries = entries
        .map(|e| Entry {
            time_us: e.time_us,
            vl: u16::try_from(e.vl).unwrap(),
            ..entry
        })
        .collect();
    decoded(&t).table
}

impl Drawn {
    /// A random capture of up to three segments, their lengths near those TOR-TXCAP-110 asks for.
    fn new(random: &mut Random) -> Drawn {
        let vls = random_vls_from(random, 5, 2);
        let table = table_of(&vls);
        // 40 000 ns and the bytes of each VL on the wire at 80 ns (HLR-CFG-027).
        let j_ns = 40_000 + 80 * (107 + 20) * i64::try_from(vls.len()).unwrap();
        let acc_ns = one_of(random, &[0, 2000, 1_000_000]);
        let t_ppb = one_of(random, &[0, 5000, 100_000]);
        let clock_ns = (j_ns * t_ppb + 999_999_999) / 1_000_000_000;
        let mut drawn = Drawn {
            schedule: Schedule::new(tx_entries(&table, Net::A)),
            table,
            tolerances: Tolerances {
                j_ns,
                ls_ns: j_ns + clock_ns + 2 * acc_ns,
                acc_ns,
                t_ppb,
            },
            records: Vec::new(),
        };
        drawn.send(random);
        if random.below(2) == 0 {
            drawn.come_early(random);
        }
        drawn.surround(random);
        drawn
    }

    /// Adds the frames of the segments, a loss marked on the first of each but the first.
    fn send(&mut self, random: &mut Random) {
        let n = u32::try_from(self.schedule.len()).unwrap();
        let segments = if random.below(30) == 0 {
            0
        } else {
            1 + random.below(3)
        };
        let fast_ppm = one_of(random, &[0, 0, 0, 100, 300, 3000]);
        let (mut position, mut later_ns) = (u64::from(random.below(n)), 0);
        for segment in 0..segments {
            let lengths = [n, n, n + 1, 2 * n, 2 * n + 1, 2 * n + 1, 2 * n + 2, n - 1];
            let frames = one_of(random, &lengths).max(1);
            if segment > 0 {
                let far = one_of(random, &[0, 1, n, 3 * n, 700 * n, 700 * n]);
                position += u64::from(random.below(far + 1));
                if random.below(10) == 0 {
                    later_ns += HOUR_NS;
                }
            }
            for i in 0..frames {
                let e_us = self.schedule.e_us(position).unwrap();
                let mut sender = Sender::Vl(self.schedule.entry(position).unwrap().vl);
                if random.below(200) == 0 {
                    sender = Sender::NoVl;
                }
                self.records.push(Record {
                    sender,
                    stamp_ns: 1000 * e_us - e_us / 1000 * fast_ppm + later_ns,
                    losses: u32::from(segment > 0 && i == 0),
                });
                position += 1;
            }
        }
    }

    /// Moves a frame and those after it so that it comes as soon after an earlier one of its VL as
    /// TOR-TXCAP-091 allows, or 1 ns sooner, unless the stamps would step back.
    fn come_early(&mut self, random: &mut Random) {
        if self.records.is_empty() {
            return;
        }
        let at = random.below(u32::try_from(self.records.len()).unwrap());
        let at = usize::try_from(at).unwrap();
        let Sender::Vl(vl) = self.records[at].sender else {
            return;
        };
        let of_vl = |r: &&Record| r.sender == Sender::Vl(vl);
        let earlier: Vec<&Record> = self.records[..at].iter().filter(of_vl).rev().collect();
        if earlier.is_empty() {
            return;
        }
        let apart = usize::try_from(random.below(2))
            .unwrap()
            .min(earlier.len() - 1);
        let bags_ns = (i64::try_from(apart).unwrap() + 1) * self.table.vls[vl].bag_ns();
        let of = &self.tolerances;
        let least_ns = least_step_ns(bags_ns, of.j_ns, (of.acc_ns, of.t_ppb));
        let due_ns = earlier[apart].stamp_ns + least_ns;
        let by_ns = self.records[at].stamp_ns - due_ns + i64::from(random.below(2));
        let step_ns = self.records[at].stamp_ns - self.records[at - 1].stamp_ns;
        if by_ns <= step_ns {
            for record in &mut self.records[at..] {
                record.stamp_ns -= by_ns;
            }
        }
    }

    /// Puts records of another station before, between and after the frames, some of them with
    /// losses: those of a pause may be marked on such a record in the place of the frame's.
    fn surround(&mut self, random: &mut Random) {
        let mut all = Vec::new();
        let other = |stamp_ns, losses| Record {
            sender: Sender::Other,
            stamp_ns,
            losses,
        };
        let first_ns = self.records.first().map_or(0, |r| r.stamp_ns);
        for _ in 0..random.below(3) {
            all.push(other(first_ns, random.below(2)));
        }
        for (i, frame) in self.records.iter().enumerate() {
            let mut frame = *frame;
            if i == 0 {
                frame.losses = random.below(2);
            } else if frame.losses > 0 && random.below(2) == 0 {
                let both = random.below(2);
                all.push(other(frame.stamp_ns, 1 + random.below(4)));
                frame.losses = both;
            } else if random.below(10) == 0 {
                all.push(other(frame.stamp_ns, 0));
            }
            all.push(frame);
        }
        let last_ns = all.last().map_or(0, |r| r.stamp_ns);
        for _ in 0..random.below(3) {
            all.push(other(last_ns, random.below(2)));
        }
        self.records = all;
    }

    /// The capture in a file.
    fn file(&self) -> Vec<u8> {
        let t = &self.table;
        let recs: Vec<_> = self
            .records
            .iter()
            .map(|r| {
                let of = |port| frame(t, port, &[0; 26], 0, 0, 0);
                let mut data = of(match r.sender {
                    Sender::Vl(vl) => vl,
                    Sender::Other | Sender::NoVl => 0,
                });
                match r.sender {
                    Sender::Other => data[6] = 0,
                    Sender::NoVl => data[5] = 0x99,
                    Sender::Vl(_) => {}
                }
                rec(T0_NS + r.stamp_ns, &data)
            })
            .collect();
        let losses = self.records.iter().map(|r| r.losses).enumerate();
        let marks: Vec<(usize, u32)> = losses.filter(|m| m.1 > 0).collect();
        let mut capture = marked_capture(&recs, &marks);
        let Tolerances { acc_ns, t_ppb, .. } = self.tolerances;
        set_clock(&mut capture, acc_ns, t_ppb);
        capture.bytes()
    }

    /// Whether 091 fails: two frames of a VL, j - i apart among those of the VL, are too close.
    fn is_early(&self) -> bool {
        let t = &self.tolerances;
        let allowance = i128::from(t.j_ns) + 2 * i128::from(t.acc_ns);
        self.table.vls.iter().enumerate().any(|(vl, record)| {
            let of_vl = self.records.iter().filter(|r| r.sender == Sender::Vl(vl));
            let s: Vec<i128> = of_vl.map(|r| i128::from(r.stamp_ns)).collect();
            let bag_ns = i128::from(record.bag_ms) * 1_000_000;
            let is_short = |(i, j): (usize, usize)| {
                let bags = i128::try_from(j - i).unwrap();
                (s[j] - s[i] + allowance) * (1_000_000_000 + 100_000)
                    < bags * bag_ns * (1_000_000_000 - i128::from(t.t_ppb))
            };
            (0..s.len())
                .flat_map(|j| (0..j).map(move |i| (i, j)))
                .any(is_short)
        })
    }

    /// How the placement ends by the text.
    fn kind(&self) -> Kind {
        let is_frame = |i: &usize| self.records[*i].sender != Sender::Other;
        let frames: Vec<usize> = (0..self.records.len()).filter(is_frame).collect();
        if frames.is_empty() {
            return Kind::NoFrame;
        }
        // Per ES frame but the first whether losses are marked after the one before it up to it.
        let after_pause = |w: &[usize]| self.records[w[0] + 1..=w[1]].iter().any(|r| r.losses > 0);
        let mut segments: Vec<Vec<Seen>> = Vec::new();
        for (k, &i) in frames.iter().enumerate() {
            let is_cut = k > 0 && after_pause(&frames[k - 1..=k]);
            if k == 0 || is_cut {
                segments.push(Vec::new());
            }
            segments.last_mut().unwrap().push(Seen {
                vl: match self.records[i].sender {
                    Sender::Vl(vl) => Some(vl),
                    Sender::NoVl | Sender::Other => None,
                },
                stamp_ns: self.records[i].stamp_ns,
                losses_before: u64::from(is_cut),
            });
        }
        let n = self.schedule.len();
        let pauses = segments.len() - 1;
        if self.is_early() {
            let is_left_out = pauses > 0 || frames.len() < 2 * n + 1;
            return if is_left_out {
                Kind::NotTaken(pauses)
            } else {
                Kind::Placed
            };
        }
        if segments.iter().any(|s| s.len() < n) || segments.iter().all(|s| s.len() < 2 * n + 1) {
            return Kind::Short;
        }
        let steps = segments.windows(2);
        let mut steps = steps.map(|w| w[1][0].stamp_ns - w[0].last().unwrap().stamp_ns);
        if steps.any(|step_ns| step_ns > 3_600_000_000_000) {
            return Kind::Long;
        }
        let segments: Vec<&[Seen]> = segments.iter().map(Vec::as_slice).collect();
        let text = Text {
            schedule: &self.schedule,
            segments: &segments,
            tolerances: &self.tolerances,
            drops: true,
            left_out: &[],
        };
        match text.placement() {
            Ok(_) => Kind::Placed,
            Err(()) => Kind::NotUnique,
        }
    }
}

/// How the placement of the run on `drawn` ends.
fn found(drawn: &Drawn) -> Kind {
    match inputs_of(&drawn.table, &drawn.file()).map(|i| i.placement) {
        Ok(Placement::NoFrame) => Kind::NoFrame,
        Ok(Placement::Placed(_)) => Kind::Placed,
        Ok(Placement::NotTaken(pauses)) => Kind::NotTaken(pauses.len()),
        Err(PlacementError::SegmentTooShort { .. } | PlacementError::NoLongSegment { .. }) => {
            Kind::Short
        }
        Err(PlacementError::PauseTooLong { .. }) => Kind::Long,
        Err(PlacementError::NotUnique) => Kind::NotUnique,
        Err(PlacementError::OutOfRange) => panic!("out of range"),
    }
}

/// Verifies TOR-TXCAP-091, 093, 099, 110, 112, 114 against their text on random captures.
#[test]
fn random_captures_end_as_the_text_says() {
    let mut kinds = [0; 7];
    for seed in 0..5000 {
        let drawn = Drawn::new(&mut Random(seed));
        let want = drawn.kind();
        assert_eq!(found(&drawn), want, "{seed}: {:?}", drawn.records);
        let kind = match want {
            Kind::NoFrame => 0,
            Kind::Placed => 1,
            Kind::NotTaken(0) => 2,
            Kind::NotTaken(_) => 3,
            Kind::Short => 4,
            Kind::Long => 5,
            Kind::NotUnique => 6,
        };
        kinds[kind] += 1;
    }
    assert!(kinds.iter().all(|&kind| kind > 50), "{kinds:?}");
}
