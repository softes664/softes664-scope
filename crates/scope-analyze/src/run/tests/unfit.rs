// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Whole runs in which no placement fits, or none was taken, against the texts of 144 to 154: five
//! captures of a VL with a BAG of 4 ms worked by hand, alone on the network and beside two others,
//! and small captures of the kit's table with seeded faults.

use std::collections::BTreeMap;

use scope_decode::table::{ACT_TX, Entry, NETWORK_B, Table};

use super::codes::{detail, setup_of};
use super::result::ran;
use super::*;
use crate::checks::testkit::T0_NS;
use crate::checks::whole::{ByTexts, Small};
use crate::result::file::tests::Faults;

/// Nanoseconds in a millisecond.
const NS_PER_MS: i64 = 1_000_000;

/// The TX entries of VL 17 every 4 ms, from 1 ms on.
fn every_4_ms() -> impl Iterator<Item = Entry> {
    (0..32).map(|k| Entry {
        time_us: 1000 + 4000 * k,
        vl: 0,
        action: ACT_TX,
    })
}

/// The kit's table with VL 17 sent every 4 ms from 1 ms on and no other VL sent on network A: the
/// entries of the others follow those of VL 17, which have the indexes 0 to 31.
///
/// J is 40 000 ns and the 148 bytes of the VL at 80 ns, 51 840 ns, and Ls 1 + 2 x 2000 ns more,
/// 55 841 ns. All frames are long ones, 32 in a period, and the schedule repeats every 4 ms, 32
/// times in a period. A placement is told of 65 frames or more.
fn alone() -> Table {
    let mut t = testkit::sample();
    t.vls[0].bag_ms = 4;
    for vl in &mut t.vls[1..3] {
        vl.networks = NETWORK_B;
        vl.bag_ms = 128;
    }
    let others = [(126_000, 1), (126_500, 2), (127_000, 4)];
    let others = others.map(|(time_us, vl)| Entry {
        time_us,
        vl,
        action: ACT_TX,
    });
    t.entries = every_4_ms().chain(others).collect();
    t
}

/// The kit's table with VL 17 sent every 4 ms from 1 ms on, beside VL 18 at 2 ms and VL 19 at 3 and
/// 67 ms on network A. VL 18 has the largest BAG, so the schedule repeats every period, which has
/// 35 frames, and a placement is told of 71 or more.
fn beside_others() -> Table {
    let mut t = testkit::sample();
    t.vls[0].bag_ms = 4;
    t.entries.retain(|e| e.vl != 0);
    t.entries.extend(every_4_ms());
    // Not at the time of an entry of VL 17.
    t.entries.sort_by_key(|e| e.time_us);
    t
}

/// How the five captures differ from three periods in which every frame is in time. The third
/// frame of VL 17 is due at 9 ms.
#[derive(Clone, Copy)]
enum Example {
    /// The third frame of VL 17 is late by so many ms: 1, 5, 11, 13, 17 or 1, 5, 12, 13, 17.
    Late(i64),
    /// Every frame from the third of VL 17 on is 2 ms later: 1, 5, 11, 15, 19.
    Moved,
    /// The third frame of VL 17 is not there, but was numbered: 1, 5, 13, 17.
    Missing,
    /// At the third frame of VL 17 the schedule begins anew 111 ms after its first begin, every
    /// number from 0: 1, 5, 112, 116.
    Anew,
}

/// The records of the capture `example` on table `t`: with three periods of it.
fn records(t: &Table, example: Example) -> Vec<Rec> {
    let mut recs = testkit::recs(&testkit::run(t, 3));
    let third = recs
        .iter()
        .position(|rec| rec.stamp_ns == T0_NS + 9 * NS_PER_MS)
        .unwrap();
    match example {
        Example::Late(ms) => recs[third].stamp_ns += ms * NS_PER_MS,
        Example::Moved => {
            for rec in &mut recs[third..] {
                rec.stamp_ns += 2 * NS_PER_MS;
            }
        }
        Example::Missing => {
            recs.remove(third);
        }
        Example::Anew => {
            let mut anew = recs.clone();
            for rec in &mut anew {
                rec.stamp_ns += 111 * NS_PER_MS;
            }
            recs.truncate(third);
            recs.extend(anew);
        }
    }
    recs
}

