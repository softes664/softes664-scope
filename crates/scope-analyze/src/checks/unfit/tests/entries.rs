// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! What is said of a placement that is told: captures worked by hand for each rule, and seeded ones
//! against the texts.

use scope_decode::table::{PERIOD_US, Table};

use super::super::super::pauses::{ClockMap, Point, Schedule, Seen, tx_entries};
use super::super::entries::{Entries, Stretch};
use super::super::told::{FramePlace, Told, told};
use super::lines::{Lines, Said, by_text};
use super::told::{
    Frame, LS_NS, NS_PER_MS, TOLERANCES, TWO, Vl, entries_told, in_time, late, over_all_stamps,
    seeded_frames, seeded_vls, seen, sendings, table,
};
use crate::checks::testkit::{Random, T0_NS};
use crate::checks::tolerances::Tolerances;
use crate::cli::Net;
use crate::out::{Stamp, or_none};
use crate::pcapng::Resolution;

/// The frames `frames` as the program takes them, each of `marks` with a loss marked on it or on a
/// record between it and the ES frame before it.
fn marked(frames: &[Frame], marks: &[usize]) -> Vec<Seen> {
    let mut seen = seen(frames);
    for &frame in marks {
        seen[frame].losses_before = 1;
    }
    seen
}

/// The entries of `frames` on `table`, whose schedule is `schedule`, in the placement `told`.
fn entries(table: &Table, schedule: &Schedule, frames: &[Seen], told: &Told) -> Entries {
    Entries::of(table, schedule, frames, told, Resolution::Nanos).unwrap()
}

/// The lines of `found`, as the result file has them: those of the frames, then for each stretch
/// `lost`, `missing` or `shared` with its period, entry, number and moment.
fn shown(found: &Entries) -> Vec<String> {
    let frame = |named: &Option<_>| match named {
        None => "stray".to_owned(),
        Some(super::super::entries::Named {
            period,
            entry,
            delay_ns,
            ..
        }) => format!("{period} {entry} {delay_ns}"),
    };
    let mut lines: Vec<String> = found.frames.iter().map(frame).collect();
    lines.extend(stretches(found));
    lines
}

/// Those of the stretches alone.
fn stretches(found: &Entries) -> Vec<String> {
    let lists = [
        ("lost", &found.lost),
        ("missing", &found.missing),
        ("shared", &found.shared),
    ];
    let line = |word: &str, found: &Stretch| {
        let (period, entry, count) = (found.period, found.entry, found.count);
        format!(
            "{word} {period} {entry} {count} {}",
            or_none(found.at.as_ref())
        )
    };
    let lines = lists
        .into_iter()
        .flat_map(|(word, all)| all.iter().map(move |found| line(word, found)));
    lines.collect()
}

/// What is said of `frames` with `marks` on a table of `vls`, for which a placement is told.
#[track_caller]
fn said_of(vls: &[Vl], frames: &[Frame], marks: &[usize]) -> Entries {
    let table = table(vls);
    let schedule = Schedule::new(tx_entries(&table, Net::A));
    let frames = marked(frames, marks);
    let told = told(&table, Net::A, &schedule, &frames, &TOLERANCES).unwrap();
    entries(&table, &schedule, &frames, &told)
}

/// The capture of 12 frames of [`TWO`], without a delay: their VLs are 0, 1, 1 and so on, their
/// entries at 0, 10, 74, 128, 138, 202, 256, 266, 330, 384, 394 and 458 ms, and its stamps are
/// these times after 1 s.
fn twelve() -> Vec<Frame> {
    in_time(&TWO, 0, 12)
}

/// A frame of VL 1 stamped `ms` after the time 0 of the entries.
fn of_vl_1(ms: i64) -> Frame {
    (Some(1), T0_NS + ms * NS_PER_MS)
}

/// Verifies TOR-TXCAP-148: each frame has the period and the index of its entry and its delay.
#[test]
fn tor_txcap_148_each_frame_has_its_entry_and_a_frame_of_no_vl_none() {
    let mut frames = late(twelve(), &[3], LS_NS);
    frames[5].0 = None;
    let found = said_of(&TWO, &frames, &[]);
    let want = [
        "0 0 0",
        "0 1 0",
        "0 2 0",
        "1 0 100000",
        "1 1 0",
        "stray",
        "2 0 0",
        "2 1 0",
        "2 2 0",
        "3 0 0",
        "3 1 0",
        "3 2 0",
        "missing 1 2 1 1.202000000",
    ];
    assert_eq!(shown(&found), want);
    assert_eq!(found.openings, 1);
    // One frame above a line of the rate 0 on which the first and the last lie.
    assert_eq!(found.map.rate_hundredths(), 0);
    assert_eq!(found.map.spread().ceil_ns(), LS_NS.into());
}

