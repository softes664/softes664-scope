// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! 036, 037, 038, 100 and 101 on random captures against a reading of their text that looks back
//! over all frames for each one. It takes what a frame shows from the values the frame was built
//! with and the entries of a pause one by one from the table.

use scope_decode::table::{Entry, NETWORK_A, Table};

use crate::checks::testkit::{self, Random};
use crate::checks::{Inputs, REGISTRY, run_with};
use crate::out::{Place, Results};

/// The checks compared.
const UIDS: [u16; 4] = [36, 37, 38, 101];

/// The `sub_vl` of each port of VL 17, 18 and 19: one value, two and three.
const SUB_VLS: [&[u8]; 3] = [&[0, 0], &[2, 0, 2], &[1, 0, 2]];

/// A frame as it is built.
#[derive(Debug, Clone, Copy)]
struct Built {
    /// Its VL record.
    vl: usize,
    /// The port its addresses and UDP ports are those of.
    port: usize,
    /// Whether its addresses are those of no port instead.
    elsewhere: bool,
    /// Its identification.
    id: u16,
    /// The first byte of its data in the datagram.
    start: usize,
    /// The bytes of its data.
    len: usize,
    /// More fragments set.
    more: bool,
    /// The condition of a fragment it breaks; `None` for a fragment.
    broken: Option<u32>,
    /// The TX entries that go by in the pause before it; `None` without a pause.
    pause: Option<u64>,
}

impl Built {
    /// Whether it is a frame of a VL: its `EtherType` is not the one broken.
    fn has_vl(&self) -> bool {
        self.broken != Some(5)
    }
}

/// A random frame of table `t`: few values of each field, so that they meet.
fn built(t: &Table, random: &mut Random, first: bool) -> Built {
    let mut draw = |n: u32| random.below(n);
    let vl = draw(3) as usize;
    let sub_vl = SUB_VLS[vl][draw(u32::try_from(SUB_VLS[vl].len()).unwrap()) as usize];
    Built {
        vl,
        port: testkit::port_of(t, vl, sub_vl),
        elsewhere: draw(8) == 0,
        id: u16::try_from(draw(5) / 3).unwrap(),
        start: 8 * [0, 0, 0, 0, 1, 1, 2, 2, 3, 4][draw(10) as usize],
        len: [0, 3, 4, 8, 8, 16, 16, 16, 24][draw(9) as usize],
        more: draw(3) > 0,
        broken: (draw(8) == 0).then(|| draw(6)),
        pause: (!first && draw(6) == 0).then(|| u64::from(draw(6))),
    }
}

/// The bytes of `built` on table `t`.
fn bytes(t: &Table, built: &Built) -> Vec<u8> {
    let flags = testkit::flags(built.start, built.more);
    let mut d = testkit::datagram(t, built.port, 0);
    d.resize(built.len, 0);
    let mut data = testkit::frame(t, built.port, &d, built.id, flags, 0);
    if built.elsewhere {
        data[33] = 1;
    }
    match built.broken {
        None => {}
        Some(0) => data[14] = 0x65,
        Some(1) => data[14] = 0x46,
        Some(2) => data[23] = 1,
        Some(3) => data.push(0),
        Some(4) => data.truncate(33),
        Some(_) => data[12] = 0x86,
    }
    data
}

/// What the text says of the frames of a capture.
struct Read<'f> {
    /// The table.
    t: &'f Table,
    /// The frames.
    frames: &'f [Built],
    /// Per frame the VLs of the entries that go by in the pause before it.
    lost: Vec<Vec<usize>>,
    /// Per frame the first frame of its datagram; `None` for a frame in none.
    datagram: Vec<Option<usize>>,
    /// The frames at which 036, then 037 fails.
    fails: [Vec<usize>; 2],
}