/// The stamps of the first five frames of VL 17 of `recs`, ms from the start of the first period.
fn first_five_ms(recs: &[Rec]) -> Vec<i64> {
    let of_17 = recs.iter().filter(|rec| rec.data[5] == 17);
    let ms = of_17.map(|rec| (rec.stamp_ns - T0_NS) / NS_PER_MS);
    ms.take(5).collect()
}

/// The detail lines of the run on `recs`, which fails and which the option does not change.
#[track_caller]
fn failed(t: &Table, recs: &[Rec]) -> Vec<String> {
    let setup = setup_of(t, recs, &[]);
    let (lines, status) = setup.run();
    assert_eq!(status, 1, "{lines:?}");
    let ran = ran(&setup, Faults::default());
    assert_eq!((ran.output, ran.status), (lines.join("\n") + "\n", 1));
    detail(&setup)
}

/// Asserts that the run on `recs` of [`alone`] tells a placement in which only the lines `frames`,
/// each with the number of its frame, differ from those of `recs` in time, and that it gives
/// `reasons`.
#[track_caller]
fn assert_told(recs: &[Rec], entry_of: impl Fn(usize) -> String, reasons: &[&str]) {
    let count = recs.len();
    let mut want = vec![
        "placement fits=no".to_owned(),
        format!("part frames={count} openings=32"),
        format!("section frames={count} rate_ppb=0.00 spread_ns=0"),
    ];
    want.extend((1..=count).map(entry_of));
    want.extend(reasons.iter().map(|&reason| reason.to_owned()));
    assert_eq!(failed(&alone(), recs), want);
}

/// Asserts that the run on `recs` of [`alone`] tells no placement and gives `reasons`.
#[track_caller]
fn assert_untold(recs: &[Rec], reasons: &[&str]) {
    let mut want = vec!["placement fits=no".to_owned()];
    want.extend((1..=recs.len()).map(|record| format!("unplaced {record}")));
    want.extend(reasons.iter().map(|&reason| reason.to_owned()));
    assert_eq!(failed(&alone(), recs), want);
}

/// The line of frame `record` in time at the entry number `k` of the run, from 0.
fn in_time(record: usize, k: usize) -> String {
    format!("frame {record} {} {} 0", k / 32, k % 32)
}

/// Verifies TOR-TXCAP-144 to 151: the frame at 11 or 12 ms alone is late.
///
/// The frames at 1, 5, 13, 17 ms and so on lie at the entries of these times with the delay 0:
/// the rate is 0 and the spread 0. The one at 11 ms is 2 ms from the entry at 9 and from that at
/// 13, the one at 12 ms 3 and 1 ms. Around it are 2 x 32 others, at most 256 ms away, all in range;
/// it agrees with one of them up to a distance of Ls and what the clocks allow over that time, 56
/// us + 256 ms x (10^5 + 5 x 10^3) / 10^9 = 83 us, so with none. The entry at 13 has a frame in
/// range, that at 9 none, so the frame is told as 11 - 9 = 2 or 12 - 9 = 3 ms after its entry, the
/// third of the period: no entry is left without a frame. In the text answer the frame at 13 ms
/// fails 091, 2 or 1 ms after the one before; as a frame of the VL is out of range it has no reason
/// for its BAG.
#[test]
fn tor_txcap_151_one_late_frame_at_a_bag_of_4_ms_is_the_only_one_late() {
    for (late_ms, at) in [(2, [1, 5, 11, 13, 17]), (3, [1, 5, 12, 13, 17])] {
        let recs = records(&alone(), Example::Late(late_ms));
        assert_eq!(first_five_ms(&recs), at);
        let (lines, _) = setup_of(&alone(), &recs, &[]).run();
        let is_091 = |l: &String| l.starts_with("FAIL TOR-TXCAP-091 frame 4 ");
        assert!(lines.iter().any(is_091), "{lines:?}");
        let frame = |record| match record {
            3 => format!("frame 3 0 2 {late_ms}000000"),
            _ => in_time(record, record - 1),
        };
        let late = format!(
            "reason failure TIME-015 TOR-TXCAP-151 frame 3 vl=0x0011 distance={late_ms}000000"
        );
        assert_told(
            &recs,
            frame,
            &[&late, "reason failure TIME-013 TOR-TXCAP-050 run"],
        );
    }
}