/// Verifies TOR-TXCAP-148: with a repeat of 64 ms a capture that begins in the second part of the
/// period counts from the first one: its first entry is at 64 ms, that of the index 2.
#[test]
fn tor_txcap_148_the_earliest_entry_lies_in_the_first_repeat() {
    let vls = [(64, 0), (64, 10_000)];
    let found = said_of(&vls, &in_time(&vls, 2, 10), &[]);
    assert_eq!(found.openings, 2);
    let want = [
        "0 0 0", "0 1 0", "0 2 0", "0 3 0", "1 0 0", "1 1 0", "1 2 0", "1 3 0", "2 0 0", "2 1 0",
    ];
    assert_eq!(shown(&found), want);
    let found = said_of(&vls, &in_time(&vls, 3, 10), &[]);
    assert_eq!(shown(&found)[..3], ["0 1 0", "0 2 0", "0 3 0"]);
}

/// The line of the frame of the index 4, of VL 1 and its entry at 138 ms, when it is stamped `ms`
/// after the time 0 and `more` is in the capture too, and those of the stretches. Without a frame
/// at 202 ms when that `is_missing`.
fn fifth(ms: i64, more: Option<Frame>, is_missing: bool) -> Vec<String> {
    let mut frames = twelve();
    if is_missing {
        frames.remove(5);
    }
    let out = of_vl_1(ms);
    frames[4] = out;
    frames.extend(more);
    frames.sort_by_key(|frame| frame.1);
    let at = frames.iter().position(|frame| *frame == out).unwrap();
    let lines = shown(&said_of(&TWO, &frames, &[]));
    let mut found = vec![lines[at].clone()];
    found.extend_from_slice(&lines[frames.len()..]);
    found
}

/// Verifies TOR-TXCAP-151: a frame out of range has the entry beside it that has no frame in range,
/// also when the other one, which has one, is nearer; that entry is then not one without a frame.
#[test]
fn tor_txcap_151_the_entry_without_a_frame_is_taken() {
    // 202 ms has a frame, 24 ms away.
    assert_eq!(fifth(178, None, false), ["1 1 40000000"]);
    // 74 ms has one, 24 ms away.
    assert_eq!(fifth(98, None, false), ["1 1 -40000000"]);
}

/// Verifies TOR-TXCAP-151: when neither entry has a frame in range the nearer one is taken. The
/// other is one without a frame.
#[test]
fn tor_txcap_151_of_two_entries_without_a_frame_the_nearer_is_taken() {
    let after = ["1 2 -24000000", "missing 1 1 1 1.138000000"];
    assert_eq!(fifth(178, None, true), after);
    let before = ["1 1 30000000", "missing 1 2 1 1.202000000"];
    assert_eq!(fifth(168, None, true), before);
    // 32 ms from both: the earlier.
    let equal = ["1 1 32000000", "missing 1 2 1 1.202000000"];
    assert_eq!(fifth(170, None, true), equal);
    let one_ns_later = {
        let mut frames = twelve();
        frames.remove(5);
        frames[4] = (Some(1), T0_NS + 170 * NS_PER_MS + 1);
        shown(&said_of(&TWO, &frames, &[]))[4].clone()
    };
    assert_eq!(one_ns_later, "1 2 -31999999");
}

/// Verifies TOR-TXCAP-151 and 149: when both have a frame in range the nearer one is taken, at the
/// same distance the earlier. The entry has one frame in range all the same.
#[test]
fn tor_txcap_151_of_two_entries_with_a_frame_the_nearer_is_taken() {
    let more = |ms: i64| {
        let mut frames = twelve();
        frames.insert(3, of_vl_1(ms));
        let lines = shown(&said_of(&TWO, &frames, &[]));
        assert_eq!(lines.len(), 13, "{lines:?}");
        lines[3].clone()
    };
    assert_eq!(more(100), "0 2 26000000");
    assert_eq!(more(106), "0 2 32000000");
    assert_eq!(more(110), "1 1 -28000000");
}

