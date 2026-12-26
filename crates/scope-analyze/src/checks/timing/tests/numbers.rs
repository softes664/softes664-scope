// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The sequence numbers across a pause (077): the steps of a number and the frames of captures.
//!
//! A run of the kit's table numbers the frames of every entry, so parts of it are a capture of an
//! End System that went on sending in the pauses. VL 17 has the positions 0, 4, 8, ..., its numbers
//! there are 0, 1, 2, ..., 255, 1, ...

use std::ops::Range;

use super::super::numbers::advanced;
use super::*;
use crate::checks::Inputs;
use crate::checks::placement::placed;
use crate::checks::testkit::{IPV6, Random, Sent, recs, run, sample, with_given, with_tx100};

/// The number of the next frame of a VL, by the text of TOR-TXCAP-077.
fn stepped(number: u8) -> u8 {
    if number == 255 { 1 } else { number + 1 }
}

/// Verifies TOR-TXCAP-077: `k` entries in the pauses advance a number by `k` + 1 steps, never to 0.
#[test]
fn tor_txcap_077_a_number_advances_one_step_more_than_the_entries() {
    for number in 0..=255 {
        let mut want = number;
        for entries in 0..=600 {
            want = stepped(want);
            assert_eq!(advanced(number, entries), want, "{number} {entries}");
            assert_ne!(want, 0);
        }
    }
}

/// Verifies TOR-TXCAP-077 for the largest numbers of entries: 2^63 is 128 above a multiple of 255,
/// 2^64 - 1 is one.
#[test]
fn tor_txcap_077_the_largest_numbers_of_entries_stay_in_range() {
    for number in [0, 1, 126, 127, 128, 254, 255] {
        for (entries, rest) in [(1 << 63, 128), (u64::MAX, 0)] {
            let want = (0..=rest).fold(number, |n, _| stepped(n));
            assert_eq!(advanced(number, entries), want, "{number} {entries}");
        }
    }
}

/// A capture of parts of a run of the kit's table, each frame on the entry it was sent for.
struct Cut {
    /// Its records.
    recs: Vec<Rec>,
    /// The position of the entry of each record.
    positions: Vec<usize>,
    /// The first record after each pause, with a loss.
    marks: Vec<(usize, u32)>,
    /// The number of entries that go by in each pause.
    sizes: Vec<u64>,
}

/// The capture of the `parts` of `sent`, given by the positions of their entries, with a pause
/// between each two.
fn cut_of(sent: &[Sent], parts: &[Range<usize>]) -> Cut {
    let (mut frames, mut positions) = (Vec::new(), Vec::new());
    let (mut marks, mut sizes) = (Vec::new(), Vec::new());
    for part in parts {
        if let Some(last) = positions.last() {
            sizes.push(u64::try_from(part.start - last - 1).unwrap());
            marks.push((positions.len(), 1));
        }
        frames.extend(recs(&sent[part.clone()]));
        positions.extend(part.clone());
    }
    Cut {
        recs: frames,
        positions,
        marks,
        sizes,
    }
}

/// The capture of the `parts` of a run of the kit's table.
fn cut(parts: &[Range<usize>]) -> Cut {
    let periods = parts.last().unwrap().end.div_ceil(4);
    cut_of(&run(&sample(), u32::try_from(periods).unwrap()), parts)
}

impl Cut {
    /// The index of the record on the entry at `position`.
    fn record(&self, position: usize) -> usize {
        self.positions.iter().position(|&p| p == position).unwrap()
    }

    /// The frame on the entry at `position`.
    fn data(&mut self, position: usize) -> &mut Vec<u8> {
        let record = self.record(position);
        &mut self.recs[record].data
    }

    /// The sequence number of the frame on the entry at `position`.
    fn number(&mut self, position: usize) -> &mut u8 {
        self.data(position).last_mut().unwrap()
    }

