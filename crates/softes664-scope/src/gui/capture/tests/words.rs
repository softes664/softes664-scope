// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The plain words of failures.

use std::sync::atomic::AtomicBool;
use std::time::Duration;

use super::{error, refusal_of_an_older_agent, texts_of};
use crate::gui::capture::machine::Line;
use crate::gui::capture::own::Taken;
use crate::gui::capture::words::*;
use crate::remote::address::Address;
use crate::remote::client::{BadTable, Error, Session, Timeouts, Unreached};
use crate::remote::proto::{self, CardFault, CardLeft, Event};

fn unreachable(address: &str, why: Unreached) -> Error {
    let address = address.into();
    Error::Unreachable { address, why }
}

fn closed(address: &str, said: &str) -> Error {
    let (address, said) = (address.into(), said.into());
    Error::Closed { address, said }
}

/// The dialog's words beside the whole text, which `capture` prints.
#[test]
fn a_failed_connect_says_why_without_repeating_the_address() {
    let denied = "me@host: Permission denied (publickey).";
    let silent = "no answer from unix:///a.sock within 20 s";
    for (e, why, whole) in [
        (
            unreachable(
                "unix:///a.sock",
                Unreached::NothingThere("No such file or directory (os error 2)".into()),
            ),
            &["Cannot connect: nothing is running at this address."][..],
            "unreachable: unix:///a.sock: No such file or directory (os error 2)",
        ),
        (
            unreachable(
                "unix:///a.sock",
                Unreached::Other("Permission denied (os error 13)".into()),
            ),
            &["Cannot connect.", "Permission denied."],
            "unreachable: unix:///a.sock: Permission denied (os error 13)",
        ),
        (
            unreachable("ssh://me@[fd00::1]", Unreached::SshEnded(denied.into())),
            &["Cannot connect.", "me@host: Permission denied (publickey)."],
            "unreachable: ssh://me@[fd00::1]: ssh ended: me@host: Permission denied (publickey).",
        ),
        (
            unreachable("ssh://h", Unreached::SshEnded(String::new())),
            &["Cannot connect.", "ssh ended."],
            "unreachable: ssh://h: ssh ended",
        ),
        (
            unreachable("unix:///a.sock", Unreached::Silent(silent.into())),
            &[
                "Cannot connect.",
                "No answer from unix:///a.sock within 20 s.",
            ],
            "unreachable: no answer from unix:///a.sock within 20 s",
        ),
        (
            closed("unix:///a.sock", ""),
            &["Cannot connect: the capture machine closed the connection."],
            "connection closed: unix:///a.sock",
        ),
    ] {
        assert_eq!(texts_of(&not_connected(&e)), why);
        assert_eq!(e.to_string(), whole);
    }
    assert_eq!(not_connected(&Error::Aborted), [], "the user knows");
}

/// Both answers of the system to a socket without an agent.
#[test]
fn an_address_without_an_agent_says_that_nothing_runs_there() {
    let dir = tempfile::tempdir().unwrap();
    let dead = dir.path().join("dead.sock");
    drop(std::os::unix::net::UnixListener::bind(&dead).unwrap());
    for socket in [dir.path().join("none.sock"), dead] {
        let address = Address::parse(&format!("unix://{}", socket.display())).unwrap();
        let cancel = AtomicBool::new(false);
        let failed = Session::open(&address, Timeouts::default(), &cancel);
        assert_eq!(
            not_connected(&failed.err().expect("no agent")),
            [Line::error(
                "Cannot connect: nothing is running at this address."
            )]
        );
    }
}

#[test]
fn a_bad_address_shows_the_two_forms() {
    for bad in ["bench", "http://bench"] {
        let text = bad_address(bad, &Address::parse(bad).unwrap_err());
        assert!(
            text.contains("ssh://") && text.contains("unix://"),
            "{text}"
        );
    }
    let why = Address::parse("ssh://-x").unwrap_err();
    assert_eq!(bad_address("ssh://-x", &why), sentence(&why));
}

/// That it is lost in the first line, a technical reason in a weak one.
#[test]
fn a_lost_connection_is_told_before_its_reason() {
    let e = closed("ssh://h", "broken pipe");
    let lines = [Line::error(CONNECTION_LOST), Line::note("broken pipe.")];
    assert_eq!(lost(&e), lines);
    let silent = closed("unix:///a.sock", "");
    assert_eq!(lost(&silent), [Line::error(CONNECTION_LOST)]);
}