/// Verifies TOR-TXCAP-151 and 148: the entries go on before the first and after the last frame of
/// the capture. The periods count from the earliest entry of a frame, also of one out of range.
/// Nothing is said of the entry at 0 ms, before that of the first frame in range, nor of that at
/// 458 ms, after that of the last.
#[test]
fn tor_txcap_151_an_entry_before_the_first_and_after_the_last_frame_can_be_named() {
    let mut frames = twelve();
    // 5 ms before its entry; then 70 ms, which is 58 ms after the one before.
    frames[0].1 -= 5 * NS_PER_MS;
    let lines = shown(&said_of(&TWO, &frames, &[]));
    assert_eq!(lines[..2], ["0 0 -5000000", "0 1 0"]);
    frames[0].1 -= 65 * NS_PER_MS;
    let lines = shown(&said_of(&TWO, &frames, &[]));
    assert_eq!(lines[..4], ["0 0 58000000", "1 1 0", "1 2 0", "2 0 0"]);
    assert_eq!(lines.len(), 12);
    // 40 ms after its entry at 458 ms, 24 ms before that at 522 ms.
    let lines = shown(&said_of(&TWO, &late(twelve(), &[11], 40 * NS_PER_MS), &[]));
    assert_eq!(lines[10..], ["3 1 0", "4 1 -24000000"]);
}

/// Verifies TOR-TXCAP-148 and 151: a delay is rounded up, a distance away from 0. By hand: the last
/// frame, at 458 ms, is 1 ns late, so the line of the first and the last one rises above the
/// entries by 1 ns in 458 ms, and the frame at 394 ms has the delay 0. The moment of an entry at e
/// ms is (394 - e) / 458 ns before that of the rate 0, for 138 ms 0.56 ns.
#[test]
fn tor_txcap_151_a_distance_is_rounded_away_from_0() {
    let frames = late(twelve(), &[11], 1);
    let by = |ms: i64| {
        let found = said_of(&TWO, &late(frames.clone(), &[4], ms * NS_PER_MS), &[]);
        // 10^9 / (458 x 10^6) ppb.
        assert_eq!(found.map.rate_hundredths(), 218);
        assert_eq!(found.map.spread().ceil_ns(), 1);
        shown(&found)
    };
    let lines = by(40);
    // 40 000 000.56 ns.
    assert_eq!(lines[4], "1 1 40000001");
    assert_eq!(lines[9..], ["3 0 1", "3 1 0", "3 2 1"]);
    // -39 999 999.44 ns.
    assert_eq!(by(-40)[4], "1 1 -40000000");
}

/// Verifies TOR-TXCAP-149: a loss marked between the frames in range around an entry without a
/// frame makes it a lost one, a loss anywhere else does not.
#[test]
fn tor_txcap_149_a_loss_marked_there_makes_an_entry_a_lost_one() {
    let mut frames = twelve();
    frames.remove(4);
    let with = |marks: &[usize]| stretches(&said_of(&TWO, &frames, marks));
    // The frame of the index 3 is that before the gap, 4 the one after it.
    let missing = ["missing 1 1 1 1.138000000"];
    assert_eq!(with(&[]), missing);
    assert_eq!(with(&[4]), ["lost 1 1 1 1.138000000"]);
    assert_eq!(with(&[0, 3, 5]), missing);
    // A loss alone, without an entry, has no line.
    assert_eq!(stretches(&said_of(&TWO, &twelve(), &[4])), [""; 0]);
}

/// Verifies TOR-TXCAP-149: the losses are those from one frame in range to the next, whatever lies
/// between: a frame out of range, one of no VL.
#[test]
fn tor_txcap_149_the_frames_around_an_entry_are_those_in_range() {
    let mut frames = in_time(&TWO, 0, 16);
    // The entries at 138 and 256 ms have no frame; that at 202 ms is named by one 5 ms late.
    frames[5].1 += 5 * NS_PER_MS;
    frames.remove(6);
    frames.remove(4);
    let with = |frames: &[Frame], marks: &[usize]| stretches(&said_of(&TWO, frames, marks));
    let both = |word: &str| {
        [
            format!("{word} 1 1 1 1.138000000"),
            format!("{word} 2 0 1 1.256000000"),
        ]
    };
    assert_eq!(with(&frames, &[]), both("missing"));
    assert_eq!(with(&frames, &[4]), both("lost"));
    assert_eq!(with(&frames, &[5]), both("lost"));
    assert_eq!(with(&frames, &[3, 6]), both("missing"));
    // Of no VL it names no entry, so the three are one stretch.
    frames[4].0 = None;
    assert_eq!(with(&frames, &[4]), ["lost 1 1 3 1.138000000"]);
}