    /// What `body` makes of the inputs with every frame on its entry.
    fn with<T>(&self, body: impl FnOnce(&Inputs<'_>) -> T) -> T {
        let file = marked_file(&self.recs, &self.marks);
        with_given(&sample(), &file, (self.positions[0], &self.sizes), body)
    }

    /// The lines of 077.
    fn judged(&self) -> Vec<String> {
        self.with(|i| lines(run_with(&[77], REGISTRY, i)))
    }

    /// The line of 077 at the later one of the frames of VL `vl` at the `positions`, whose number
    /// is not `want`, with `entries` of the VL in the pauses between them.
    fn line(&self, vl: &str, positions: (usize, usize), want: u8, entries: u64) -> String {
        let (before, after) = (self.record(positions.0), self.record(positions.1));
        let number = |record: usize| self.recs[record].data.last().unwrap();
        format!(
            "{}VL {vl}: sequence number {} is not {want}: frame {} has {}, TX entries of the VL \
             in the pauses between: {entries}",
            head(77, &self.recs, after),
            number(after),
            before + 1,
            number(before),
        )
    }

    /// Asserts that the only line is [`line`](Cut::line) with these arguments.
    fn fails(&self, vl: &str, positions: (usize, usize), want: u8, entries: u64) {
        let line = self.line(vl, positions, want, entries);
        assert_eq!(self.judged(), [line, "FAIL".to_owned()]);
    }
}

/// The parts of a run with one pause, the frames of VL 17 at the positions 8 and `after` on its two
/// sides.
fn one_pause(after: usize) -> [Range<usize>; 2] {
    [0..10, after - 1..after + 6]
}

/// Verifies TOR-TXCAP-077: a number one more than the entries of the VL in the pause passes, any
/// other fails, for no entry, one and more than 255.
#[test]
fn tor_txcap_077_the_number_grows_by_the_entries_in_the_pause() {
    // The position 8 has the number 2; a run of 255 steps leads from a number above 0 to itself.
    for (after, entries, want) in [
        (12, 0, 3),
        (16, 1, 4),
        (20, 2, 5),
        (4 * 255, 252, 255),
        (4 * 256, 253, 1),
        (4 * 300, 297, 45),
        (4 * 600, 597, 90),
    ] {
        let mut capture = cut(&one_pause(after));
        assert_eq!(*capture.number(after), want, "{after}");
        assert_eq!(capture.judged(), ["PASS"], "{after}");
        // One too many, one too few, one of an old frame, a reset of the End System.
        for wrong in [stepped(want), want - 1, 2, 0] {
            if wrong != want {
                *capture.number(after) = wrong;
                capture.fails("0x0011", (8, after), want, entries);
            }
        }
    }
}

/// Verifies TOR-TXCAP-077: a pause in which no entry went by is one, too.
#[test]
fn tor_txcap_077_a_pause_of_no_entry_is_judged() {
    let mut capture = cut(&[0..10, 10..17]);
    assert_eq!(capture.sizes, [0]);
    assert_eq!(capture.judged(), ["PASS"]);
    *capture.number(12) = 4;
    capture.fails("0x0011", (8, 12), 3, 0);
}

/// Verifies TOR-TXCAP-077: an End System that did not number the entries of the pause fails, but
/// for 255 of them, the limit the requirement states.
#[test]
fn tor_txcap_077_numbers_not_advanced_in_the_pause() {
    for entries in [1, 254, 255, 256, 510] {
        let after = 12 + 4 * entries;
        let mut capture = cut(&one_pause(after));
        *capture.number(after) = 3;
        if entries % 255 == 0 {
            assert_eq!(capture.judged(), ["PASS"], "{entries}");
        } else {
            let want = u8::try_from((2 + entries) % 255 + 1).unwrap();
            let entries = u64::try_from(entries).unwrap();
            capture.fails("0x0011", (8, after), want, entries);
        }
    }
}

/// Verifies TOR-TXCAP-077: a VL without a frame in a segment has the entries of both pauses, and
/// only those of its own entries.
#[test]
fn tor_txcap_077_the_entries_of_all_pauses_between_two_frames_count() {
    // The entries of VL 17 at 12 and 20 went by; the segment between holds the positions 17 to 19.
    let mut capture = cut(&[0..11, 17..20, 22..26]);
    assert_eq!(capture.judged(), ["PASS"]);
    *capture.number(24) = 7;
    capture.fails("0x0011", (8, 24), 6, 2 + 1);
}

/// Verifies TOR-TXCAP-077: an entry of the VL that a frame of no VL or of another one holds lies in
/// no pause and is not counted.
#[test]
fn tor_txcap_077_an_entry_held_by_another_frame_does_not_count() {
    let no_vl = |data: &mut Vec<u8>| data[5] = 0x99;
    let not_ipv4 = |data: &mut Vec<u8>| data[12..14].copy_from_slice(&IPV6);
    // VL 18, with the number of its frame at the position 17.
    let other = |data: &mut Vec<u8>| {
        data[5] = 0x12;
        *data.last_mut().unwrap() = 4;
    };
    for edit in [&no_vl as &dyn Fn(&mut Vec<u8>), &not_ipv4, &other] {
        // The one entry of VL 17 in the middle segment is at 16, those at 12 and 20 went by.
        let mut capture = cut(&[0..11, 14..18, 21..26]);
        edit(capture.data(16));
        // The number the End System gives when it counts the entry at 16.
        assert_eq!(*capture.number(24), 6);
        capture.fails("0x0011", (8, 24), 5, 2);
        *capture.number(24) = 5;
        assert_eq!(capture.judged(), ["PASS"]);
    }
}

/// Verifies TOR-TXCAP-077: the entries of the VL that other frames hold are left out on both sides
/// of the pause, and those before and after the two frames compared do not matter.
#[test]
fn tor_txcap_077_only_the_entries_between_the_two_frames_count() {
    let mut capture = cut(&[0..17, 21..38]);
    for position in [0, 8, 12, 16, 24, 32] {
        capture.data(position)[5] = 0x99;
    }
    // The entry at 20 went by; those at 8, 12, 16 and 24 are held between the frames at 4 and 28.
    capture.fails("0x0011", (4, 28), 3, 1);
    *capture.number(28) = 3;
    assert_eq!(capture.judged(), ["PASS"]);
}

/// Verifies TOR-TXCAP-077: each pause is judged, and a frame against the number found before it, so
/// one wrong step gives one line.
#[test]
fn tor_txcap_077_a_wrong_step_fails_once() {
    let parts = [0..10, 14..22, 30..38, 42..50];
    // The frames of VL 17: 8, 16 and 20, 32 and 36, 44 and 48.
    for (from, before, want, entries) in [(16, 8, 4, 1), (32, 20, 8, 2), (44, 36, 11, 1)] {
        let mut capture = cut(&parts);
        for position in [16, 20, 32, 36, 44, 48] {
            if position >= from {
                *capture.number(position) += 1;
            }
        }
        capture.fails("0x0011", (before, from), want, entries);
    }
}

/// Verifies TOR-TXCAP-077: a wrong step in a segment gives no line.
#[test]
fn tor_txcap_077_a_step_without_a_pause_is_not_judged() {
    let mut capture = cut(&[0..10, 14..26]);
    for position in [4, 20, 24] {
        *capture.number(position) = 100;
    }
    assert_eq!(capture.judged(), ["PASS"]);
}

/// Verifies TOR-TXCAP-077: the first frame of a VL is free, also after a pause.
#[test]
fn tor_txcap_077_the_first_frame_of_a_vl_is_free() {
    let mut capture = cut(&[1..4, 7..12]);
    *capture.number(8) = 200;
    assert_eq!(capture.judged(), ["PASS"]);
}

/// Verifies TOR-TXCAP-077: each VL that fails at a pause has its line, by its own entries.
#[test]
fn tor_txcap_077_each_vl_is_judged_by_its_own_entries() {
    let mut capture = cut(&[0..8, 20..28]);
    for position in [20, 21, 22, 23] {
        *capture.number(position) = 0;
    }
    let want = [
        capture.line("0x0011", (4, 20), 5, 3),
        capture.line("0x0012", (5, 21), 5, 3),
        // Two entries a period.
        capture.line("0x0013", (7, 22), 10, 6),
        "FAIL".to_owned(),
    ];
    assert_eq!(capture.judged(), want);
}

/// Verifies TOR-TXCAP-077: the number is the last byte (TOR-TXCAP-040) of a frame that is cut short
/// too.
#[test]
fn tor_txcap_077_the_number_of_a_short_frame_is_its_last_byte() {
    for len in [14, 21, 59] {
        let mut capture = cut(&one_pause(16));
        capture.data(16).truncate(len);
        // The last byte of an `EtherType` of IPv4 is 0 and must stay.
        if len > 14 {
            *capture.number(16) = 4;
            assert_eq!(capture.judged(), ["PASS"], "{len}");
            *capture.number(16) = 5;
        }
        capture.fails("0x0011", (8, 16), 4, 1);
    }
}

/// Verifies TOR-TXCAP-077 on the placement a run finds.
#[test]
fn tor_txcap_077_the_entries_are_those_of_the_placement_of_the_run() {
    let mut capture = cut(&[1..20, 33..50]);
    let judged = |capture: &Cut| run_lines(&[77], &sample(), &capture.recs, &capture.marks);
    assert_eq!(judged(&capture), ["PASS"]);
    *capture.number(36) = 5;
    let want = capture.line("0x0011", (16, 36), 9, 4);
    assert_eq!(judged(&capture), [want, "FAIL".to_owned()]);
}

/// A number of entries lost before a frame that is not known or below that before the frame of its
/// VL before it, which no placement gives, fails 077.
#[test]
fn a_number_of_lost_entries_that_falls_or_is_not_known_is_not_passed() {
    // The entry of VL 17 at 12 is lost before its frame at 20, that and those at 24 and 28 before
    // its frame at 32.
    let capture = cut(&[0..10, 14..22, 30..38]);
    let (before, record) = (capture.record(20), capture.record(32));
    let with = |changed: usize, lost: Option<u64>| {
        capture.with(|i| {
            let mut inputs = i.clone();
            let passed = &mut inputs.datagrams.passed;
            assert_eq!(
                (passed[before].lost, passed[record].lost),
                (Some(1), Some(3))
            );
            passed[changed].lost = lost;
            lines(run_with(&[77], REGISTRY, &inputs))
        })
    };
    let start = head(77, &capture.recs, record);
    let line =
        format!("{start}VL 0x0011: TX entries of the VL in the pauses before it out of range");
    let want = [line, "FAIL".to_owned()];
    assert_eq!(with(record, Some(0)), want);
    assert_eq!(with(record, None), want);
    assert_eq!(with(before, None), want);
}

/// Verifies TOR-TXCAP-077: a capture without an ES frame gives no line, with losses too.
#[test]
fn tor_txcap_077_no_frame_gives_no_line() {
    let mut other = recs(&run(&sample(), 1));
    for rec in &mut other {
        rec.data[6] = 0;
    }
    assert_eq!(run_lines(&[77], &sample(), &[], &[]), ["PASS"]);
    assert_eq!(run_lines(&[77], &sample(), &other, &[(2, 7)]), ["PASS"]);
}

#[test]
fn tor_txcap_077_the_bench_frames_pass() {
    let found = with_tx100(|i| lines(run_with(&[77], REGISTRY, i)));
    assert_eq!(found, ["PASS"]);
}

/// The VL records of the kit's table a frame can name, with their `vl_id`.
const NAMED: [(usize, u8, &str); 3] = [
    (0, 0x11, "0x0011"),
    (1, 0x12, "0x0012"),
    (2, 0x13, "0x0013"),
];

/// Two consecutive frames of a VL with a pause between them, by the text of TOR-TXCAP-077.
struct Step {
    /// The index of the VL's frame before.
    before: usize,
    /// The index of the frame judged.
    after: usize,
    /// The VL record.
    vl: usize,
    /// The TX entries of the VL in the pauses between, k.
    entries: u64,
    /// The number of these pauses.
    pauses: usize,
    /// The entries of the VL between that a frame of another VL or of none holds.
    foreign: usize,
}

/// The step to the frame of index `after` of `capture`, a part of `sent` whose frames name the VLs
/// `named`; `None` when it has no VL, is the first of its VL or no pause lies before it.
fn step_to(after: usize, capture: &Cut, sent: &[Sent], named: &[Option<usize>]) -> Option<Step> {
    let vl = named[after]?;
    let before = (0..after).rev().find(|&i| named[i] == Some(vl))?;
    let marks = capture.marks.iter().map(|&(first, _)| first);
    let pauses: Vec<usize> = marks.filter(|&f| before < f && f <= after).collect();
    let is_entry = |position: &usize| sent[*position].vl == vl;
    let in_pause = |&first: &usize| {
        let positions = capture.positions[first - 1] + 1..capture.positions[first];
        positions.filter(is_entry).count()
    };
    let entries: usize = pauses.iter().map(in_pause).sum();
    let held = &capture.positions[before + 1..after];
    (!pauses.is_empty()).then_some(Step {
        before,
        after,
        vl,
        entries: u64::try_from(entries).unwrap(),
        pauses: pauses.len(),
        foreign: held.iter().filter(|p| is_entry(p)).count(),
    })
}

/// A capture of one to five segments of `sent` with pauses of up to 1100 entries, one frame of
/// eight naming another VL or none, and the VL records its frames name.
fn random_capture(random: &mut Random, sent: &[Sent]) -> (Cut, Vec<Option<usize>>) {
    let mut below = |n: u32| usize::try_from(random.below(n)).unwrap();
    let mut start = below(4);
    let mut parts = Vec::new();
    for _ in 0..=below(5) {
        let end = start + 1 + below(8);
        parts.push(start..end);
        start = end + if below(4) == 0 { below(1101) } else { below(9) };
    }
    let mut capture = cut_of(sent, &parts);
    let mut named = Vec::new();
    for (rec, &position) in capture.recs.iter_mut().zip(&capture.positions) {
        named.push(match below(24) {
            i @ 0..3 => {
                rec.data[5] = NAMED[i].1;
                Some(NAMED[i].0)
            }
            3 => {
                // A receive VL, one of network B only and one the table does not have.
                rec.data[5] = [0x14, 0x15, 0x99][below(3)];
                None
            }
            4 => {
                rec.data[12..14].copy_from_slice(&IPV6);
                None
            }
            _ => Some(sent[position].vl),
        });
    }
    (capture, named)
}

/// Verifies TOR-TXCAP-077 against its text on random captures: the entries counted pause by pause,
/// the number stepped one by one.
#[test]
fn tor_txcap_077_random_captures_have_the_failures_of_the_text() {
    let sent = run(&sample(), 1200);
    // The steps across a pause, and those with entries in it, with 255 or more, over several
    // pauses, with entries in a pause and another one held by a foreign frame, that fail.
    let mut kinds = [0; 6];
    for seed in 0..5000 {
        let mut random = Random(seed);
        let (mut capture, named) = random_capture(&mut random, &sent);
        let mut want = Vec::new();
        for after in 0..named.len() {
            let Some(step) = step_to(after, &capture, &sent, &named) else {
                continue;
            };
            let number = |i: usize| *capture.recs[i].data.last().unwrap();
            let next = (0..=step.entries).fold(number(step.before), |n, _| stepped(n));
            let drawn = match random.below(6) {
                0 => u8::try_from(random.below(256)).unwrap(),
                1 => number(after),
                _ => next,
            };
            *capture.recs[after].data.last_mut().unwrap() = drawn;
            if drawn != next {
                let positions = [step.before, step.after].map(|i| capture.positions[i]);
                let vl = NAMED[step.vl].2;
                want.push(capture.line(vl, positions.into(), next, step.entries));
            }
            let has_entries = step.entries > 0;
            let kind = [
                true,
                has_entries,
                step.entries >= 255,
                step.pauses > 1,
                has_entries && step.foreign > 0,
                drawn != next,
            ];
            for (count, is_kind) in kinds.iter_mut().zip(kind) {
                *count += usize::from(is_kind);
            }
        }
        want.push(if want.is_empty() { "PASS" } else { "FAIL" }.to_owned());
        let found = capture.with(|i| {
            let placed = placed(i).unwrap();
            // The entries of the steps are counted at these positions.
            for (frame, &position) in placed.frames.iter().zip(&capture.positions) {
                let on = (frame.position, frame.entry.vl);
                let want = (u64::try_from(position).unwrap(), sent[position].vl);
                assert_eq!(on, want, "{seed}");
            }
            lines(run_with(&[77], REGISTRY, i))
        });
        assert_eq!(found, want, "{seed}");
    }
    assert!(kinds.iter().all(|&kind| kind > 500), "{kinds:?}");
}
