// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Whether a placement is told, and which frames are in range at which entries: captures worked by
//! hand for each condition, and seeded ones, all of them against the texts too.

use scope_decode::table::{ACT_TX, DIR_TX, Entry, NETWORK_A, PERIOD_US, Table, VlDef};

use super::super::super::pauses::{Schedule, Seen, tx_entries};
use super::super::counting::Numbers;
use super::super::told::{Case, FramePlace, Told, told};
use super::oracle::{ALL, Asked, Entries, Sending, Text};
use crate::checks::testkit::{Random, T0_NS, sample};
use crate::checks::tolerances::Tolerances;
use crate::cli::Net;

/// Nanoseconds in a millisecond.
pub(super) const NS_PER_MS: i64 = 1_000_000;

/// Ls of most captures worked by hand, ns.
pub(super) const LS_NS: i64 = 100_000;

/// The limits of most captures worked by hand: a clock of the stamps that is exact.
pub(super) const TOLERANCES: Tolerances = Tolerances {
    j_ns: 60_000,
    ls_ns: LS_NS,
    acc_ns: 20_000,
    t_ppb: 0,
};

/// Those limits with another Ls.
pub(super) fn with_ls(ls_ns: i64) -> Tolerances {
    Tolerances {
        ls_ns,
        ..TOLERANCES
    }
}

/// A transmit VL: its BAG in ms and the time of its first entry in us.
pub(super) type Vl = (u8, u32);

/// An ES frame: its VL and its stamp in ns.
pub(super) type Frame = (Option<usize>, i64);

/// The table of `vls`, all on network A.
pub(super) fn table(vls: &[Vl]) -> Table {
    let mut t = sample();
    let record = t.vls[0];
    let vl = |&(bag_ms, _): &Vl| VlDef {
        bag_ms,
        dir: DIR_TX,
        networks: NETWORK_A,
        ..record
    };
    t.vls = vls.iter().map(vl).collect();
    t.entries = Vec::new();
    for (vl, &(bag_ms, first_us)) in (0..).zip(vls) {
        let bag_us = 1000 * u32::from(bag_ms);
        t.entries.extend((0..PERIOD_US / bag_us).map(|i| Entry {
            time_us: first_us + i * bag_us,
            vl,
            action: ACT_TX,
        }));
    }
    t.entries.sort_by_key(|e| e.time_us);
    t
}

/// The frames as the program takes them.
pub(super) fn seen(frames: &[Frame]) -> Vec<Seen> {
    let seen = |&(vl, stamp_ns): &Frame| Seen {
        vl,
        stamp_ns,
        losses_before: 0,
    };
    frames.iter().map(seen).collect()
}

/// The VLs as the texts take them.
pub(super) fn sendings(vls: &[Vl]) -> Vec<Sending> {
    let sending = |&(bag_ms, first_us): &Vl| Sending {
        first_ns: 1000 * i64::from(first_us),
        bag_ns: i64::from(bag_ms) * NS_PER_MS,
    };
    vls.iter().map(sending).collect()
}

/// The time of the entry of each frame in range of what the program told, ns: the first frame in
/// range has its entry in the first repeat of the schedule.
pub(super) fn entries_told(schedule: &Schedule, frames: &[Frame], told: &Told) -> Entries {
    let at_ns = |(&(vl, _), place): (&Frame, &FramePlace)| match *place {
        FramePlace::InRange(position) => {
            assert_eq!(schedule.entry(position).map(|e| e.vl), vl);
            Some(1000 * schedule.e_us(position).unwrap())
        }
        FramePlace::OutOfRange => {
            assert!(vl.is_some());
            None
        }
        FramePlace::NoVl => {
            assert_eq!(vl, None);
            None
        }
    };
    assert_eq!(told.places.len(), frames.len());
    let entries: Entries = frames.iter().zip(&told.places).map(at_ns).collect();
    let repeat_ns = 1000 * schedule.repeat_us();
    let first = entries.iter().flatten().next().unwrap();
    let shift_ns = first.div_euclid(repeat_ns) * repeat_ns;
    let shifted = entries.iter().map(|e_ns| Some((*e_ns)? - shift_ns));
    shifted.collect()
}

/// The entries of the placement told of `frames` with the VLs `vls`, as [`entries_told`] has them;
/// the texts give the same.
#[track_caller]
fn told_of(vls: &[Vl], frames: &[Frame], tolerances: &Tolerances) -> Option<Entries> {
    let table = table(vls);
    let schedule = Schedule::new(tx_entries(&table, Net::A));
    let told = told(&table, Net::A, &schedule, &seen(frames), tolerances);
    if let Some(told) = &told {
        assert!(!told.map.spread().above(tolerances.ls_ns));
    }
    let found = told.map(|told| entries_told(&schedule, frames, &told));
    let vls = sendings(vls);
    let by_text = Text::new(&vls, frames, tolerances).placements(ALL, 2);
    assert!(by_text.len() < 2, "two are told: {vls:?} {frames:?}");
    assert_eq!(
        found.as_ref(),
        by_text.first(),
        "{vls:?} {frames:?} {tolerances:?}"
    );
    found
}

