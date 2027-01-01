// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The ways in which a run ends early, at each point of it.

use super::*;

/// The caller is gone.
fn leave(stage: &mut Stage) {
    stage.caller = None;
}

/// It says `end`.
fn end(stage: &mut Stage) {
    stage.say_command(&Command::End {});
}

/// The program is told to end.
fn terminate(stage: &mut Stage) {
    stage.told_to_end = true;
}

/// What ends a run.
type Way = fn(&mut Stage);

/// Each, and whether it is the caller.
const WAYS: [(Way, bool); 3] = [(leave, true), (end, true), (terminate, false)];

/// The last answer, when nothing was begun.
fn last(by_the_caller: bool) -> &'static str {
    if by_the_caller { "ended" } else { "refused" }
}

/// While the first port waits for its link: the second one is not touched any more.
#[test]
fn an_end_while_the_ports_are_set() {
    for (way, by_the_caller) in WAYS {
        let played = play(begins().at(SECOND, way));
        assert_eq!(played.heard(), ["hello", last(by_the_caller)]);
        assert_eq!(played.end.why.is_none(), by_the_caller);
        let mut changes = played.stage.host.changes.iter();
        assert!(changes.all(|(name, _)| name == "tx1"));
    }
}

/// While the clocks are read, before `begin`, and while the links are awaited after it.
#[test]
fn an_end_before_the_first_frame() {
    for (way, by_the_caller) in WAYS {
        let last = last(by_the_caller);
        // Each port has its link after 3 s.
        let played = play(begins().at(6_500 * MS, way));
        assert_eq!(played.heard(), ["hello", last]);

        let played = play(Stage::new().on("ready", 5 * SECOND, way));
        assert_eq!(played.heard(), ["hello", "ready", last]);
        assert!(played.between("ready", last) < 5_200 * MS);

        let stage = begins()
            .on("ready", 400 * MS, |stage| stage.host.cut("tx1"))
            .on("ready", 5 * SECOND, way);
        let played = play(stage);
        assert_eq!(played.heard(), ["hello", "ready", last]);
        assert_eq!(played.end.why.is_none(), by_the_caller);
        assert_eq!(played.handed("tx2"), 0);
    }
}

#[test]
fn an_end_while_frames_are_sent() {
    for (way, _) in WAYS {
        let played = play(begins().on("begun", 2 * SECOND, way));
        assert_eq!(played.heard(), ["hello", "ready", "begun", "sent", "ended"]);
        assert_eq!(played.words(), ["stopped", "stopped"]);
        for port in played.sent() {
            // What was handed over goes out, 0.4 s of it.
            let sent = port.sent.unwrap();
            assert!((400..=422).contains(&sent), "{sent}");
            assert_eq!(port.first.map(u64::from), Some(sent + 1));
        }
        assert!(played.between("begun", "sent") < 2_650 * MS);
        assert!(played.between("sent", "ended") < 200 * MS);
    }
}

#[test]
fn an_end_after_the_last_frame_changes_nothing_of_the_result() {
    for (way, _) in WAYS {
        let played = play(begins().on("sent", 3 * SECOND, way));
        assert_eq!(played.heard(), ["hello", "ready", "begun", "sent", "ended"]);
        assert_eq!(played.words(), ["", ""]);
        assert_eq!(played.changed_after_ready(), []);
        let waited = played.between("sent", "ended");
        assert!((3 * SECOND..3_200 * MS).contains(&waited), "{waited:?}");
    }
}

#[test]
fn a_caller_that_says_nothing_for_10_min() {
    let ten = Duration::from_mins(10);
    let played = play(Stage::new());
    assert_eq!(played.heard(), ["hello", "ready", "refused"]);
    assert_eq!(played.end.why, Some(Refusal::Silence(ten)));
    let waited = played.between("ready", "refused");
    assert!((ten..ten + SECOND).contains(&waited), "{waited:?}");

    let played = play(begins());
    assert_eq!(played.heard(), ["hello", "ready", "begun", "sent", "ended"]);
    assert_eq!(played.words(), ["", ""]);
    let waited = played.between("sent", "ended");
    assert!((ten..ten + SECOND).contains(&waited), "{waited:?}");
    // Nothing is done to the clocks all the time.
    assert_eq!(played.changed_after_ready(), []);
}

