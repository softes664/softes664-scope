// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The command line, the inputs that cannot be read, and the options for the single cases: frames
//! up to a time, an exit status, losses of the link and their mark.

use super::*;

/// The launch time of frame `i`, as an argument.
fn launch(b: &Bench, i: usize) -> String {
    b.sendings[0].log[i].0.to_string()
}

#[test]
fn a_recording_may_end_after_the_time_asked_for() {
    let mut b = Bench::new();
    b.frames.truncate(1200);
    let until = launch(&b, 1100);
    let o = b.check(&["--until", &until]).passes();
    assert_eq!(o.number("frames_outside"), 144);
    assert_eq!(o.number("frames_missing"), 0);
    // the last frame at that very time is asked for
    b.check(&["--until", &launch(&b, 1199)]).passes();
    b.check(&["--until", &launch(&b, 1200)])
        .fails_with(&["1 frames sent are missing"]);
}

#[test]
fn a_gap_after_the_time_asked_for_fails() {
    let mut b = Bench::new();
    b.frames.truncate(1200);
    b.frames.remove(1150);
    let until = launch(&b, 1100);
    let at = launch(&b, 1150);
    b.check(&["--until", &until]).fails_with(&[&format!(
        "1 frames sent are missing, the first with the launch time {at}"
    )]);
}

#[test]
fn a_frame_before_the_time_asked_for_must_be_there() {
    let mut b = Bench::new();
    b.frames.truncate(1200);
    b.frames.remove(50);
    let until = launch(&b, 1100);
    b.check(&["--until", &until])
        .fails_with(&["1 frames sent are missing"]);
}

#[test]
fn a_recording_may_begin_before_the_time_asked_for() {
    let mut b = Bench::new();
    b.frames.drain(..200);
    let o = b.check(&["--from", &launch(&b, 250)]).passes();
    assert_eq!(o.number("frames_outside"), 200);
    b.check(&["--from", &launch(&b, 199)])
        .fails_with(&["1 frames sent are missing"]);
    // a gap before it is none that is allowed
    b.frames.remove(20);
    b.check(&["--from", &launch(&b, 250)])
        .fails_with(&["1 frames sent are missing"]);
}

#[test]
fn a_recorder_that_gave_up_as_expected_passes() {
    let mut b = Bench::new();
    b.status = 1;
    b.totals = None;
    b.frames.truncate(1200);
    let until = launch(&b, 1100);
    let wanted = ["--want-status", "1", "--until", &until];
    b.check(&wanted).passes();
    // its last block may be cut
    let file = b.file();
    let o = b.check_file(&file[..file.len() - 5], &wanted).passes();
    assert_eq!(o.number("frames_recorded"), 1199);
    // or a reading of the clock
    let file = [file, reading()].concat();
    let o = b.check_file(&file, &wanted).passes();
    assert_eq!(o.number("frames_recorded"), 1200);
}

#[test]
fn another_exit_status_than_expected_fails() {
    let mut b = Bench::new();
    b.check(&["--want-status", "1"]).fails_with(&[
        "exit status 0, not 1",
        "its closing block, though the recorder gave up",
    ]);
    b.status = 1;
    b.check(&[]).fails_with(&["exit status 1, not 0"]);
    b.status = 143;
    b.check(&[]).fails_with(&["exit status 143, not 0"]);
}

/// Two sendings of the same frames with a loss of the link between them.
fn two_sendings() -> Bench {
    let mut b = Bench::new();
    b.send(schedule(24, Vec::new()), T0 + 5 * SECOND, tai, tai);
    b.frames[1344].losses = 1;
    let totals = b.totals.as_mut().unwrap();
    // what the loss itself damages is no fault
    (totals.losses, totals.damaged) = (1, 2);
    b
}

#[test]
fn a_loss_between_two_sendings_is_marked_at_the_second() {
    let b = two_sendings();
    let o = b.check(&["--losses", "1", "--mark", "2"]).passes();
    assert_eq!(o.number("frames_matched"), 2 * 1344);
    assert_eq!(o.get("mark"), Some("1345 1"));
    assert_eq!(o.number("damaged_frames"), 2);
    b.check(&["--losses", "1"]).passes();
}

#[test]
fn a_mark_elsewhere_fails() {
    let mark = ["--losses", "1", "--mark", "2"];
    let reason = "no single mark of 1 losses at the first frame of sending 2";
    let mut b = two_sendings();
    b.check(&["--losses", "1", "--mark", "1"])
        .fails_with(&["at the first frame of sending 1"]);
    b.frames[1344].losses = 0;
    b.check(&mark).fails_with(&[reason]);
    b.frames[1345].losses = 1;
    b.check(&mark).fails_with(&[reason]);
    b.frames[1344].losses = 1;
    b.check(&mark)
        .fails_with(&["the marks tell of 2 losses", reason]);
}