/// Verifies TOR-TXCAP-150, 154: the schedule goes on 2 ms later from the third frame on.
///
/// The frames from 11 ms on lie 2 ms after their entries at 9, 13 and so on, those at 1 and 5 ms at
/// theirs: the most that can be in range together are all but the first two, and of the first two
/// one has to be (154), so none is told. The frames at 1 and 5 ms fit. Those at 1, 5 and 11 do not:
/// on the entries at 1, 5 and 9 ms, the only ones that follow each other, the frame at 5 ms lies 1
/// ms below the line from the first to the third, more than Ls. No two frames are closer than 4 ms.
#[test]
fn tor_txcap_150_a_schedule_that_moves_has_one_reason_at_the_first_frame_moved() {
    let recs = records(&alone(), Example::Moved);
    assert_eq!(first_five_ms(&recs), [1, 5, 11, 15, 19]);
    let reasons = [
        "reason not-judged TIME-018 TOR-TXCAP-150 frame 3",
        "reason failure TIME-013 TOR-TXCAP-050 run",
    ];
    assert_untold(&recs, &reasons);
}

/// Verifies TOR-TXCAP-149: a frame was numbered and not sent.
///
/// All frames lie at their entries with the delay 0, the third at that of 13 ms, the fourth of the
/// period. The entry at 9 ms, the third, has none: 1 s + 9 ms. The numbers go 0, 1, 3.
#[test]
fn tor_txcap_149_an_entry_left_out_at_a_bag_of_4_ms_makes_no_frame_late() {
    let recs = records(&alone(), Example::Missing);
    assert_eq!(first_five_ms(&recs), [1, 5, 13, 17, 21]);
    let frame = |record| in_time(record, if record < 3 { record - 1 } else { record });
    let reasons = [
        "reason failure SEQ-001 TOR-TXCAP-040 frame 3 found=3 expected=2 before=2",
        "reason failure TIME-016 TOR-TXCAP-149 entry 1 0 2 count=1 vl=0x0011 at=1.009000000",
        "reason failure TIME-013 TOR-TXCAP-050 run",
    ];
    assert_told(&recs, frame, &reasons);
}

/// Verifies TOR-TXCAP-150, 154: the End System begins anew.
///
/// The step from 5 to 112 ms is 26 x 4 + 3 ms, so the frames from 112 ms on lie 3 ms after or 1 ms
/// before the entries on which the first two lie. As with the moved schedule none is told, and the
/// frames at 1, 5 and 112 ms do not fit on the entries at 1, 5 and 9 ms. The number 0 after 1 is a
/// reset.
#[test]
fn tor_txcap_150_a_schedule_begun_anew_makes_no_frame_late() {
    let recs = records(&alone(), Example::Anew);
    assert_eq!(first_five_ms(&recs), [1, 5, 112, 116, 120]);
    let reasons = [
        "reason failure SEQ-002 TOR-TXCAP-040 frame 3 expected=2 before=2",
        "reason not-judged TIME-018 TOR-TXCAP-150 frame 3",
        "reason failure TIME-013 TOR-TXCAP-050 run",
    ];
    assert_untold(&recs, &reasons);
}

/// Verifies TOR-TXCAP-149 to 152: the same five beside other VLs. The frames are those of VL 17
/// at 1 ms, of VL 18 at 2, of VL 19 at 3, of VL 17 at 5 and at 9 ms, the fifth one. The entries of
/// the table are these with one of network B at 4 ms, so that at 9 ms has the index 5.
///
/// The schedule begun anew has the second frame of VL 18, the sixth, at 113 ms, 111 ms after the
/// first one, which is closer than its BAG allows: J is 76 160 ns, and 128 ms x (10^9 - 5000) /
/// (10^9 + 10^5) - 76 160 - 4000 are 127 906 401.3 ns. All others of this VL keep the BAG, so the
/// first one is named by 152.
#[test]
fn tor_txcap_149_150_151_the_same_beside_other_vls() {
    let run = "failure TIME-013 TOR-TXCAP-050 run";
    let not_determined = "not-judged TIME-018 TOR-TXCAP-150 frame 5";
    let late = |ns: &str| format!("failure TIME-015 TOR-TXCAP-151 frame 5 vl=0x0011 distance={ns}");
    let missing = "failure TIME-016 TOR-TXCAP-149 entry 1 0 5 count=1 vl=0x0011 at=1.009000000";
    let too_close = "failure TIME-020 TOR-TXCAP-152 frame 2 other=6 distance=111000000 \
                     least=127906402";
    for (example, want) in [
        (Example::Late(2), &[&late("2000000")[..], run][..]),
        (Example::Late(3), &[&late("3000000"), run]),
        (Example::Moved, &[not_determined, run]),
        (Example::Missing, &[missing, run]),
        (Example::Anew, &[too_close, not_determined, run]),
    ] {
        let t = beside_others();
        let detail = failed(&t, &records(&t, example));
        let of_time = detail.iter().filter_map(|l| l.strip_prefix("reason "));
        let of_time: Vec<&str> = of_time.filter(|l| l.contains(" TIME-")).collect();
        assert_eq!(of_time, want);
    }
}