/// Every change up to `ready`: one that is refused is the cause, and all before it is put back.
#[test]
fn a_change_that_is_refused() {
    let changes = play(begins_and_ends()).first("ready").changes;
    assert_eq!(changes, 14, "seven of each port");
    for at in 0..changes {
        let mut stage = begins_and_ends();
        stage.host.end = Some((at, crate::sim::End::Fault));
        let played = play(stage);
        assert_eq!(played.heard(), ["hello", "refused"], "{at}");
        let cause = played.end.why.unwrap().to_string();
        assert!(cause.contains(&os_error().to_string()), "{at}: {cause}");
    }
}

#[test]
fn what_is_in_the_way_between_the_settings_and_the_first_frame() {
    let refused = |stage: Stage| {
        let played = play(stage);
        assert_eq!(played.heard().last(), Some(&"refused"));
        assert_eq!(played.handed("tx1"), 0);
        played.end.why.unwrap()
    };
    let mut stage = begins();
    stage.host.port("tx2").clock.noise_ns = 20_000;
    assert_eq!(refused(stage), Refusal::UnevenClocks(RIGHT_WITHIN));
    let mut stage = begins();
    stage.host.port("tx2").clock.window_ns = 5_001;
    assert_eq!(refused(stage), Refusal::UnevenClocks(RIGHT_WITHIN));

    let unread = |stage: &mut Stage| {
        stage.host.port("tx2").unread = Some(crate::sim::Unread::Clock);
    };
    let why = Refusal::of_port("tx2", PortRefusal::Unread(os_error()));
    assert_eq!(refused(begins().at(6_500 * MS, unread)), why);

    let no_right = |stage: &mut Stage| stage.host.real_time = false;
    let stage = begins().on("ready", MS, no_right);
    assert_eq!(refused(stage), Refusal::NoRealTime(os_error()));

    let begin = |stage: &mut Stage| stage.say_command(&Command::Begin {});
    let out_of_turn = Refusal::Request(BadRequest::OutOfTurn);
    assert_eq!(refused(begins().at(SECOND, begin)), out_of_turn);
    let junk = |stage: &mut Stage| {
        let caller = stage.caller.as_ref().unwrap();
        caller.send(Ok(b"begin\n".to_vec())).unwrap();
    };
    let why = refused(Stage::new().on("ready", MS, junk));
    assert!(matches!(why, Refusal::Request(BadRequest::NoCommand(_))));
}

/// It has gone without a word, and its input is still open.
#[test]
fn a_caller_that_cannot_be_told_that_it_has_begun() {
    let deaf = |stage: &mut Stage| *stage.output.0.lock().unwrap() = None;
    let played = play(begins().on("ready", MS, deaf));
    assert_eq!(played.heard(), ["hello", "ready"]);
    assert_eq!((played.handed("tx1"), played.handed("tx2")), (0, 0));
}

#[test]
fn what_is_not_put_back_is_named() {
    let breaks = |stage: &mut Stage| {
        stage.host.broken = Some(("tx1", Change::Ethtool(Part::Pause)));
    };
    let left = vec![format!("port tx1: {}", os_error())];
    let played = play_and_leave(begins_and_ends().on("sent", MS, breaks));
    assert_eq!(played.first("ended").answer, Answer::Ended { left });

    let played = play_and_leave(
        Stage::new()
            .on("ready", MS, breaks)
            .on("ready", SECOND, terminate),
    );
    let Answer::Refused { cause } = &played.first("refused").answer else {
        unreachable!()
    };
    assert!(cause.contains(&os_error().to_string()), "{cause}");
}

/// A failure of this program itself is put back as any other end.
#[test]
fn a_program_that_fails() {
    let fail = |_: &mut Stage| panic!("a failure that this test makes");
    let has_failed = |played: &Played| matches!(played.end.why, Some(Refusal::Failed(_)));
    for at in [SECOND, 6_500 * MS] {
        let played = play(begins().at(at, fail));
        assert_eq!(played.heard(), ["hello", "refused"]);
        assert!(has_failed(&played));
    }
    let played = play(begins().on("begun", 2 * SECOND, fail));
    assert_eq!(played.heard(), ["hello", "ready", "begun", "ended"]);
    assert!(has_failed(&played));
    let played = play(begins().on("sent", 2 * SECOND, fail));
    assert_eq!(played.heard(), ["hello", "ready", "begun", "sent", "ended"]);
}