#[test]
fn another_number_of_losses_fails() {
    let mut b = two_sendings();
    b.check(&["--losses", "2"])
        .fails_with(&["link_losses: 1, not 2"]);
    b.totals.as_mut().unwrap().losses = 2;
    b.check(&["--losses", "1"])
        .fails_with(&["link_losses: 2, not 1"]);
}

#[test]
fn a_frame_lost_in_one_of_two_equal_sendings_is_told() {
    let mut b = two_sendings();
    b.frames.remove(1400);
    let at = b.sendings[1].log[1400 - 1344].0;
    b.check(&["--losses", "1", "--mark", "2"])
        .fails_with(&[&format!("the first with the launch time {at}")]);
}

#[test]
fn a_recorded_frame_stands_for_one_frame_sent() {
    let mut b = two_sendings();
    // nothing of the second sending, whose last frame is the same as the last one recorded
    b.frames.truncate(1344);
    let o = b
        .check(&["--losses", "1"])
        .fails_with(&["1344 frames sent are missing"]);
    assert_eq!(o.number("frames_matched"), 1344);
}

/// The error of the command line `args`.
fn wrong(args: &[&str]) -> String {
    let args: Vec<OsString> = args.iter().map(OsString::from).collect();
    run(&args).map(|o| o.text).expect_err("refused")
}

#[test]
fn a_wrong_command_line_is_refused_with_the_usage() {
    let good = [
        "run",
        "--recording",
        "r",
        "--status",
        "0",
        "--sent",
        "s",
        "l",
    ];
    for (more, why) in [
        (&["--status", "0"][..], "--status is given twice"),
        (&["--sent", "s"], "--sent is missing a value"),
        (&["--colour", "1"], "--colour is no option of run"),
        (&["--until", "soon"], "--until: \"soon\" is no number"),
        (&["--losses", "-1"], "--losses"),
        (&["--want-status", "2"], "--want-status is 0 or 1"),
        (&["--mark", "2", "--losses", "1"], "--mark 2"),
        (&["--mark", "1"], "--mark needs --losses"),
        (&["--clocks", "c"], "go together"),
        (&["--tx-clock", "a", "--rx-clock", "b"], "go together"),
    ] {
        let e = wrong(&[&good[..], more].concat());
        assert!(e.contains(why) && e.contains("usage: "), "{more:?}: {e}");
    }
    for args in [
        &[][..],
        &["check"],
        &["run"],
        &good[..5],
        &good[..3],
        &["rate", "--clocks", "c"],
        &["rate", "--ntp", "n"],
        &["rate", "--clocks", "c", "--ntp", "n", "--sent", "s"],
    ] {
        let e = wrong(args);
        assert!(e.contains("usage: "), "{args:?}: {e}");
    }
}

#[test]
fn an_input_that_cannot_be_read_is_refused_by_name() {
    let b = Bench::new();
    let args = b.write(&b.file());
    assert!(run(&args).is_ok());
    let refused = |name: &str, bytes: &[u8]| {
        let args = b.write(&b.file());
        fs::write(b.path(name), bytes).unwrap();
        let e = run(&args).map(|o| o.text).expect_err("refused");
        assert!(e.contains(name) && !e.contains("usage: "), "{e}");
    };
    let sch = fs::read(b.path("0.sch")).unwrap();
    let log = fs::read_to_string(b.path("0.log")).unwrap();
    refused("0.sch", b"SCOPESCH");
    refused("0.sch", &[b"SCOPETAB", &sch[8..]].concat());
    refused("0.sch", &sch[..12]);
    refused("0.sch", &sch[..sch.len() - 1]);
    // the flag of the first record: its own FCS
    let mut own = sch.clone();
    own[12 + 10] = 1;
    refused("0.sch", &own);

    let line = log.lines().next().unwrap();
    for other in ["", "0 1", "1 5 6", "0 5 nofcs", "0 x 6", "0 5 6 7", "0 5 6"] {
        refused("0.log", log.replacen(line, other, 1).as_bytes());
    }
    refused("0.log", &log.as_bytes()[..log.len() / 2]);
    refused("0.log", format!("{log}1344 5 6\n").as_bytes());

    let args = b.write(&b.file());
    fs::write(b.path("0.sch"), &sch[..12]).unwrap();
    fs::write(b.path("0.log"), "").unwrap();
    let e = run(&args).map(|o| o.text).expect_err("refused");
    assert!(e.contains("0.sch: no frame"), "{e}");

    for name in ["rec.pcapng", "0.sch", "0.log"] {
        let args = b.write(&b.file());
        fs::remove_file(b.path(name)).unwrap();
        let e = run(&args).map(|o| o.text).expect_err("refused");
        assert!(e.contains(name), "{e}");
    }
}

#[test]
fn sendings_in_the_wrong_order_are_refused() {
    let mut b = two_sendings();
    b.sendings.swap(0, 1);
    let e = run(&b.write(&b.file())).map(|o| o.text).unwrap_err();
    assert!(e.contains("before the sending given before it"), "{e}");
}
