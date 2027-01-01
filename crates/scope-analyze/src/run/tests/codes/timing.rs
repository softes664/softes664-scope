// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The reasons of the timing: frames too close, what a run without a placement leaves out, and the
//! runs that end without a verdict and without a defect of a file, with all their reasons.

use scope_decode::table::Entry;

use super::super::{no_placement, told};
use super::*;

/// The capture of `recs` with the losses `marks`, its stamps off by at most `acc_ns`, of table `t`.
fn with_acc(t: &Table, recs: &[Rec], marks: &[(usize, u32)], acc_ns: i64) -> Setup {
    let mut capture = testkit::marked_capture(recs, marks);
    testkit::set_clock(&mut capture, acc_ns, 5000);
    Setup::n()
        .table(&testkit::encode(t))
        .capture(&capture.bytes())
}

/// Asserts that the run on `setup` ends with an input error and that its file has the line `fits`
/// first and `reasons`, given from their code on, last and no other.
#[track_caller]
fn assert_refused(setup: &Setup, fits: &str, reasons: &[(Code, &str)]) {
    let (lines, status) = setup.run();
    assert_eq!(status, 2, "{lines:?}");
    let detail = detail(setup);
    assert_eq!(detail[0], format!("placement fits={fits}"));
    let found: Vec<&String> = detail.iter().filter(|l| l.starts_with("reason ")).collect();
    let want = |&(code, rest): &(Code, &str)| {
        let (setup, rest) = (setup.clone(), rest.to_owned());
        line(&Row { code, rest, setup })
    };
    assert_eq!(
        found,
        reasons
            .iter()
            .map(want)
            .collect::<Vec<_>>()
            .iter()
            .collect::<Vec<_>>()
    );
    note(found);
    // A line per frame at least.
    let frames = detail
        .iter()
        .filter(|l| l.starts_with("frame ") || l.starts_with("unplaced "));
    assert!(frames.count() > 0, "{detail:?}");
}

/// By hand: 128 ms x (10^9 - 5000) / (10^9 + 10^5) is 127 986 561.34 ns, J 76 160 ns. Eight frames
/// are one too few to tell a placement.
#[test]
pub(super) fn tor_txcap_143_161_a_run_without_a_placement_says_what_it_leaves_out() {
    let setup = no_placement::capture(&[0..5, 5..8], 1_000_000);
    let early = "reason failure TIME-021 TOR-TXCAP-153 frame 6 other=2 distance=127000000 \
                 least=127906402";
    let left_out = [
        ("MSG-011", 36),
        ("MSG-012", 37),
        ("MSG-013", 38),
        ("MSG-014", 43),
        ("SEQ-006", 77),
        ("SEQ-007", 101),
        ("TIME-004", 50),
        ("TIME-005", 94),
        ("TIME-006", 95),
        ("UDP-007", 35),
    ];
    let mut want = vec![early.to_owned()];
    want.extend(
        left_out.map(|(code, uid)| format!("reason not-judged {code} TOR-TXCAP-{uid:03} run")),
    );
    // The five frames before the pause fit without the early one.
    want.insert(
        10,
        "reason not-judged TIME-019 TOR-TXCAP-150 run".to_owned(),
    );
    let mut lines = detail(&setup);
    lines.retain(|l| l.starts_with("reason "));
    assert_eq!(lines, want);
    note(&want);
    // Without a pause and long enough the capture is placed. A placement is told too, so the frame
    // has its reason by the schedule.
    let placed = detail(&no_placement::capture(&[0..9; 1], 1_000_000));
    let early = "reason failure TIME-014 TOR-TXCAP-151 frame 6 vl=0x0011 distance=-1000000";
    assert!(placed.contains(&early.to_owned()), "{placed:?}");
    assert!(
        !placed.iter().any(|l| l.starts_with("reason not-judged ")),
        "{placed:?}"
    );
}

/// Five periods of the kit's table after a record of another sender, sent `ppm` too fast: frame k
/// of a period is record 4 x period + k + 1, those of VL 17 are 2, 6, 10, 14 and 18.
fn fast(ppm: i64) -> Vec<Rec> {
    let mut recs = testkit::recs(&testkit::run(&testkit::sample(), 5));
    for rec in &mut recs {
        rec.stamp_ns -= (rec.stamp_ns - testkit::T0_NS) / 1_000_000 * ppm;
    }
    let mut foreign = recs[0].clone();
    foreign.data[6] = 0;
    recs.insert(0, foreign);
    recs
}