/// A picture of a placement told: `#` a frame in range, `x` one that is not.
fn picture(entries: &Entries) -> String {
    let mark = |e_ns: &Option<i64>| if e_ns.is_some() { '#' } else { 'x' };
    entries.iter().map(mark).collect()
}

/// Two VLs: m is 1 and n is 3. Their entries lie at 0, 10 and 74 ms of each period.
pub(super) const TWO: [Vl; 2] = [(128, 0), (64, 10_000)];

/// The frames of `count` successive entries of `vls` from the entry `from` on, each stamped at the
/// time of its entry.
pub(super) fn in_time(vls: &[Vl], from: usize, count: usize) -> Vec<Frame> {
    let table = table(vls);
    let schedule = Schedule::new(tx_entries(&table, Net::A));
    let positions = (0_u64..).skip(from).take(count);
    let frame = |position| {
        let e_us = schedule.e_us(position).unwrap();
        let vl = schedule.entry(position).unwrap().vl;
        (Some(vl), T0_NS + 1000 * e_us)
    };
    positions.map(frame).collect()
}

/// `frames` with those of the indexes `late` stamped later by `by_ns`.
pub(super) fn late(mut frames: Vec<Frame>, late: &[usize], by_ns: i64) -> Vec<Frame> {
    for &i in late {
        frames[i].1 += by_ns;
    }
    frames
}

/// The picture of what is told of 12 frames of [`TWO`] when those of `late_frames` are 5 ms late.
#[track_caller]
fn twelve(late_frames: &[usize]) -> Option<String> {
    let frames = late(in_time(&TWO, 0, 12), late_frames, 5 * NS_PER_MS);
    Some(picture(&told_of(&TWO, &frames, &TOLERANCES)?))
}

/// Verifies TOR-TXCAP-146: each frame in range has the entry it was sent at, also behind a silence.
#[test]
fn tor_txcap_146_one_late_frame_leaves_the_others_on_their_entries() {
    let mut frames = late(in_time(&TWO, 0, 16), &[4], 5 * NS_PER_MS);
    // Four entries without a frame.
    frames.drain(8..12);
    let ms = [0, 10, 74, 128, -1, 202, 256, 266, 512, 522, 586, 640];
    let want = ms.map(|e_ms| Some(e_ms * NS_PER_MS).filter(|&e| e >= 0));
    assert_eq!(told_of(&TWO, &frames, &TOLERANCES), Some(want.to_vec()));
}

/// Verifies TOR-TXCAP-144 and 147: a frame later than the others by Ls is in range. One later by
/// more has to disagree with 4 of the 6 around it: the fourth nearest lies 118 ms after it, where
/// the clocks can make up for 118 ms x (1 - 10^9 / (10^9 + 10^5)) = 11798.8 ns.
#[test]
fn tor_txcap_147_a_frame_out_of_range_disagrees_with_more_than_half_around_it() {
    let one_late = |by_ns: i64| {
        let frames = late(in_time(&TWO, 0, 10), &[4], by_ns);
        Some(picture(&told_of(&TWO, &frames, &TOLERANCES)?))
    };
    let (all, but_one) = (Some("##########".into()), Some("####x#####".into()));
    assert_eq!(one_late(LS_NS), all);
    assert_eq!(one_late(LS_NS + 1), None);
    assert_eq!(one_late(LS_NS + 11_798), None);
    assert_eq!(one_late(LS_NS + 11_799), but_one);
    // Early: 118 ms x (10^9 / (10^9 - 10^5) - 1) = 11801.18 ns.
    assert_eq!(one_late(-LS_NS), all);
    assert_eq!(one_late(-LS_NS - 1), None);
    assert_eq!(one_late(-LS_NS - 11_801), None);
    assert_eq!(one_late(-LS_NS - 11_802), but_one);
}

/// Verifies TOR-TXCAP-146: of 7 successive frames of VLs that count 4 are in range, and of 3 long
/// ones 2; frames 0, 3, 6 and 9 are long.
#[test]
fn tor_txcap_146_more_than_half_are_in_range_everywhere() {
    assert_eq!(twelve(&[2, 4, 5]).as_deref(), Some("##x#xx######"));
    assert_eq!(twelve(&[2, 4, 5, 7]), None);
    assert_eq!(twelve(&[2, 4, 5, 9]).as_deref(), Some("##x#xx###x##"));
    assert_eq!(twelve(&[4, 5, 7, 8]), None);
    assert_eq!(twelve(&[0, 9]).as_deref(), Some("x########x##"));
    assert_eq!(twelve(&[3, 6]), None);
    assert_eq!(twelve(&[3, 9]), None);
}