/// Verifies TOR-TXCAP-149: entries that follow each other over the end of a period are one stretch.
#[test]
fn tor_txcap_149_a_stretch_goes_on_over_the_end_of_a_period() {
    let mut frames = in_time(&TWO, 0, 16);
    frames.drain(5..8);
    let lines = stretches(&said_of(&TWO, &frames, &[]));
    assert_eq!(lines, ["missing 1 2 3 1.202000000"]);
}

/// Verifies TOR-TXCAP-149: a silence of 10 min has one line; its entries are 4687 periods of 2.
#[test]
fn tor_txcap_149_a_long_silence_is_one_line() {
    let vls = [(128, 0), (128, 10_000)];
    let mut frames = in_time(&vls, 0, 16);
    for frame in &mut frames[8..] {
        frame.1 += 4687 * 128 * NS_PER_MS;
    }
    let found = said_of(&vls, &frames, &[8]);
    assert_eq!(shown(&found)[8], "4691 0 0");
    assert_eq!(stretches(&found), ["lost 4 0 9374 1.512000000"]);
}

/// Verifies TOR-TXCAP-149: the entries of a silence are counted, not gone through: here one of 10^6
/// hours, 3.6 x 10^9 s, with 28 125 000 000 periods of 3 entries. The clocks allow no placement
/// to be told over it, so this one is given.
#[test]
fn tor_txcap_149_the_entries_of_a_silence_are_not_gone_through() {
    let periods = 28_125_000_000;
    let table = table(&TWO);
    let schedule = Schedule::new(tx_entries(&table, Net::A));
    // Three frames, the silence, then the first of the next period.
    let positions = [0, 1, 2, 3 * (periods + 1)];
    let e_us = positions.map(|position| schedule.e_us(position).unwrap());
    let points = e_us.map(|e_us| Point {
        e_us,
        s_ns: 1000 * e_us,
    });
    let of_vls = [0, 1, 1, 0].map(Some);
    let frames: Vec<Frame> = of_vls
        .into_iter()
        .zip(points.map(|point| point.s_ns))
        .collect();
    let told = Told {
        places: positions.map(FramePlace::InRange).to_vec(),
        map: ClockMap::within(points, &TOLERANCES.rate_bounds()).unwrap(),
    };
    let found = entries(&table, &schedule, &marked(&frames, &[]), &told);
    let want = format!("missing 1 0 {} 0.128000000", 3 * periods);
    assert_eq!(stretches(&found), [want]);
    let last = format!("{} 0 0", periods + 1);
    assert_eq!(shown(&found)[3], last);
}

/// Verifies TOR-TXCAP-151 and 149: a frame out of range just before the largest stamp there is
/// (106) has its entry, and the silence before it one line. The clocks allow no placement to be
/// told over it, so this one is given.
#[test]
fn tor_txcap_151_the_largest_stamps_have_their_entries() {
    let table = table(&TWO);
    let schedule = Schedule::new(tx_entries(&table, Net::A));
    let (frames, periods) = over_all_stamps(late(twelve(), &[10], 5 * NS_PER_MS), 6);
    assert_eq!(frames[11].1, i64::MAX);
    // A placement told has some periods before its first frame.
    let silence = 3 * u64::try_from(periods).unwrap();
    let positions = (24..36).map(|p| p + if p < 30 { 0 } else { silence });
    let points = positions
        .clone()
        .zip(&frames)
        .map(|(position, frame)| Point {
            e_us: schedule.e_us(position).unwrap(),
            s_ns: frame.1,
        });
    let in_range = points.enumerate().filter(|&(i, _)| i != 10);
    let mut places: Vec<FramePlace> = positions.map(FramePlace::InRange).collect();
    places[10] = FramePlace::OutOfRange;
    let map = ClockMap::within(in_range.map(|(_, at)| at), &TOLERANCES.rate_bounds());
    let told = Told {
        places,
        map: map.unwrap(),
    };
    let resolution = Resolution::Nanos;
    let found = Entries::of(&table, &schedule, &marked(&frames, &[]), &told, resolution);
    let lines = found.as_ref().map_or_default(shown);
    let period = periods + 3;
    let want = [
        format!("{period} 0 0"),
        format!("{period} 1 5000000"),
        format!("{period} 2 0"),
        format!("missing 2 0 {silence} {}", {
            let ns = frames[0].1 + 256 * NS_PER_MS;
            format!("0.{ns:09}")
        }),
    ];
    assert_eq!(lines.get(9..), Some(&want[..]));
}