/// The run on `recs`, whose output has `of_091` lines of TOR-TXCAP-091 and which the option does
/// not change; the detail lines of the placement and those of the BAG.
fn too_close(recs: &[Rec], of_091: usize) -> Vec<String> {
    let setup = setup_of(&testkit::sample(), recs, &[]);
    let (lines, status) = setup.run();
    assert_eq!(status, 1, "{lines:?}");
    let is_091 = |l: &&String| l.starts_with("FAIL TOR-TXCAP-091 ");
    assert_eq!(lines.iter().filter(is_091).count(), of_091, "{lines:?}");
    let ran = super::super::result::ran(&setup, Faults::default());
    assert_eq!(ran.output, lines.join("\n") + "\n");
    let mut detail = detail(&setup);
    let is_wanted = |l: &str| {
        let codes = [" TIME-020 ", " TIME-021 "];
        l.starts_with("placement ") || codes.iter().any(|code| l.contains(code))
    };
    detail.retain(|l| is_wanted(l));
    note(&detail);
    detail
}

/// The frames of VL 17 come 23 424 ns a BAG too early, 9985 ns more than the BAG allows: too little
/// for one with the four after it. The third is 75 000 ns late, which a placement allows, and so
/// too close to both after it. The text answer names the first pair, 10 and 14, at frame 14.
#[test]
pub(super) fn tor_txcap_152_a_frame_out_of_its_time_has_a_reason_alone() {
    let mut recs = fast(183);
    recs[9].stamp_ns += 75_000;
    let named = "reason failure TIME-020 TOR-TXCAP-152 frame 10 other=14 distance=127901576 \
                 least=127906402";
    assert_eq!(too_close(&recs, 1), ["placement fits=yes", named]);
    // So late that no placement fits: one is told, and the frame has its reason by the schedule.
    recs[9].stamp_ns += 500_000;
    assert_eq!(too_close(&recs, 1), ["placement fits=no"]);
    // The last two frames late too, so none is told.
    for rec in &mut recs[19..] {
        rec.stamp_ns += 500_000;
    }
    let named = "reason failure TIME-020 TOR-TXCAP-152 frame 10 other=14 distance=127401576 \
                 least=127906402";
    assert_eq!(too_close(&recs, 1), ["placement fits=no", named]);
}

/// One reason per VL, at the later frame of the first two, and no other for all after it.
#[test]
pub(super) fn tor_txcap_153_two_frames_too_close_have_one_reason_in_the_vl() {
    let want = |fits: &str, pairs: &[(u32, u32, u32)]| -> Vec<String> {
        let reason = |(frame, other, distance): &(u32, u32, u32)| {
            format!(
                "reason failure TIME-021 TOR-TXCAP-153 frame {frame} other={other} \
                 distance={distance} least=127906402"
            )
        };
        let head = format!("placement fits={fits}");
        std::iter::once(head)
            .chain(pairs.iter().map(reason))
            .collect()
    };
    // A placement fits. The BAG of VL 19 is 64 ms, and its first frame is too close to the third
    // one, not to the second.
    let pairs = [
        (6, 2, 127_872_000),
        (7, 3, 127_872_000),
        (8, 4, 127_872_000),
    ];
    assert_eq!(too_close(&fast(1000), 3), want("yes", &pairs));
    // The second and the third frame of VL 17 early, each too close to those before it. No frame
    // is in every such pair, so the first two are named. The last two frames, of VL 19, are late:
    // no placement is told.
    let mut recs = fast(0);
    recs[5].stamp_ns -= 1_000_000;
    recs[9].stamp_ns -= 1_500_000;
    recs.truncate(13);
    for rec in &mut recs[11..] {
        rec.stamp_ns += 500_000;
    }
    assert_eq!(too_close(&recs, 1), want("no", &[(6, 2, 127_000_000)]));
}

/// A run for each reason of a placement that is told; their other lines are in `run/tests/told.rs`.
#[test]
pub(super) fn tor_txcap_149_151_a_placement_told_has_its_reasons() {
    let entry = |count: u32| format!("entry 1 1 1 count={count} vl=0x0012 at=1.130000000");
    let row = |code, rest: &str, setup| Row {
        code,
        rest: rest.to_owned(),
        setup,
    };
    let early = "frame 6 vl=0x0011 distance=-60000000";
    let rows = [
        row(Code::Time014, early, told::one_early_and_a_pause()),
        row(
            Code::Time015,
            "frame 4 vl=0x0013 distance=5000000",
            told::one_late(),
        ),
        row(Code::Time016, &entry(1), told::one_missing()),
        row(Code::Time017, &entry(2), told::one_twice()),
    ];
    assert_has(&rows);
    note(rows.iter().map(line));
}