/// Verifies TOR-TXCAP-146: the share is that of any successive frames, not of those around each
/// frame out of range alone, which 147 looks at: of frames 4 to 10 the frames 5, 7 and 9 are in
/// range, and each other one has four in range around it.
#[test]
fn tor_txcap_146_more_than_half_of_any_successive_frames_are_in_range() {
    let shown = |out: &[usize]| {
        let frames = late(in_time(&TWO, 0, 15), out, 5 * NS_PER_MS);
        Some(picture(&told_of(&TWO, &frames, &TOLERANCES)?))
    };
    assert_eq!(shown(&[4, 6, 8, 10]), None);
    assert_eq!(shown(&[4, 6, 8]).as_deref(), Some("####x#x#x######"));
}

/// Verifies TOR-TXCAP-146: of any 3 successive long frames 2 are in range, also of the last ones,
/// after which no frame is placed by them: frames 6, 9 and 12, the last of the capture.
#[test]
fn tor_txcap_146_more_than_half_of_the_last_long_frames_are_in_range() {
    let shown = |out: &[usize]| {
        let frames = late(in_time(&TWO, 0, 13), out, 5 * NS_PER_MS);
        Some(picture(&told_of(&TWO, &frames, &TOLERANCES)?))
    };
    assert_eq!(shown(&[6, 12]), None);
    assert_eq!(shown(&[6]).as_deref(), Some("######x######"));
    assert_eq!(shown(&[12]).as_deref(), Some("############x"));
}

/// Verifies TOR-TXCAP-146: over two silences of 300 s a clock 100 ppm off moves the stamps by
/// 60 ms, near a BAG of 64 ms. Each frame is placed by those near it.
#[test]
fn tor_txcap_146_a_clock_that_drifts_by_a_bag_moves_no_frame() {
    for ppm in [100, -99] {
        let mut frames = in_time(&TWO, 0, 36);
        for (i, frame) in frames.iter_mut().enumerate() {
            let silences = i64::from(i >= 12) + i64::from(i >= 24);
            let e_ns = frame.1 - T0_NS + silences * 2300 * 128 * NS_PER_MS;
            frame.1 = T0_NS + e_ns + e_ns / 1_000_000 * ppm;
        }
        let entries = told_of(&TWO, &frames, &TOLERANCES).unwrap();
        assert_eq!(picture(&entries), "#".repeat(36));
        assert_eq!(entries[24], Some((2 * 2300 + 8) * 128 * NS_PER_MS));
    }
}

/// Verifies TOR-TXCAP-146: 2 x n + 1 frames of VLs that count and 2 x m + 1 long ones, here 7 and
/// 3.
#[test]
fn tor_txcap_146_there_are_enough_frames() {
    let told = |from, count| told_of(&TWO, &in_time(&TWO, from, count), &TOLERANCES).is_some();
    assert!(told(0, 7));
    assert!(!told(0, 6));
    // Two long frames.
    assert!(!told(1, 7));
    assert!(told(1, 9));
}

/// Verifies TOR-TXCAP-146: with two VLs or more at least two count, and those of the long frames.
#[test]
fn tor_txcap_146_two_vls_count_unless_there_is_one_alone() {
    let told =
        |vls: &[Vl], count, ls_ns| told_of(vls, &in_time(vls, 0, count), &with_ls(ls_ns)).is_some();
    // W is 2 x Ls and little more, so a BAG of 64 ms does not count with an Ls of 40 ms.
    let ls_ns = 40 * NS_PER_MS;
    assert!(told(&TWO, 12, LS_NS));
    assert!(!told(&TWO, 12, ls_ns));
    assert!(told(&[(128, 0)], 5, ls_ns));
    assert!(told(&[(128, 0), (128, 1000)], 10, ls_ns));
    // No VL counts.
    assert!(!told(&[(64, 0), (64, 1000)], 10, ls_ns));
}