/// Verifies TOR-TXCAP-149 and 157: a moment below 0 is `none`, 0 is not. The first and the last
/// frame are 50 us late, the others in time, so the rate is 0; the entry without a frame lies 20 us
/// after that of the first frame, 30 us before its stamp.
#[test]
fn tor_txcap_149_a_moment_below_0_has_no_time() {
    let vls = [(128, 0), (64, 20)];
    let with_first_at = |stamp_ns: i64| {
        let mut frames = late(in_time(&vls, 0, 13), &[0, 12], 50_000);
        let earlier_ns = frames[0].1 - stamp_ns;
        for frame in &mut frames {
            frame.1 -= earlier_ns;
        }
        frames.remove(1);
        let found = said_of(&vls, &frames, &[]);
        assert_eq!(found.map.rate_hundredths(), 0);
        stretches(&found)
    };
    assert_eq!(with_first_at(0), ["missing 0 1 1 none"]);
    assert_eq!(with_first_at(29_999), ["missing 0 1 1 none"]);
    assert_eq!(with_first_at(30_000), ["missing 0 1 1 0.000000000"]);
}

/// Verifies TOR-TXCAP-149: a moment is rounded down to the last decimal of the stamps. With the
/// last frame 1 ns late that of 138 ms lies 0.56 ns before 1.138 s (see the test of the rounding
/// above).
#[test]
fn tor_txcap_149_a_moment_is_rounded_down() {
    let mut frames = late(twelve(), &[11], 1);
    frames.remove(4);
    let table = table(&TWO);
    let schedule = Schedule::new(tx_entries(&table, Net::A));
    let seen = marked(&frames, &[]);
    let told = told(&table, Net::A, &schedule, &seen, &TOLERANCES).unwrap();
    let shown_in = |resolution| {
        let found = Entries::of(&table, &schedule, &seen, &told, resolution).unwrap();
        stretches(&found).concat()
    };
    assert_eq!(shown_in(Resolution::Nanos), "missing 1 1 1 1.137999999");
    assert_eq!(shown_in(Resolution::Micros), "missing 1 1 1 1.137999");
}

/// Verifies TOR-TXCAP-149: an entry of two or more frames in range is named with their number; a
/// frame out of range that names it too does not count.
#[test]
fn tor_txcap_149_an_entry_of_several_frames_is_named() {
    let mut frames = twelve();
    let again = |frame: Frame, by_ns: i64| (frame.0, frame.1 + by_ns);
    frames.insert(3, again(frames[2], LS_NS));
    let found = said_of(&TWO, &frames, &[]);
    assert_eq!(shown(&found)[2..4], ["0 2 0", "0 2 100000"]);
    assert_eq!(stretches(&found), ["shared 0 2 2 1.074000000"]);
    frames.insert(3, again(frames[2], 1000));
    frames.insert(5, again(frames[2], 5 * NS_PER_MS));
    let found = said_of(&TWO, &frames, &[]);
    assert_eq!(shown(&found)[5], "0 2 5000000");
    assert_eq!(stretches(&found), ["shared 0 2 3 1.074000000"]);
}

/// Verifies TOR-TXCAP-152: the VLs with a frame out of range or an entry of two frames.
#[test]
fn tor_txcap_152_the_vls_whose_frames_a_placement_told_names() {
    let vls = [(128, 0), (128, 1000), (128, 2000)];
    let of = |frames: &[Frame]| -> Vec<usize> {
        let found = said_of(&vls, frames, &[]);
        found.vls_told(&seen(frames)).into_iter().collect()
    };
    let mut frames = in_time(&vls, 0, 15);
    assert_eq!(of(&frames), [0; 0]);
    frames[4].1 += 5 * NS_PER_MS;
    frames.swap(4, 5);
    assert_eq!(of(&frames), [1]);
    frames.insert(7, frames[6]);
    assert_eq!(of(&frames), [0, 1]);
    // An entry without a frame names none.
    frames.remove(11);
    assert_eq!(of(&frames), [0, 1]);
}