/// The run on `recs` with the losses `marks`, which fails: its reasons of the placement and of the
/// BAG, each its code, its place and the other frame, if there is one.
#[track_caller]
fn of_the_place(recs: &[Rec], marks: &[(usize, u32)]) -> Vec<String> {
    let setup = setup_of(&testkit::sample(), recs, marks);
    let (lines, status) = setup.run();
    assert_eq!(status, 1, "{lines:?}");
    let ran = super::super::result::ran(&setup, Faults::default());
    assert_eq!(ran.output, lines.join("\n") + "\n");
    let detail = detail(&setup);
    let of_reason = |l: &String| {
        let words: Vec<&str> = l.strip_prefix("reason ")?.split(' ').collect();
        let uid = words[2].strip_prefix("TOR-TXCAP-")?;
        let is_one = words[1] == "TIME-013" || ("149".."154").contains(&uid);
        let shown = |w: &&&str| !w.starts_with("distance=") && !w.starts_with("least=");
        let rest: Vec<&str> = words[3..].iter().filter(shown).copied().collect();
        is_one.then(|| format!("{} {}", words[1], rest.join(" ")))
    };
    detail.iter().filter_map(of_reason).collect()
}

/// The first eight frames of a run of the kit's table, one too few to tell a placement: those of a
/// period at 1, 2, 3 and 67 ms, of the VLs 17, 18, 19 and 19. Those of the indices of `moved` are
/// late by so many us.
fn eight(moved: &[(usize, i64)]) -> Vec<Rec> {
    let mut recs = testkit::recs(&testkit::run(&testkit::sample(), 2));
    for &(i, late_us) in moved {
        recs[i].stamp_ns += 1000 * late_us;
    }
    recs
}

/// The last two of twelve frames are 5 ms late, so none is told. The first of them fits on no clock
/// that the others allow. No frame breaks its BAG.
#[test]
pub(super) fn tor_txcap_150_a_run_of_which_no_placement_is_told_has_one_reason_of_it() {
    let mut recs = three_periods();
    recs[10].stamp_ns += 5_000_000;
    recs[11].stamp_ns += 5_000_000;
    assert_eq!(
        of_the_place(&recs, &[]),
        ["TIME-018 frame 11", "TIME-013 run"]
    );
    let row = |code, rest: &str, setup| Row {
        code,
        rest: rest.to_owned(),
        setup,
    };
    let paused = no_placement::capture(&[0..5, 5..8], 1_000_000);
    let rows = [
        row(
            Code::Time018,
            "frame 11",
            setup_of(&testkit::sample(), &recs, &[]),
        ),
        row(Code::Time019, "run", paused),
    ];
    assert_has(&rows);
    note(rows.iter().map(line));
}

/// Over a pause a placement is looked for and none fits. The last two frames are late, so none is
/// told; then a frame behind the pause has no VL too.
#[test]
fn tor_txcap_150_over_a_pause_the_first_frame_that_does_not_fit_is_named() {
    let (mut recs, marks) = kit_recs(&[0..9, 36..45], 0);
    for i in [16, 17] {
        recs[i].stamp_ns += 5_000_000;
    }
    let reasons = of_the_place(&recs, &marks);
    assert_eq!(reasons, ["TIME-018 frame 17", "TIME-013 run"]);
    recs[13].data[5] = 0x99;
    let reasons = of_the_place(&recs, &marks);
    assert_eq!(reasons, ["TIME-018 frame 14", "TIME-013 run"]);
}

/// One late frame that breaks the BAG, all others in time: its reason stands alone, where no
/// placement is taken and where none fits.
#[test]
fn tor_txcap_150_152_one_late_frame_has_its_reason_alone() {
    let late = [(3, 5000)];
    assert_eq!(
        of_the_place(&eight(&late), &[]),
        ["TIME-020 frame 4 other=7"]
    );
    // One of VL 18 late too, which breaks no BAG and fits on no clock that the others allow.
    let more = [(3, 5000), (5, 900)];
    let reasons = of_the_place(&eight(&more), &[]);
    assert_eq!(reasons, ["TIME-020 frame 4 other=7", "TIME-018 frame 6"]);
    // By 150 us, the frames of the other VLs by 76: within the spread limit of half of the frames,
    // so none is told.
    let mut recs = three_periods();
    recs[3].stamp_ns += 150_000;
    for i in [0, 1, 4, 5, 8, 9] {
        recs[i].stamp_ns += 76_000;
    }
    let reasons = of_the_place(&recs, &[]);
    assert_eq!(reasons, ["TIME-020 frame 4 other=7", "TIME-013 run"]);
}