impl<'f> Read<'f> {
    /// The datagrams of `frames` of table `t` and where 036 and 037 fail, the first frame on the
    /// first of the TX entries `entries`, given by their VL.
    fn of(t: &'f Table, frames: &'f [Built], entries: &[usize]) -> Read<'f> {
        let mut fails = [Vec::new(), Vec::new()];
        let mut next = 0;
        let mut lost: Vec<Vec<usize>> = Vec::new();
        for f in frames {
            let size = usize::try_from(f.pause.unwrap_or(0)).unwrap();
            let gone = next..next + size;
            lost.push(gone.map(|q| entries[q % entries.len()]).collect());
            next += size + 1;
        }
        let mut datagram: Vec<Option<usize>> = Vec::new();
        for (i, f) in frames.iter().enumerate() {
            if f.broken.is_some() {
                datagram.push(None);
                continue;
            }
            // Ports of one VL have the same addresses here.
            let alike = |k: usize| {
                let g = &frames[k];
                g.broken.is_none() && (g.vl, g.elsewhere, g.id) == (f.vl, f.elsewhere, f.id)
            };
            // The datagram of its key before it, when it is in progress.
            let before = (0..i).rev().find(|&k| alike(k));
            let in_progress = before.and_then(|k| datagram[k]).filter(|&first| {
                let ended = (first..i).any(|k| alike(k) && !frames[k].more);
                let paused = lost[first + 1..=i].iter().any(|vls| vls.contains(&f.vl));
                !ended && !paused
            });
            let mut step_back = false;
            if in_progress.is_some() && f.start > 0 {
                let before = &frames[before.unwrap()];
                step_back = f.start < before.start + before.len;
                datagram.push(in_progress);
            } else {
                if in_progress.is_some() {
                    fails[1].push(i);
                }
                datagram.push(Some(i));
            }
            if step_back || (f.more && (f.len == 0 || f.len % 8 != 0)) {
                fails[0].push(i);
            }
        }
        Read {
            t,
            frames,
            lost,
            datagram,
            fails,
        }
    }

    /// The sub-VL of frame `i` (100).
    fn sub_vl(&self, i: usize) -> Option<u8> {
        let f = &self.frames[i];
        if !f.has_vl() {
            return None;
        }
        let values = SUB_VLS[f.vl];
        if values.iter().all(|v| *v == values[0]) {
            return Some(values[0]);
        }
        let first = self.datagram[i]?;
        let mut of_it = (0..self.frames.len()).filter(|&k| self.datagram[k] == Some(first));
        let offset_0 = &self.frames[of_it.find(|&k| self.frames[k].start == 0)?];
        let named = !offset_0.elsewhere && offset_0.len >= 4;
        named.then(|| self.t.ports[offset_0.port].sub_vl)
    }

    /// The entries of the VL of frame `i` in the pauses between frame `j` and it.
    fn lost_between(&self, j: usize, i: usize) -> usize {
        let vl = self.frames[i].vl;
        let gone = self.lost[j + 1..=i].iter().flatten();
        gone.filter(|v| **v == vl).count()
    }

    /// The frames of the VL of frame `i` before it.
    fn of_the_vl(&self, i: usize) -> impl DoubleEndedIterator<Item = usize> {
        let vl = self.frames[i].vl;
        (0..i).filter(move |&k| self.frames[k].has_vl() && self.frames[k].vl == vl)
    }

    /// Whether 038 fails at frame `i`.
    fn hole(&self, i: usize) -> bool {
        let f = &self.frames[i];
        let first = self.datagram[i];
        let in_it = |k: &usize| first.is_some() && self.datagram[*k] == first;
        let above = (0..i).rev().find(in_it).is_some_and(|k| {
            let before = &self.frames[k];
            f.start > before.start + before.len
        });
        let sub_vl = self.sub_vl(i);
        let mut earlier = self.of_the_vl(i).rev().filter(|&k| {
            sub_vl.is_some() && self.sub_vl(k) == sub_vl && self.lost_between(k, i) == 0
        });
        let before = earlier.next();
        let cut = before.is_some_and(|k| {
            self.datagram[k].is_some() && self.frames[k].more && self.datagram[k] != first
        });
        above || cut || (first == Some(i) && f.start > 0 && before.is_some())
    }

    /// Whether the sub-VL of frame `i` is not the one whose turn it is by the frame of known sub-VL
    /// before it.
    fn out_of_turn(&self, i: usize) -> bool {
        let mut cycle = SUB_VLS[self.frames[i].vl].to_vec();
        cycle.sort_unstable();
        cycle.dedup();
        let known = |k: usize| Some((k, self.sub_vl(k)?));
        let (Some((_, sub_vl)), true) = (known(i), cycle.len() > 1) else {
            return false;
        };
        let Some((j, before)) = self.of_the_vl(i).rev().find_map(known) else {
            return false;
        };
        let between = self.of_the_vl(i).filter(|&k| k > j).count();
        let mut turns = cycle.iter().cycle().skip_while(|v| **v != before);
        let k = 1 + between + self.lost_between(j, i);
        turns.nth(k) != Some(&sub_vl)
    }

    /// Whether 101 fails at frame `i`.
    fn round_robin(&self, i: usize) -> bool {
        // The frames from the last pause at or before it on.
        let segment = (0..=i).rev().find(|&k| self.frames[k].pause.is_some());
        let mut earlier = self.of_the_vl(i).filter(|&k| k >= segment.unwrap_or(0));
        self.out_of_turn(i) && !earlier.any(|k| self.out_of_turn(k))
    }

    /// The frames at which each of [`UIDS`] fails.
    fn failing(&self) -> [Vec<usize>; 4] {
        let at = |fails: &dyn Fn(usize) -> bool| -> Vec<usize> {
            (0..self.frames.len()).filter(|&i| fails(i)).collect()
        };
        let [of_036, of_037] = self.fails.clone();
        let of_038 = at(&|i| self.hole(i));
        [of_036, of_037, of_038, at(&|i| self.round_robin(i))]
    }
}