/// Verifies TOR-TXCAP-146: the entries of frames in range never go back; two may be in range at
/// one entry.
#[test]
fn tor_txcap_146_the_entries_never_go_back() {
    let vls = [(128, 0), (64, 50)];
    let mut frames = in_time(&vls, 0, 12);
    assert!(told_of(&vls, &frames, &TOLERANCES).is_some());
    // The second frame before the first, each in its range.
    frames[1].1 -= 60_000;
    frames.swap(0, 1);
    assert_eq!(told_of(&vls, &frames, &TOLERANCES), None);
    let mut twice = in_time(&TWO, 0, 12);
    twice.insert(5, (Some(1), twice[4].1 + LS_NS));
    let entries = told_of(&TWO, &twice, &TOLERANCES).unwrap();
    assert_eq!(picture(&entries), "#############");
    assert_eq!(entries[4], entries[5]);
}

/// Verifies TOR-TXCAP-146: 1 + r is at most (10^9 + t) / (10^9 - 10^5) and at least (10^9 - t) /
/// (10^9 + 10^5). Over the 394 ms of 10 frames 10 ppm more are 3940 ns.
#[test]
fn tor_txcap_146_the_rate_stays_within_its_bounds() {
    let with_rate = |ppm: i64, t_ppb: i64| {
        let mut frames = in_time(&TWO, 0, 10);
        for frame in &mut frames {
            frame.1 += (frame.1 - T0_NS) / NS_PER_MS * ppm;
        }
        let tolerances = Tolerances {
            t_ppb,
            ..with_ls(3000)
        };
        told_of(&TWO, &frames, &tolerances).map(|entries| picture(&entries))
    };
    for sign in [1, -1] {
        assert_eq!(with_rate(sign * 100, 0).as_deref(), Some("##########"));
        assert_eq!(with_rate(sign * 110, 0), None);
        assert_eq!(with_rate(sign * 110, 10_000).as_deref(), Some("##########"));
    }
}

/// Verifies TOR-TXCAP-147: a frame of a VL that does not count is in range at one entry, and it
/// disagrees at every other one. With an Ls of 20 ms the BAG of 32 ms does not count; at the next
/// entry a frame d ms late is 32 - d ms early.
#[test]
fn tor_txcap_147_a_frame_of_a_vl_that_does_not_count_has_one_place() {
    let vls = [(128, 0), (128, 1000), (32, 2000)];
    let third = |late_ms: i64| {
        let mut frames = in_time(&vls, 0, 18);
        assert_eq!(frames[8], (Some(2), T0_NS + 130 * NS_PER_MS));
        frames[8].1 += late_ms * NS_PER_MS;
        let entries = told_of(&vls, &frames, &with_ls(20 * NS_PER_MS))?;
        assert_eq!(picture(&entries).matches('#').count(), 18);
        entries[8].map(|e_ns| e_ns / NS_PER_MS)
    };
    assert_eq!(third(0), Some(130));
    assert_eq!(third(10), Some(130));
    assert_eq!(third(16), None);
    assert_eq!(third(25), Some(162));
}

/// Verifies TOR-TXCAP-147: a frame of a VL that does not count is out of range where it disagrees
/// at every entry. A clock and a silence of 200 s take the BAG of 32 ms from the VLs that count.
#[test]
fn tor_txcap_147_a_frame_of_a_vl_that_does_not_count_can_be_out_of_range() {
    let vls = [(128, 0), (128, 1000), (32, 2000)];
    let mut frames = in_time(&vls, 0, 18);
    let silence_ns = 128 * NS_PER_MS * 1500;
    for frame in &mut frames[12..] {
        frame.1 += silence_ns;
    }
    frames[5].1 += 16 * NS_PER_MS;
    let entries = told_of(&vls, &frames, &TOLERANCES).unwrap();
    assert_eq!(picture(&entries), "#####x############");
    let before = 256 * NS_PER_MS + silence_ns;
    assert_eq!(entries[12], Some(before));
}

/// Verifies TOR-TXCAP-144: from the earlier entry to the later one, also where the frame of the
/// earlier one comes later in the file. Four VLs, so 5 of the 8 frames around a frame have to
/// disagree; three of them are out of range themselves. The frame of the entry at 18 ms comes early
/// by more than Ls, before that of the entry at 12 ms. The other four disagree with it at once,
/// this one when the clocks cannot make up for its 6 ms: 6 ms x (1 - 10^9 / (10^9 + 10^5)) = 599.9
/// ns. Taken from the later entry to the earlier one it would do so already at Ls.
#[test]
fn tor_txcap_144_the_order_is_that_of_the_entries() {
    let vls = [(128, 0), (128, 6000), (128, 12_000), (128, 18_000)];
    let ls_ns = 10 * NS_PER_MS;
    let shown = |by_ns: i64| {
        let mut frames = late(in_time(&vls, 0, 20), &(0..20).collect::<Vec<_>>(), 20_000);
        frames = late(frames, &[7], 40 * NS_PER_MS);
        frames = late(frames, &[8, 12], -30 * NS_PER_MS);
        frames[10].1 -= 20_000;
        frames[11].1 -= 20_000 + by_ns;
        frames.swap(10, 11);
        let entries = told_of(&vls, &frames, &with_ls(ls_ns))?;
        Some(picture(&entries))
    };
    assert_eq!(shown(ls_ns + 599), None);
    let want = "#######xx#x#x#######";
    assert_eq!(shown(ls_ns + 600).as_deref(), Some(want));
}