/// The only two frames of a VL too close: all fit without one of them, whichever is out of its
/// time. Not with two such pairs in the run.
#[test]
fn tor_txcap_150_153_the_only_two_frames_too_close_have_their_reason_alone() {
    let early = of_the_place(&eight(&[(4, -1000)]), &[]);
    assert_eq!(early, ["TIME-021 frame 5 other=1"]);
    let late = of_the_place(&eight(&[(0, 500)]), &[]);
    assert_eq!(late, ["TIME-021 frame 5 other=1"]);
    let two = of_the_place(&eight(&[(4, -1000), (5, -500)]), &[]);
    let pairs = ["TIME-021 frame 5 other=1", "TIME-021 frame 6 other=2"];
    assert_eq!(two, ["TIME-018 frame 5", pairs[0], pairs[1]]);
}

/// Frames too close and a pause: those before it are looked at. They fit at once, or without a
/// frame of the only pair, or not when another pair lies behind the pause.
#[test]
fn tor_txcap_114_150_the_frames_behind_the_pause_are_not_looked_at() {
    let run = "TIME-019 run";
    let pair = "TIME-021 frame 5 other=1";
    let early = eight(&[(4, -1000)]);
    assert_eq!(of_the_place(&early, &[(4, 1)]), [pair, run]);
    assert_eq!(of_the_place(&early, &[(5, 1)]), [pair, run]);
    let two = eight(&[(4, -1000), (5, -500)]);
    let other = "TIME-021 frame 6 other=2";
    assert_eq!(
        of_the_place(&two, &[(5, 1)]),
        ["TIME-018 frame 5", pair, other]
    );
    assert_eq!(of_the_place(&two, &[(4, 1)]), [pair, other, run]);
}

#[test]
pub(super) fn tor_txcap_158_a_table_that_sends_nothing_on_the_network_has_no_limits() {
    let mut t = testkit::sample();
    for vl in &mut t.vls {
        vl.networks = 2;
    }
    let setup = setup_of(&t, &three_periods(), &[]);
    assert_refused(&setup, "none", &[(Code::Table001, "run")]);
}

/// The kit's table with VL 17 sent every ms and VL 18 every 2 ms.
fn two_fast_vls() -> Table {
    let mut t = testkit::sample_every_ms();
    t.vls[1].bag_ms = 2;
    t.entries.retain(|e| e.vl != 1);
    let action = t.entries[0].action;
    let every_2_ms = (0..64).map(|k| Entry {
        time_us: 250 + 2000 * k,
        vl: 1,
        action,
    });
    t.entries.extend(every_2_ms);
    t.entries.sort_by_key(|e| e.time_us);
    t
}

/// Each VL by its own distance: that of VL 19 is 64 ms. Ls is 76 160 + 1 + 2 x `acc_ns`.
#[test]
pub(super) fn tor_txcap_158_each_vl_whose_distance_the_spread_limit_reaches_has_its_reason() {
    let t = two_fast_vls();
    let recs = testkit::recs(&testkit::run(&t, 1));
    let both = [
        (Code::Table002, "vl 0x0011 limit=2076161 distance=1000000"),
        (Code::Table002, "vl 0x0012 limit=2076161 distance=2000000"),
    ];
    assert_refused(&with_acc(&t, &recs, &[], 1_000_000), "none", &both);
    // At the distance of the second and below it: the least Ls that reaches the first, 1 000 001.
    let one = [(Code::Table002, "vl 0x0011 limit=1000001 distance=1000000")];
    assert_refused(&with_acc(&t, &recs, &[], 461_920), "none", &one);
}