/// Verifies TOR-TXCAP-036, 037, 038, 100, 101.
#[test]
fn tor_txcap_100_the_sub_vls_and_the_failures_are_those_of_a_quadratic_reading_of_the_text() {
    let mut t = testkit::sample();
    for (vl, sub_vls) in SUB_VLS.iter().enumerate() {
        t = testkit::with_sub_vls(t, vl, sub_vls);
    }
    let on_a = |e: &&Entry| t.vls[usize::from(e.vl)].transmits_on(NETWORK_A);
    let entries = t.entries.iter().filter(on_a);
    let entries: Vec<usize> = entries.map(|e| usize::from(e.vl)).collect();
    assert_eq!(entries, [0, 1, 2, 2]);
    let mut failing = [0; 4];
    for seed in 0..20_000 {
        let mut random = Random(seed);
        let count = 2 + random.below(14);
        let frames = (0..count).map(|k| built(&t, &mut random, k == 0));
        let frames: Vec<Built> = frames.collect();
        let recs = testkit::every_ms(frames.iter().map(|f| bytes(&t, f)));
        let paused = frames.iter().enumerate();
        let pauses: Vec<(usize, u64)> = paused.filter_map(|(i, f)| Some((i, f.pause?))).collect();
        let judge = |i: &Inputs<'_>| {
            let sub_vls = i.datagrams.sub_vls.clone();
            (run_with(&UIDS, REGISTRY, i), sub_vls)
        };
        let (found, sub_vls): (Results, _) = testkit::with_pauses(&t, &recs, &pauses, judge);
        let read = Read::of(&t, &frames, &entries);
        let want: Vec<Option<u8>> = (0..frames.len()).map(|i| read.sub_vl(i)).collect();
        assert_eq!(sub_vls, want, "seed {seed}: {frames:?}");
        for (k, (uid, want)) in UIDS.into_iter().zip(read.failing()).enumerate() {
            let of_uid = found.failures.iter().filter(|f| f.uid == uid);
            let places: Vec<Place> = of_uid.map(|f| f.place).collect();
            let want_at: Vec<Place> = want.iter().map(|&i| testkit::place(&recs, i)).collect();
            assert_eq!(places, want_at, "seed {seed}, {uid}: {frames:?}");
            failing[k] += u32::from(!want_at.is_empty());
        }
    }
    assert!(failing.iter().all(|&n| n > 5000), "{failing:?}");
}