/// Verifies TOR-TXCAP-154: of the first two and of the last two frames of VLs that count one each
/// is in range.
#[test]
fn tor_txcap_154_one_of_the_two_frames_at_each_end_is_in_range() {
    assert_eq!(twelve(&[0]).as_deref(), Some("x###########"));
    assert_eq!(twelve(&[1]).as_deref(), Some("#x##########"));
    assert_eq!(twelve(&[0, 1]), None);
    assert_eq!(twelve(&[1, 2]).as_deref(), Some("#xx#########"));
    assert_eq!(twelve(&[11]).as_deref(), Some("###########x"));
    assert_eq!(twelve(&[10]).as_deref(), Some("##########x#"));
    assert_eq!(twelve(&[10, 11]), None);
    assert_eq!(twelve(&[9, 10]).as_deref(), Some("#########xx#"));
}

/// Verifies TOR-TXCAP-146 and 147: three frames of one VL with a BAG of 128 ms, stamped 64, 128 and
/// 256 ms, are the fewest: the first is out of range.
#[test]
fn tor_txcap_147_three_frames_of_one_vl_tell_the_one_out_of_range() {
    for first_us in [0, 64_000, 100_000] {
        let vls = [(128, first_us)];
        let stamped = |ms: [i64; 3]| ms.map(|ms| (Some(0), T0_NS + ms * NS_PER_MS));
        let shown = |ms| {
            let entries = told_of(&vls, &stamped(ms), &TOLERANCES);
            entries.map(|entries| picture(&entries))
        };
        assert_eq!(shown([64, 128, 256]).as_deref(), Some("x##"));
        assert_eq!(shown([0, 128, 192]).as_deref(), Some("##x"));
        assert_eq!(shown([0, 64, 128]).as_deref(), Some("#x#"));
        assert_eq!(shown([0, 50, 90]), None);
    }
}

/// Verifies TOR-TXCAP-147: only the frames around a frame are held against it. Frame 12 is 130 us
/// late, the six around it 60 us, the others are in time: over the whole capture it disagrees with
/// many, around it with none.
#[test]
fn tor_txcap_147_frames_farther_away_are_not_held_against_a_frame() {
    let mut frames = late(in_time(&TWO, 0, 25), &[9, 10, 11, 13, 14, 15], 60_000);
    assert!(told_of(&TWO, &frames, &TOLERANCES).is_some());
    frames[12].1 += 130_000;
    assert_eq!(told_of(&TWO, &frames, &TOLERANCES), None);
    // With those around it in time too it is out of range.
    let frames = late(in_time(&TWO, 0, 25), &[12], 130_000);
    let entries = told_of(&TWO, &frames, &TOLERANCES).unwrap();
    assert_eq!(picture(&entries), "############x############");
}

/// Verifies TOR-TXCAP-146: a stamp a little below that of a frame before it, at every place of a
/// capture with a silence at any place, moves no frame. The silence is as long as S, so that the
/// long frames beside each frame lie at the border of the time looked at.
#[test]
fn tor_txcap_146_stamps_that_go_back_move_no_frame() {
    let vls = [(128, 0), (128, 20), (64, 40)];
    let most_back_ns = 2 * TOLERANCES.acc_ns;
    for silence_at in 1..16 {
        for back in 1..16 {
            let mut frames = in_time(&vls, 0, 16);
            for frame in &mut frames[silence_at..] {
                frame.1 += 10 * 128 * NS_PER_MS;
            }
            // The frame before it is late, so that this one lies below it by the most there is.
            let before_ns = frames[back - 1].1 + 60_000;
            if before_ns - most_back_ns < frames[back].1 {
                continue;
            }
            frames[back - 1].1 = before_ns;
            frames[back].1 = before_ns - most_back_ns;
            let entries = told_of(&vls, &frames, &TOLERANCES).unwrap();
            assert_eq!(picture(&entries), "################");
        }
    }
}

/// `frames` with a silence of whole periods before the one of the index `at`, so that the last one
/// has the largest stamp there is and the first one a stamp in the first period; the number of the
/// periods of the silence.
pub(super) fn over_all_stamps(mut frames: Vec<Frame>, at: usize) -> (Vec<Frame>, i64) {
    let period_ns = 1000 * i64::from(PERIOD_US);
    let (first_ns, last_ns) = (frames[0].1, frames.last().unwrap().1);
    let left_ns = i64::MAX - (last_ns - first_ns);
    let periods = left_ns / period_ns;
    for (i, frame) in frames.iter_mut().enumerate() {
        let silence_ns = if i < at { 0 } else { periods * period_ns };
        frame.1 = frame.1 - first_ns + left_ns % period_ns + silence_ns;
    }
    (frames, periods)
}

