// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The words for what was not right, each alone and together, on the network they belong to.

use super::*;

/// The words of a sending that `change` has changed 1.5 s after `begun`, and the first frame of each
/// network that is known to be missing.
fn words(change: fn(&mut Stage)) -> ([String; 2], [Option<u64>; 2]) {
    let played = play(begins_and_ends().on("begun", 1_500 * MS, change));
    let first = |port: &SentPort| port.first.map(u64::from);
    let [a, b] = played.sent() else { panic!() };
    (played.words(), [first(a), first(b)])
}

/// A short cut, in which the frames in the card are lost uncounted.
fn cut(stage: &mut Stage, port: &str) {
    stage.host.cut(port);
    stage.host.join_at_once(port);
}

/// The frame number 400 is refused each time.
fn refuse_one(stage: &mut Stage, port: &str) {
    stage.host.port(port).wire.refuses = vec![399];
}

/// Another program sends a frame.
fn miscount(stage: &mut Stage, port: &str) {
    stage.host.port(port).wire.counted += 1;
}

/// Its clock is 150 us off.
fn put_off(stage: &mut Stage, port: &str) {
    stage.host.port(port).clock.step(150_000);
}

#[test]
fn each_alone_on_its_network() {
    let one = |change, a: &str, b: &str| {
        let (words, first) = words(change);
        assert_eq!(words, [a, b]);
        first
    };
    let first = one(|stage| cut(stage, "tx2"), "", "link");
    assert!(first[0].is_none() && first[1].is_some());
    let first = one(|stage| refuse_one(stage, "tx1"), "late", "");
    assert_eq!(first, [Some(400), None]);
    assert_eq!(one(|stage| miscount(stage, "tx2"), "", "count"), [None; 2]);
    assert_eq!(one(|stage| put_off(stage, "tx1"), "clock", ""), [None; 2]);
}

/// Nobody knows then how many frames went out, and the caller is told so.
#[test]
fn a_count_that_cannot_be_read_at_the_end() {
    let unread = |stage: &mut Stage| {
        stage.host.port("tx1").unread = Some(crate::sim::Unread::Count);
    };
    let played = play(begins_and_ends().on("begun", 1_500 * MS, unread));
    assert_eq!(played.words(), ["count", ""]);
    let sent = played.sent().iter().map(|port| port.sent);
    assert_eq!(sent.collect::<Vec<_>>(), [None, Some(COUNT)]);
}

#[test]
fn a_stop_is_on_both() {
    let (stopped, first) = words(|stage| stage.say_command(&Command::End {}));
    assert_eq!(stopped, ["stopped", "stopped"]);
    assert!(first[0].is_some() && first[1].is_some());
}

#[test]
fn two_on_one_network_and_different_ones_on_each() {
    let (both, first) = words(|stage| {
        refuse_one(stage, "tx2");
        put_off(stage, "tx2");
    });
    assert_eq!(
        (both, first),
        (["", "late,clock"].map(str::to_owned), [None, Some(400)])
    );
    let (each, _) = words(|stage| {
        miscount(stage, "tx1");
        refuse_one(stage, "tx2");
    });
    assert_eq!(each, ["count", "late"]);
    let (each, _) = words(|stage| {
        cut(stage, "tx1");
        stage.say_command(&Command::End {});
    });
    assert_eq!(each, ["link,stopped", "stopped"]);
}

/// What goes wrong outside the time of a cut has its word beside `link`. A late frame is tested with the cuts of
/// the sending.
#[test]
fn a_clock_and_a_count_beside_a_cut() {
    let words = |change: fn(&mut Stage, &str)| {
        let stage = begins_and_ends()
            .on("begun", 1_500 * MS, |stage| cut(stage, "tx1"))
            // The port has been back for a second.
            .on("begun", 3_500 * MS, move |stage| change(stage, "tx1"));
        play(stage).words()
    };
    assert_eq!(words(put_off), ["link,clock", ""]);
    assert_eq!(words(miscount), ["link,count", ""]);
}
