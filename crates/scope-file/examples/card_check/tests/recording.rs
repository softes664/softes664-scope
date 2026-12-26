// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The frames of a recording against those sent, and the end of its file.

use super::*;

/// The numbers of matched, missing, repeated, changed, foreign and misplaced frames.
fn counts(o: &Outcome) -> [i64; 6] {
    [
        "matched",
        "missing",
        "twice",
        "changed",
        "foreign",
        "out_of_order",
    ]
    .map(|k| o.number(&format!("frames_{k}")))
}

#[test]
fn a_good_recording_passes() {
    let o = Bench::new().check(&[]).passes();
    assert_eq!(o.number("frames_sent"), 24 * 56);
    assert_eq!(o.number("frames_recorded"), 24 * 56);
    assert_eq!(counts(&o), [24 * 56, 0, 0, 0, 0, 0]);
    assert_eq!(o.get("card"), Some(CARD));
    assert!(o.get("set_up").unwrap().contains(LINE));
    for key in [
        "card_drops",
        "socket_drops",
        "link_losses",
        "damaged_frames",
    ] {
        assert_eq!(o.number(key), 0);
    }
    assert_eq!(o.get("stamp_acc_ns"), None, "no clocks, no figure");
}

#[test]
fn a_missing_frame_fails() {
    let mut b = Bench::new();
    b.frames.remove(100);
    let launch = b.sendings[0].log[100].0;
    let o = b.check(&[]).fails_with(&[&format!(
        "1 frames sent are missing, the first with the launch time {launch}"
    )]);
    assert_eq!(counts(&o), [1343, 1, 0, 0, 0, 0]);
}

#[test]
fn the_first_and_the_last_frame_missing_fail_too() {
    for at in [0, 1343] {
        let mut b = Bench::new();
        b.frames.remove(at);
        let o = b.check(&[]).fails_with(&["1 frames sent are missing"]);
        assert_eq!(counts(&o), [1343, 1, 0, 0, 0, 0]);
    }
}

#[test]
fn a_frame_twice_fails() {
    let mut b = Bench::new();
    let mut again = b.frames[100].clone();
    again.stamp_ns += 10;
    b.frames.insert(101, again);
    let o = b
        .check(&[])
        .fails_with(&["1 frames of the file are there twice"]);
    assert_eq!(counts(&o), [1344, 0, 1, 0, 0, 0]);
}

#[test]
fn a_changed_frame_fails() {
    // a byte of the data, a byte of the address, a byte less
    for change in [
        (|b| b[50] ^= 1) as fn(&mut Vec<u8>),
        |b| b[5] ^= 1,
        |b| b.truncate(b.len() - 1),
    ] {
        let mut b = Bench::new();
        change(&mut b.frames[100].bytes);
        let o = b.check(&[]).fails_with(&[
            "1 frames of the file have other bytes than sent, the first is its frame 101",
        ]);
        assert_eq!(counts(&o), [1343, 0, 0, 1, 0, 0]);
    }
}

#[test]
fn a_foreign_frame_fails() {
    let mut b = Bench::new();
    let stamp_ns = b.frames[100].stamp_ns + 10;
    b.frames.insert(
        101,
        Frame {
            bytes: vec![0xAB; 61],
            stamp_ns,
            losses: 0,
        },
    );
    let o = b
        .check(&[])
        .fails_with(&["1 frames of the file were not sent"]);
    assert_eq!(counts(&o), [1344, 0, 0, 0, 1, 0]);
}

#[test]
fn a_frame_out_of_order_is_the_only_one_at_fault() {
    for (from, to) in [(100, 105), (105, 100), (0, 3), (1343, 1000)] {
        let mut b = Bench::new();
        // the stamps stay, so they rise
        let bytes = b.frames[from].bytes.clone();
        let mut all: Vec<Vec<u8>> = b.frames.iter().map(|f| f.bytes.clone()).collect();
        all.remove(from);
        all.insert(to, bytes);
        for (f, bytes) in b.frames.iter_mut().zip(all) {
            f.bytes = bytes;
        }
        let o = b.check(&[]).fails_with(&[&format!(
            "1 frames of the file are out of order, the first is its frame {}",
            to + 1
        )]);
        assert_eq!(counts(&o), [1343, 0, 0, 0, 0, 1]);
    }
}

#[test]
fn faults_side_by_side_are_told_apart() {
    let mut b = Bench::new();
    b.frames[200].bytes[60] ^= 1;
    b.frames.remove(202);
    b.frames.remove(100);
    let o = b.check(&[]).fails_with(&[
        "2 frames sent are missing",
        "1 frames of the file have other",
    ]);
    assert_eq!(counts(&o), [1341, 2, 0, 1, 0, 0]);
}

#[test]
fn a_recording_of_something_else_fails() {
    let mut b = Bench::new();
    b.frames.clear();
    b.check(&[]).fails_with(&["1344 frames sent are missing"]);
}

#[test]
fn stamps_that_do_not_rise_fail() {
    let mut b = Bench::new();
    b.frames[100].stamp_ns = b.frames[99].stamp_ns;
    b.check(&[])
        .fails_with(&["1 stamps do not rise, the first is that of frame 101"]);
}

#[test]
fn drops_and_losses_fail() {
    let mut b = Bench::new();
    let totals = b.totals.as_mut().unwrap();
    (totals.card_drops, totals.socket_drops) = (1, 2);
    (totals.losses, totals.damaged) = (3, 4);
    b.frames[100].losses = 3;
    let o = b.check(&[]).fails_with(&[
        "card_drops: 1, not 0",
        "socket_drops: 2, not 0",
        "link_losses: 3, not 0",
        "damaged_frames: 4, not 0",
        "the marks tell of 3 losses of the link, not of 0",
    ]);
    assert_eq!(o.get("mark"), Some("101 3"));
}

#[test]
fn a_file_that_is_not_whole_fails() {
    let mut b = Bench::new();
    let whole = b.file();
    let reason = ["the file is not whole"];
    b.check_file(&whole[..whole.len() - 1], &[])
        .fails_with(&reason);
    let after = [&whole[..], &[0; 4]].concat();
    b.check_file(&after, &[]).fails_with(&reason);
    b.totals = None;
    let o = b.check(&[]).fails_with(&reason);
    assert_eq!(o.get("card_drops"), Some("-"));
}

#[test]
fn a_damaged_file_fails_with_its_place() {
    let b = Bench::new();
    let mut file = b.file();
    let last = file.len() - 1;
    file[last] ^= 1;
    b.check_file(&file, &[])
        .fails_with(&["the file is damaged: pcapng block at byte", "not whole"]);
}

#[test]
fn another_set_up_line_fails() {
    let set = |from: &str, to: &str| {
        let mut b = Bench::new();
        b.set_up = b.set_up.replace(from, to);
        b.check(&[])
    };
    set("mode=adapter", "mode=host").fails_with(&["does not name mode adapter"]);
    set("8086:1521", "8086:150e").fails_with(&["names another card"]);
    set("softes664-capture/1", "a comment").fails_with(&["no set-up line"]);
}

#[test]
fn the_set_up_line_holds_a_line_of_the_configuration_file() {
    let b = Bench::new();
    let config = b.path("config");
    let config_arg = config.display().to_string();
    let other = LINE.replace("1521", "150e");
    fs::write(&config, format!("{other}\n{LINE}\n")).unwrap();
    b.check(&["--config", &config_arg]).passes();
    fs::write(&config, format!("{other}\n{LINE}x\n")).unwrap();
    b.check(&["--config", &config_arg])
        .fails_with(&["holds no line of the configuration file"]);
}