/// Verifies TOR-TXCAP-146: stamps from the first ones to the last ones there are (106) keep their
/// entries. Over a silence as long as that no VL counts, and without one it takes many millions of
/// frames, so the numbers of 145 are here those of the same frames without the silence.
#[test]
fn tor_txcap_146_the_largest_stamps_keep_their_entries() {
    let table = table(&TWO);
    let schedule = Schedule::new(tx_entries(&table, Net::A));
    let short = late(in_time(&TWO, 0, 24), &[16], 5 * NS_PER_MS);
    let numbers = Numbers::of(&table, Net::A, &schedule, &seen(&short), &TOLERANCES).unwrap();
    let (frames, periods) = over_all_stamps(short, 12);
    assert_eq!(frames[23].1, i64::MAX);
    let frames = seen(&frames);
    let case = Case::with(numbers, &table, Net::A, &schedule, &frames, &TOLERANCES);
    let told = case.and_then(|case| case.placed(case.first_offsets_ns(0)?));
    let places = told.map_or_default(|told| told.places);
    let FramePlace::InRange(first) = places.first().copied().unwrap_or(FramePlace::NoVl) else {
        panic!("not told: {places:?}");
    };
    let silence = 3 * u64::try_from(periods).unwrap();
    let want = (0..24).map(|i| match i {
        16 => FramePlace::OutOfRange,
        _ => FramePlace::InRange(first + i + if i < 12 { 0 } else { silence }),
    });
    assert_eq!(places, want.collect::<Vec<_>>());
}

/// Verifies TOR-TXCAP-146: whatever the offset of the long frames in range, one of the three cuts
/// has none of them on its other side: the first, the second or only the third.
#[test]
fn tor_txcap_146_one_of_three_cuts_leads_to_the_placement() {
    let tolerances = with_ls(50 * NS_PER_MS);
    // The delays of the first three frames in us; the VL has its entries at `first_us`.
    let leading = |first_us: u32, delays_us: [i64; 3]| {
        let vls = [(128, first_us)];
        let mut frames = in_time(&vls, 0, 6);
        for (frame, delay_us) in frames.iter_mut().zip(delays_us) {
            frame.1 += 1000 * delay_us;
        }
        assert!(told_of(&vls, &frames, &tolerances).is_some());
        let table = table(&vls);
        let schedule = Schedule::new(tx_entries(&table, Net::A));
        let seen = seen(&frames);
        let case = Case::of(&table, Net::A, &schedule, &seen, &tolerances).unwrap();
        [0, 1, 2].map(|cut| {
            let offsets_ns = case.first_offsets_ns(case.cut_ns(cut).unwrap()).unwrap();
            case.placed(offsets_ns).is_some()
        })
    };
    // The offset of the first frame is 28 ms, then 0; the cuts are at 0, 42.7 and 85.3 ms.
    assert_eq!(leading(100_000, [0, 1, 2]), [true, true, true]);
    assert_eq!(leading(100_000, [0, 1, 20_000]), [true, false, true]);
    assert_eq!(leading(0, [0, -1, 1]), [false, true, true]);
    assert_eq!(leading(0, [0, -1, 45_000]), [false, false, true]);
}

/// The tables of the seeded captures.
const TABLES: [&[u8]; 8] = [
    &[128],
    &[64],
    &[128, 128],
    &[128, 64],
    &[64, 64],
    &[128, 128, 64],
    &[128, 128, 128],
    &[128, 128, 32],
];

/// One of `of`.
fn one_of<T: Copy>(random: &mut Random, of: &[T]) -> T {
    of[usize::try_from(random.below(u32::try_from(of.len()).unwrap())).unwrap()]
}

/// A number from 0 to `most`.
fn up_to(random: &mut Random, most: i64) -> i64 {
    i64::try_from(random.next() % u64::try_from(most + 1).unwrap()).unwrap()
}