/// The lines of `found` on `table`, as the texts give them.
fn as_text(table: &Table, found: &Entries) -> Lines {
    let e_ns = |period: u64, entry: u16| {
        let time_us = table.entries[usize::from(entry)].time_us;
        let period = i64::try_from(period).unwrap();
        1000 * (period * i64::from(PERIOD_US) + i64::from(time_us))
    };
    let said = |found: &Vec<Stretch>| -> Vec<Said> {
        let one = |found: &Stretch| {
            assert_eq!(
                usize::from(table.entries[usize::from(found.entry)].vl),
                found.vl
            );
            let Stamp { ns, resolution } = found.at.unwrap();
            assert_eq!(resolution, Resolution::Nanos);
            Said {
                e_ns: e_ns(found.period, found.entry),
                number: i64::try_from(found.count).unwrap(),
                at_ns: ns,
            }
        };
        found.iter().map(one).collect()
    };
    let frames = found.frames.iter();
    Lines {
        rate_hundredths: found.map.rate_hundredths(),
        spread_ns: found.map.spread().ceil_ns(),
        frames: frames
            .map(|at| at.map(|at| (e_ns(at.period, at.entry), at.delay_ns)))
            .collect(),
        lost: said(&found.lost),
        missing: said(&found.missing),
        shared: said(&found.shared),
    }
}

/// How often a rule comes among the seeded captures: a frame out of range before and after its
/// entry, a stretch lost and missing, one of several entries, an entry of two frames, a rate but 0.
#[derive(Debug, Default)]
struct Rules {
    before: usize,
    after: usize,
    lost: usize,
    missing: usize,
    long: usize,
    shared: usize,
    rates: usize,
}

/// Verifies TOR-TXCAP-148, 149 and 151 against their texts on the seeded captures of the test of
/// 146, which holds the entries of the frames in range against the texts.
#[test]
fn tor_txcap_149_151_random_captures_have_the_lines_of_the_texts() {
    let mut rules = Rules::default();
    for seed in 0..8000 {
        let mut random = Random(seed);
        let (vls, tolerances): (Vec<Vl>, Tolerances) = seeded_vls(&mut random);
        let frames = seeded_frames(&vls, &tolerances, &mut random);
        if frames.is_empty() {
            continue;
        }
        let marks: Vec<usize> = (0..frames.len()).filter(|_| random.below(5) == 0).collect();
        let (table, seen) = (table(&vls), marked(&frames, &marks));
        let schedule = Schedule::new(tx_entries(&table, Net::A));
        let Some(told) = told(&table, Net::A, &schedule, &seen, &tolerances) else {
            continue;
        };
        let found = entries(&table, &schedule, &seen, &told);
        let losses: Vec<u64> = seen.iter().map(|frame| frame.losses_before).collect();
        let in_range = entries_told(&schedule, &frames, &told);
        let want = by_text(
            &sendings(&vls),
            &frames,
            &losses,
            &in_range,
            tolerances.t_ppb,
        );
        assert_eq!(
            as_text(&table, &found),
            want,
            "seed {seed}: {vls:?} {frames:?}"
        );
        let out = found.frames.iter().flatten().filter(|at| !at.is_in_range);
        let (before, after): (Vec<i64>, Vec<i64>) =
            out.map(|at| at.delay_ns).partition(|&ns| ns < 0);
        // Out of range is out of 0 to Ls.
        assert!(after.iter().all(|&ns| ns > tolerances.ls_ns), "seed {seed}");
        rules.before += before.len();
        rules.after += after.len();
        rules.lost += found.lost.len();
        rules.missing += found.missing.len();
        let stretches = found.lost.iter().chain(&found.missing);
        rules.long += stretches.filter(|found| found.count > 1).count();
        rules.shared += found.shared.len();
        rules.rates += usize::from(want.rate_hundredths != 0);
    }
    println!("{rules:?}");
    let Rules {
        before,
        after,
        lost,
        missing,
        long,
        shared,
        rates,
    } = rules;
    let often = [before, after, lost, missing, long, shared, rates];
    assert!(often.iter().all(|&times| times > 100), "{often:?}");
}