/// Each state of a capture without a connection, before and after its end, with the address in the
/// field, with another one there and while a Connect is under way.
#[test]
fn a_capture_without_a_connection_is_told_as_far_as_it_is_known() {
    use crate::gui::capture::own::Known::{Runs, StartAsked, StopAsked};
    let other = Connect::To("ssh://h");
    for (known, left, connect, text) in [
        (
            Runs,
            52,
            Connect::Here,
            "Capture stops in 0:52. Connect to keep it.",
        ),
        (
            Runs,
            5,
            Connect::Here,
            "Capture stops in 0:05. Connect to keep it.",
        ),
        (
            Runs,
            5,
            other,
            "Capture stops in 0:05. Connect to ssh://h to keep it.",
        ),
        (Runs, 5, Connect::Now, "Capture stops in 0:05."),
        (
            Runs,
            0,
            Connect::Here,
            "Capture stopped. Connect to get its file.",
        ),
        (
            Runs,
            0,
            other,
            "Capture stopped. Connect to ssh://h to get its file.",
        ),
        (Runs, 0, Connect::Now, "Capture stopped."),
        (
            StartAsked,
            52,
            Connect::Here,
            "If started, capture stops in 0:52. Connect to keep it.",
        ),
        (
            StartAsked,
            0,
            Connect::Here,
            "If started, capture stopped. Its file is on the capture machine.",
        ),
        (
            StartAsked,
            0,
            other,
            "If started, capture stopped. Its file is on ssh://h.",
        ),
        (
            StopAsked,
            52,
            Connect::Here,
            "If running, capture stops in 0:52. Connect to get its file.",
        ),
        (
            StopAsked,
            0,
            Connect::Here,
            "Capture stopped. Connect to get its file.",
        ),
    ] {
        let left = (left > 0).then(|| Duration::from_secs(left));
        assert_eq!(away(known, left, connect), text);
    }
}

#[test]
fn an_end_system_in_use_is_told_with_who_and_why() {
    let mut t = Taken {
        end_system: "ES-1".into(),
        by: Some(("alice@laptop".into(), "board test".into())),
    };
    assert_eq!(taken(&t), "ES-1 is in use by alice@laptop: board test.");
    let msg = "ES-1 is reserved by alice@laptop: board test";
    assert_eq!(
        not_reserved(msg, true),
        error("The capture was not started."),
        "who it is stands under the End System"
    );
    t.by = Some(("alice".into(), "Lunch!".into()));
    assert_eq!(taken(&t), "ES-1 is in use by alice: Lunch!");
    t.by = None;
    assert_eq!(taken(&t), "ES-1 is being captured by another program.");
    // free again by now: the agent's own words
    let told = not_reserved(msg, false);
    let own = Line::note(format!("{msg}."));
    assert_eq!(told, [Line::error("The capture was not started."), own]);
}