/// The VLs of a seeded capture and its limits.
pub(super) fn seeded_vls(random: &mut Random) -> (Vec<Vl>, Tolerances) {
    let bags = one_of(random, &TABLES);
    let step_us = one_of(random, &[30, 1000, 7000]);
    // Rising times, those of the VLs near each other or far.
    let vls: Vec<Vl> = (1..)
        .zip(bags)
        .map(|(i, &bag_ms)| (bag_ms, i * step_us + random.below(step_us)))
        .collect();
    let [least_ns, largest_ns] =
        [bags.iter().min(), bags.iter().max()].map(|bag| i64::from(*bag.unwrap()) * NS_PER_MS);
    // Ls is below every BAG; from half of one on its VL counts no more.
    let ls_ns = if least_ns < largest_ns && random.below(3) == 0 {
        least_ns / 2 + up_to(random, least_ns / 4)
    } else {
        one_of(random, &[20_000, 100_000, 3_000_000])
    };
    let acc_ns = one_of(random, &[0, 500, ls_ns / 4, ls_ns / 2, ls_ns / 2]);
    let tolerances = Tolerances {
        j_ns: ls_ns - 2 * acc_ns,
        ls_ns,
        acc_ns,
        t_ppb: one_of(random, &[0, 10, 100_000]),
    };
    (vls, tolerances)
}

/// A frame of a seeded capture as it is sent.
#[derive(Clone, Copy)]
struct Sent {
    vl: Option<usize>,
    /// The time of its entry, ns.
    e_ns: i64,
    /// Its delay, ns.
    delay_ns: i64,
}

/// Puts one fault into `sent`.
fn add_fault(sent: &mut Vec<Sent>, vls: &[Vl], ls_ns: i64, random: &mut Random) {
    if sent.is_empty() {
        return;
    }
    let at = usize::try_from(random.below(u32::try_from(sent.len()).unwrap())).unwrap();
    let bag_ns = |vl: usize| i64::from(vls[vl].0) * NS_PER_MS;
    let some_ns = |random: &mut Random| {
        let of_ls = ls_ns + up_to(random, ls_ns);
        one_of(
            random,
            &[ls_ns + 1, of_ls, 5 * ls_ns, 9 * NS_PER_MS, 40 * NS_PER_MS],
        )
    };
    let by_ns = some_ns(random) * one_of(random, &[1, 1, -1]);
    match random.below(9) {
        0..3 => sent[at].delay_ns += by_ns,
        3 => {
            sent.remove(at);
        }
        4 => {
            let mut again = sent[at];
            again.delay_ns = one_of(random, &[0, ls_ns, by_ns]);
            sent.insert(at, again);
        }
        5 => {
            let moved = sent[at].vl;
            let of_vl = sent[at..].iter_mut().filter(|frame| frame.vl == moved);
            of_vl.for_each(|frame| frame.delay_ns += by_ns);
        }
        6 => sent[at].vl = None,
        7 => sent[at..]
            .iter_mut()
            .for_each(|frame| frame.delay_ns += by_ns),
        // Some repeats of the schedule, short or of minutes.
        _ => {
            let repeats = i64::from(1 + random.below(3)) * one_of(random, &[1, 1, 1500]);
            let longest_ns = (0..vls.len()).map(bag_ns).max().unwrap();
            add_silence(sent, repeats * longest_ns, random);
        }
    }
}

/// Moves the frames of `sent` from one of them on to entries `by_ns` later.
fn add_silence(sent: &mut [Sent], by_ns: i64, random: &mut Random) {
    let at = usize::try_from(random.below(u32::try_from(sent.len()).unwrap())).unwrap();
    for frame in &mut sent[at..] {
        frame.e_ns += by_ns;
    }
}

/// The frames of a seeded capture of `vls` with up to four faults, in the order they were sent.
pub(super) fn seeded_frames(
    vls: &[Vl],
    tolerances: &Tolerances,
    random: &mut Random,
) -> Vec<Frame> {
    let bags = || vls.iter().map(|vl| usize::from(vl.0));
    let is_mixed = bags().max() > bags().min().map(|bag| 2 * bag);
    let entries = bags().map(|bag| 128 / bag).sum::<usize>();
    let more = usize::try_from(1 + random.below(7)).unwrap();
    // Of a VL with a short BAG, which often does not count, many frames come between the others.
    let count = (2 * entries + more).min(if is_mixed { 17 } else { 14 });
    let from = usize::try_from(random.below(8)).unwrap();
    let ls_ns = tolerances.ls_ns;
    let part = one_of(random, &[1, 1, 2, 10]);
    let sent = in_time(vls, from, count);
    let mut sent: Vec<Sent> = sent
        .into_iter()
        .map(|(vl, e_ns)| Sent {
            vl,
            e_ns,
            delay_ns: one_of(random, &[0, 1, 2]) * tolerances.j_ns / 2 / part,
        })
        .collect();
    let mut most_faults = 3;
    if is_mixed && random.below(3) < 2 {
        // A silence of minutes takes that VL from those that count, and one of its frames is far
        // from every entry.
        add_silence(&mut sent, 1500 * 128 * NS_PER_MS, random);
        let at = usize::try_from(random.below(u32::try_from(sent.len()).unwrap())).unwrap();
        let short = sent[at..].iter_mut().find(|frame| frame.vl == Some(2));
        if let Some(frame) = short.filter(|_| ls_ns < NS_PER_MS) {
            frame.delay_ns += 16 * NS_PER_MS;
            most_faults = 1;
        }
    }
    for _ in 0..random.below(most_faults + 1) {
        add_fault(&mut sent, vls, ls_ns, random);
    }
    // Within the bounds of the rates, at times at them or beyond.
    let ppm = one_of(random, &[0, 0, 1, -50, 100, -100, 205, -205]);
    let mut frames: Vec<(i64, Option<usize>)> = sent
        .iter()
        .map(|frame| {
            let e_ns = frame.e_ns - T0_NS;
            (
                2 * T0_NS + e_ns + e_ns / 1_000_000 * ppm + frame.delay_ns,
                frame.vl,
            )
        })
        .collect();
    // The file has the order on the wire, each stamp its error.
    frames.sort_by_key(|frame| frame.0);
    let acc_ns = tolerances.acc_ns / one_of(random, &[1, 1000]);
    let stamped = frames.into_iter();
    stamped
        .map(|(at_ns, vl)| (vl, at_ns + up_to(random, 2 * acc_ns) - acc_ns))
        .collect()
}