/// Three frames, a pause of an hour and more, three frames: a period has 4 entries.
#[test]
pub(super) fn tor_txcap_158_every_segment_too_short_and_every_pause_too_long_has_its_reason() {
    let setup = Setup::n().kit(&[0..3, 40..43], HOUR_NS);
    // Frame 3 is sent at 3 ms, frame 4 at 1 ms ten periods later.
    let long = "frame 4 before=3 step=3601278000000";
    let reasons = [
        (Code::Time007, "frame 1 frames=3 least=4"),
        (Code::Time007, "frame 4 frames=3 least=4"),
        (Code::Time009, long),
        (Code::Time008, "run frames=3 least=9"),
    ];
    assert_refused(&setup, "none", &reasons);
    // Each alone.
    let short = Setup::n().kit(&[0..9, 40..43], 0);
    assert_refused(
        &short,
        "none",
        &[(Code::Time007, "frame 10 frames=3 least=4")],
    );
    let none_long = Setup::n().kit(&[0..8, 40..44], 0);
    assert_refused(
        &none_long,
        "none",
        &[(Code::Time008, "run frames=8 least=9")],
    );
    let paused = Setup::n().kit(&[0..9, 9..13], HOUR_NS);
    let step = "frame 10 before=9 step=3600001000000";
    assert_refused(&paused, "none", &[(Code::Time009, step)]);
}

/// No entry went by in the second pause, before frame 14, for certain. The others are of 4690
/// periods from the first segment to the next one, so a period less in both fits one clock.
#[test]
pub(super) fn tor_txcap_158_every_pause_in_doubt_has_its_reason() {
    let setup = Setup::n().kit(&[0..9, 18_761..18_765, 18_765..18_770, 37_521..37_525], 0);
    let reasons = [
        (Code::Time010, "frame 10 before=9"),
        (Code::Time010, "frame 19 before=18"),
    ];
    assert_refused(&setup, "several", &reasons);
}

/// Of two groups with a cause the lower one alone gives its reasons, whatever the other finds.
#[test]
pub(super) fn tor_txcap_158_the_reasons_are_those_of_the_lowest_group() {
    // A segment too short after a pause in doubt.
    let short = Setup::n().kit(&[0..9, 18_761..18_764], 0);
    assert_refused(
        &short,
        "none",
        &[(Code::Time007, "frame 10 frames=3 least=4")],
    );
    // No limits, and two frames alone.
    let t = testkit::sample_every_ms();
    let recs = testkit::recs(&testkit::run(&t, 1));
    let limits = with_acc(&t, &recs[..2], &[], 461_920);
    let reason = "vl 0x0011 limit=1000001 distance=1000000";
    assert_refused(&limits, "none", &[(Code::Table002, reason)]);
}

/// Three periods of the kit's table of the largest J, all frames from the one of index `at` on
/// later, so that it comes `step_ns` after the one before.
fn stepped(at: usize, step_ns: i64) -> Vec<Rec> {
    let mut recs = testkit::recs(&testkit::run(&testkit::sample_most_jitter(), 3));
    let late_ns = recs[at - 1].stamp_ns + step_ns - recs[at].stamp_ns;
    for rec in &mut recs[at..] {
        rec.stamp_ns += late_ns;
    }
    recs
}

/// By hand: (10^9 - 5000) / (10^9 + 10^5) of 1.5 and of 2 ms are 1 499 842.52 and 1 999 790.02 ns,
/// J + 2 x acc is 504 000 ns. The frames 2, 3 and 5 are of VL 17, at 1, 2 and 3 ms, frame 4 is of
/// VL 18 at 2.5 ms.
#[test]
pub(super) fn tor_txcap_109_158_a_step_that_could_hide_a_frame_has_a_reason_for_each_vl() {
    let t = testkit::sample_most_jitter();
    let (later, earlier) = (Code::Time011, Code::Time012);
    for (at, step_ns, want) in [
        (
            4,
            995_843,
            vec![(later, "frame 5 before=4 step=995843 least=995843")],
        ),
        (
            3,
            995_843,
            vec![(earlier, "frame 4 before=3 step=995843 least=995843")],
        ),
        (
            2,
            1_495_791,
            vec![
                (later, "frame 3 before=2 step=1495791 least=1495791"),
                (earlier, "frame 3 before=2 step=1495791 least=1495791"),
            ],
        ),
    ] {
        assert_refused(&setup_of(&t, &stepped(at, step_ns), &[]), "yes", &want);
        let (lines, status) = setup_of(&t, &stepped(at, step_ns - 1), &[]).run();
        assert_eq!(status, 0, "{at}: {lines:?}");
    }
}

/// A failure elsewhere: the run ends `FAIL`, and its file tells of the step too.
#[test]
pub(super) fn tor_txcap_143_a_run_that_fails_has_the_reasons_of_its_steps_too() {
    let mut recs = stepped(3, 995_843);
    recs[0].data[24] ^= 1;
    let rest = "frame 4 before=3 step=995843 least=995843".to_owned();
    assert_has(&[Row {
        code: Code::Time012,
        rest,
        setup: setup_of(&testkit::sample_most_jitter(), &recs, &[]),
    }]);
}