/// The refusals of an agent that has no `resumable`, or no `reserve` at all.
#[test]
fn an_older_agent_is_another_version() {
    // one without `reserve` says of it what this one says of a command it does not know
    let unknown = proto::parse_command(r#"{"cmd":"newer"}"#).expect_err("unknown");
    for refusal in [refusal_of_an_older_agent(), unknown] {
        let Event::Error { msg, .. } = refusal else {
            panic!("{refusal:?}")
        };
        assert_eq!(
            not_reserved(&msg, false),
            [Line::error(
                "The capture machine runs another version of softes664-scope."
            )]
        );
    }
}

/// The End System's name begins the reason, with the letters it has.
#[test]
fn a_refused_stop_keeps_the_name_of_the_end_system() {
    for name in ["es-1", "ES-1", "p2020"] {
        let msg = format!("{name} is reserved by alice@laptop: board test");
        let lines = [
            Line::error("The capture was not stopped."),
            Line::note(format!("{msg}.")),
        ];
        assert_eq!(not_stopped(&msg), lines);
    }
}

/// The agent's message of a stop that finished `FILE` but left `cards` (port, fault, system error),
/// in the dialog's words.
fn left(cards: &[(&str, CardFault, &str)]) -> Vec<Line> {
    let cards: Vec<CardLeft> = cards
        .iter()
        .map(|&(port, fault, error)| CardLeft {
            port: port.into(),
            fault,
            error: error.into(),
        })
        .collect();
    card_left(FILE, &proto::kept_but(FILE, &proto::cards_left(&cards)))
}

const FILE: &str = "20261211T101500Z-es-1.scope.pcapng";
const EIO: &str = "Input/output error (os error 5)";
const ENODEV: &str = "No such device (os error 19)";

/// The line on the cards and the weak one of the system errors after it.
fn card(what: &str, why: &str) -> [Line; 2] {
    let what = format!("The capture machine could not {what}.");
    [Line::error(what), Line::note(why)]
}

#[test]
fn a_card_left_is_told_in_plain_words() {
    use CardFault::{Read, Restore, SwitchOff};
    for (fault, what) in [
        (Restore, "restore"),
        (SwitchOff, "switch off"),
        (Read, "check"),
    ] {
        let one = card(&format!("{what} network card eth1"), "Input/output error.");
        assert_eq!(left(&[("eth1", fault, EIO)]), one);
        let both = format!("{what} network cards eth1 and eth2");
        let same = [("eth1", fault, EIO), ("eth2", fault, EIO)];
        assert_eq!(left(&same), card(&both, "Input/output error."));
        let other = [("eth1", fault, EIO), ("eth2", fault, ENODEV)];
        let why = "Port eth1: Input/output error, eth2: No such device.";
        assert_eq!(left(&other), card(&both, why));
    }
}

/// Lines for each fault, whatever the order the agent names the cards in.
#[test]
fn several_faults_are_told_one_after_the_other() {
    let lines = left(&[
        ("eth1", CardFault::Read, EIO),
        ("eth2", CardFault::Restore, EIO),
        ("eth3", CardFault::Restore, EIO),
        ("eth4", CardFault::Restore, EIO),
        ("eth2", CardFault::SwitchOff, ENODEV),
    ]);
    let expected = [
        card(
            "restore network cards eth2, eth3 and eth4",
            "Input/output error.",
        ),
        card("switch off network card eth2", "No such device."),
        card("check network card eth1", "Input/output error."),
    ];
    assert_eq!(lines, expected.concat());
}

/// A start that fails for no port: its cards have their own lines there too.
#[test]
fn a_failed_start_tells_the_cards_apart() {
    let why = "the disk is full; port eth2: not switched off again: No such device (os error 19)";
    let told = card("switch off network card eth2", "No such device.");
    let expected = [&[Line::error("The disk is full.")], &told[..]].concat();
    assert_eq!(start_failed(why), expected);
    let other = "the disk is full; try again";
    assert_eq!(
        start_failed(other),
        [Line::error("The disk is full; try again.")]
    );
}

/// The agent's text is shown as it came, only without the file, which the dialog speaks of itself.
#[test]
fn a_card_left_in_other_words_is_not_lost() {
    let why = "port eth1: its former setting is not back: no (os error 5); port eth2: its fan \
               stands still";
    let expected = [
        Line::error("A card of the capture machine was not put back."),
        Line::note(format!("{why}.")),
    ];
    assert_eq!(card_left(FILE, &proto::kept_but(FILE, why)), expected);
    // another beginning is shown as well
    assert_eq!(card_left("other", why), expected);
}

#[test]
fn a_file_that_was_not_copied_stays() {
    let damaged = Error::Checksum {
        expected: "a".into(),
        got: "b".into(),
    };
    for (e, again, texts) in [
        (Error::Aborted, false, &[COPY_CANCELLED][..]),
        (
            damaged.clone(),
            false,
            &[
                "The file was not copied. It stays on the capture machine.",
                "It arrived damaged.",
            ],
        ),
        // the line on the own capture says where it is
        (
            damaged,
            true,
            &["The file was not copied.", "It arrived damaged."],
        ),
        (
            closed("ssh://h", ""),
            true,
            &["The file was not copied.", "The connection was lost."],
        ),
        (
            closed("ssh://h", "broken pipe"),
            true,
            &["The file was not copied.", "broken pipe."],
        ),
        (
            Error::Timeout("fetch f: no data for 30 s".into()),
            true,
            &[
                "The file was not copied.",
                "The capture machine does not answer.",
            ],
        ),
        (
            Error::Agent {
                cmd: "fetch".into(),
                msg: "f: Permission denied".into(),
                refused: None,
            },
            true,
            &["The file was not copied.", "f: Permission denied."],
        ),
        (
            Error::Io("/out/f.part: No space left on device (os error 28)".into()),
            false,
            &[
                "The file was not copied. It stays on the capture machine.",
                "/out/f.part: No space left on device.",
            ],
        ),
        (
            Error::Gone("f".into()),
            false,
            &["The file is no longer on the capture machine."],
        ),
    ] {
        assert_eq!(texts_of(&not_copied(&e, Vec::new(), again)), texts);
        // the fault comes first
        let card = vec![Line::error("A card."), Line::note("Its cause.")];
        let both = [&["A card.", "Its cause."], texts].concat();
        assert_eq!(texts_of(&not_copied(&e, card, again)), both);
    }
}

#[test]
fn a_table_that_cannot_be_used_says_why() {
    let speed = "This table is for 1000 Mb/s. Capture supports 10 and 100 Mb/s.";
    assert_eq!(bad_table(BadTable::Speed(1000)), error(speed));
    let version = BadTable::Format(scope_core::table::FormatError::Version(3).into());
    let why = Line::note("Table format version 3, expected 5.");
    let unusable = Line::error("This table cannot be used.");
    assert_eq!(bad_table(version), [unusable, why]);
    assert_eq!(
        texts_of(&unreadable("No such file (os error 2)")),
        ["This file cannot be read.", "No such file."]
    );
}