/// How often each end comes among the seeded captures.
#[derive(Debug, Default)]
struct Ends {
    /// No placement can be told: too few frames, or VLs that count.
    impossible: u32,
    /// None meets 146.
    not_146: u32,
    /// Some meet 146 and 154, none meets 146 and 147.
    not_147: u32,
    /// Some meet 146 and 147, none meets 146 and 154.
    not_154: u32,
    /// Both conditions are met beside 146, but by no placement together.
    not_both: u32,
    /// Told.
    told: u32,
    /// Told with a frame out of range, of a VL that counts.
    told_out: u32,
    /// Told with a frame of a VL that does not count, in range and out of range.
    told_other: [u32; 2],
    /// Told with a stamp below one before it.
    told_back: u32,
    /// Told with a frame of no VL.
    told_no_vl: u32,
}

/// Verifies TOR-TXCAP-144, 146, 147 and 154 against their texts on seeded captures.
#[test]
fn tor_txcap_146_random_captures_are_told_as_by_the_text() {
    let mut ends = Ends::default();
    for seed in 0..8000 {
        let mut random = Random(seed);
        let (vls, tolerances) = seeded_vls(&mut random);
        let frames = seeded_frames(&vls, &tolerances, &mut random);
        if frames.is_empty() {
            continue;
        }
        let entries = told_of(&vls, &frames, &tolerances);
        let sendings = sendings(&vls);
        let text = Text::new(&sendings, &frames, &tolerances);
        let Some(entries) = entries else {
            count_untold(&mut ends, &text);
            continue;
        };
        ends.told += 1;
        let has = |wanted: &dyn Fn(usize) -> bool| u32::from((0..frames.len()).any(wanted));
        let other = |i: usize| frames[i].0.is_some() && !text.counts(i);
        ends.told_out += has(&|i| text.counts(i) && entries[i].is_none());
        ends.told_other[0] += has(&|i| other(i) && entries[i].is_some());
        ends.told_other[1] += has(&|i| other(i) && entries[i].is_none());
        ends.told_back += has(&|i| i > 0 && frames[i].1 < frames[i - 1].1);
        ends.told_no_vl += has(&|i| frames[i].0.is_none());
    }
    println!("{ends:?}");
    let often = [ends.told, ends.not_146 + ends.not_147];
    assert!(often.iter().all(|&times| times > 1500), "{ends:?}");
    let some = [
        ends.impossible,
        ends.not_146,
        ends.not_147,
        ends.not_154,
        ends.told_out,
        ends.told_other[0],
        ends.told_other[1],
        ends.told_back,
        ends.told_no_vl,
    ];
    assert!(some.iter().all(|&times| times > 40), "{ends:?}");
}

/// Counts why nothing is told.
fn count_untold(ends: &mut Ends, text: &Text<'_>) {
    let meets = |others: bool, last: bool| {
        let asked = Asked { others, ends: last };
        !text.placements(asked, 1).is_empty()
    };
    let why = if !text.is_possible {
        &mut ends.impossible
    } else if !meets(false, false) {
        &mut ends.not_146
    } else {
        match (meets(true, false), meets(false, true)) {
            (true, false) => &mut ends.not_154,
            (false, true) => &mut ends.not_147,
            _ => &mut ends.not_both,
        }
    };
    *why += 1;
}