/// How often each thing has to come among the seeded captures.
const LEAST: [(&str, u32); 21] = [
    ("PASS", 100),
    ("refused", 100),
    ("fits=yes", 5),
    ("fits=no", 300),
    ("fits=none", 200),
    ("told", 200),
    ("told, fits=none", 100),
    ("untold", 200),
    ("untold without a reason of 150", 5),
    ("frame", 3000),
    ("stray", 30),
    ("lost", 50),
    ("TIME-013", 300),
    ("TIME-014", 100),
    ("TIME-015", 100),
    ("TIME-016", 100),
    ("TIME-017", 30),
    ("TIME-018", 200),
    ("TIME-019", 50),
    ("TIME-020", 100),
    ("TIME-021", 100),
];

/// Verifies TOR-TXCAP-008, 012, 134, 138, 142, 144 to 154, 161: the runs on the seeded captures end
/// as without a file, and what their files say of the placement is what the texts say, each reason
/// once and at its place.
#[test]
fn tor_txcap_142_144_154_seeded_captures_have_the_lines_and_reasons_of_the_texts() {
    let mut counts: BTreeMap<String, u32> = BTreeMap::new();
    let mut count = |what: &str| *counts.entry(what.to_owned()).or_default() += 1;
    for seed in 0..1500 {
        let small = Small::seeded(seed);
        let setup = setup_of(&testkit::sample(), &small.recs, &small.marks);
        let (lines, status) = setup.run();
        let ran = ran(&setup, Faults::default());
        let output = lines.join("\n") + "\n";
        assert_eq!((ran.output, ran.status), (output, status), "seed {seed}");
        let detail = detail(&setup);
        if status == 2 {
            count("refused");
            continue;
        }
        let ByTexts {
            fits,
            is_told,
            lines,
            reasons,
        } = small.by_texts();
        assert_eq!(detail[0], format!("placement fits={fits}"), "seed {seed}");
        let first = detail.iter().position(|l| l.starts_with("reason "));
        let (of_frames, found) = detail.split_at(first.unwrap_or(detail.len()));
        let codes = |l: &&String| {
            let code = l.split(' ').nth(2).unwrap();
            ("TIME-013"..="TIME-021").contains(&code)
        };
        let found: Vec<&String> = found.iter().filter(codes).collect();
        assert_eq!(found, reasons.iter().collect::<Vec<_>>(), "seed {seed}");
        if status == 0 {
            count("PASS");
            assert_eq!((fits, &reasons[..]), ("yes", &[][..]), "seed {seed}");
            continue;
        }
        count(&format!("fits={fits}"));
        if let Some(lines) = lines {
            assert_eq!(of_frames[1..], lines, "seed {seed}");
            count(if is_told { "told" } else { "untold" });
            if is_told && fits == "none" {
                count("told, fits=none");
            }
            if !is_told && !reasons.iter().any(|l| l.contains(" TOR-TXCAP-150 ")) {
                count("untold without a reason of 150");
            }
            for line in &lines {
                count(line.split(' ').next().unwrap());
            }
        }
        for reason in &reasons {
            count(reason.split(' ').nth(2).unwrap());
        }
    }
    println!("{counts:?}");
    for (what, least) in LEAST {
        let found = counts.get(what).copied().unwrap_or(0);
        assert!(found >= least, "{what}: {found}, {counts:?}");
    }
}
