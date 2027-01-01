// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Whose a capture is, in the dialog without I/O: what it remembers of its own and for how long,
//! and the End Systems that somebody else uses.

use super::*;
use crate::gui::capture::own::{Back, in_use};
use crate::gui::capture::words;
use crate::remote::client::Status;
use crate::remote::proto::Reservation;

/// What a Connect to `address` has to come back to; the session then ends without an answer.
fn back_at(m: &mut Machine, address: &str) -> Option<Own> {
    m.address = address.into();
    m.connect().unwrap();
    let Back { own, dir, .. } = m.back();
    assert_eq!(dir, Some(PathBuf::from("/out")));
    m.on(Report::Failed(Vec::new()));
    own
}

fn own(id: &str, capture: Option<&str>) -> Own {
    Own {
        id: id.into(),
        end_system: "es-1".into(),
        capture: capture.map(str::to_owned),
    }
}

/// `es-1` with channel A alone, started: the capture runs.
fn started() -> Machine {
    let mut m = ready();
    m.toggle(Network::B);
    m.start().unwrap();
    begun(&mut m);
    m
}

/// The capture of [`started`] as the agent tells of it later.
fn later() -> Running {
    Running {
        ports: vec!["eth1".into()],
        ..running(90_000, 500, &["port eth1: the recorder stopped: no link"])
    }
}

fn file_here() -> Report {
    Report::Fetched {
        path: PathBuf::from("/out").join(RECORDING),
        beside: Vec::new(),
    }
}

/// The same time and counts, and what the capture was started with, also when another machine was
/// looked at meanwhile.
#[test]
fn a_connect_takes_the_own_capture_up_with_its_choice() {
    let mut m = started();
    let table = m.table.clone();
    m.disconnect();
    m.address = "unix:///other.sock".into();
    m.connect().unwrap();
    answer(&mut m, nothing());
    m.choose_end_system("es-2");
    m.set_table(ChosenTable::here(&data("tx_100.table.bin")));
    m.disconnect();

    m.address = ADDRESS.into();
    m.connect().unwrap();
    answer(&mut m, found(later()));
    let elapsed = Duration::from_secs(90);
    assert_eq!(m.phase, Phase::Running { elapsed });
    assert_eq!((m.frames["eth1"], m.size), (Some(500), 50_000));
    assert_eq!(
        m.channel_lines,
        [Line::error("Port eth1: the recorder stopped: no link.")]
    );
    assert_eq!(m.end_system.as_deref(), Some("es-1"));
    let ticked: Vec<bool> = m.channels().iter().map(|c| c.ticked).collect();
    assert_eq!(ticked, [true, false]);
    assert_eq!(m.table, table);
    assert_eq!(m.stop(), Some(Job::Stop));
}

/// Its table is not known, and one chosen for another capture is not shown for it.
#[test]
fn a_capture_of_a_former_run_comes_without_a_table() {
    let mut m = connecting();
    m.choose_end_system("es-1");
    m.set_table(ChosenTable::here(&data("tx_100.table.bin")));
    answer(&mut m, found(later()));
    assert_eq!((m.table.as_ref(), m.speed_mbps()), (None, None));
    let ticked: Vec<bool> = m.channels().iter().map(|c| c.ticked).collect();
    assert_eq!(ticked, [true, false]);
    m.disconnect();
    assert_eq!(back_at(&mut m, ADDRESS), Some(own("r-1", Some(CAPTURE))));
}

/// Each address has its own capture, whatever its spelling.
#[test]
fn captures_of_several_addresses_are_remembered_at_once() {
    let mut m = started();
    m.disconnect();
    m.address = "ssh://user@host".into();
    m.connect().unwrap();
    answer(&mut m, nothing());
    m.choose_end_system("es-1");
    choose_table(&mut m, "new.bin", Ok(good_table(100)));
    m.start().unwrap();
    m.on(reserved("r-2"));
    m.on(Report::Failed(vec![Line::error("Lost.")]));
    assert_eq!(back_at(&mut m, ADDRESS), Some(own("r-1", Some(CAPTURE))));
    let long = "ssh://user@host/run/softes664-scope/agent.sock";
    assert_eq!(back_at(&mut m, long), Some(own("r-2", None)));
    assert_eq!(back_at(&mut m, "unix:///third.sock"), None);
}

/// One capture has one place, also when it was taken up under another spelling of the address: with
/// what was chosen for it, and forgotten there it is forgotten.
#[test]
fn a_capture_taken_up_under_another_spelling_moves_there() {
    let (first, second) = ("ssh://bench", "ssh://alice@bench");
    let moved = || {
        let mut m = connecting();
        m.on(Report::Failed(Vec::new()));
        m.address = first.into();
        m.connect().unwrap();
        answer(&mut m, nothing());
        m.choose_end_system("es-1");
        m.set_table(ChosenTable::here(&data("tx_100.table.bin")));
        m.toggle(Network::B);
        m.start().unwrap();
        begun(&mut m);
        let table = m.table.clone();
        m.disconnect();
        m.address = second.into();
        m.connect().unwrap();
        assert_eq!(m.back().own, None, "not known by this address");
        m.table = None;
        answer(&mut m, found(later()));
        assert_eq!(m.table, table);
        m
    };
    let mut m = moved();
    m.disconnect();
    m.address = first.into();
    let there = format!("Capture stops in 0:ss. Connect to {second} to keep it.");
    assert_eq!(told(&m), [there]);
    assert_eq!(back_at(&mut m, first), None);
    assert_eq!(back_at(&mut m, second), Some(own("r-1", Some(CAPTURE))));

    let mut m = moved();
    m.on(file_here());
    m.address = first.into();
    assert_eq!(told(&m), [""; 0], "the file is here");
    assert_eq!(back_at(&mut m, first), None);
}

/// Disconnect pressed after the capture has ended and before its file is copied: the next Connect
/// brings it.
#[test]
fn a_disconnect_between_the_end_and_the_copy_does_not_lose_the_file() {
    let mut m = started();
    m.on(Report::Ended);
    m.on(Report::Stopped(finished(7, &[])));
    assert!(m.disconnect());
    assert_eq!(told(&m), ["Capture stopped. Connect to get its file."]);
    assert_eq!(back_at(&mut m, ADDRESS), Some(own("r-1", Some(CAPTURE))));
}

/// What a Connect knows by then of the end, of a copy that failed and of a Stop without an answer.
#[test]
fn a_connect_knows_whether_the_end_is_news() {
    let back = |reports: Vec<Report>, stop: bool| {
        let mut m = started();
        if stop {
            m.stop().unwrap();
        }
        for r in reports {
            m.on(r);
        }
        if m.phase != Phase::Idle {
            m.on(Report::Failed(Vec::new()));
        }
        let Back {
            end_expected,
            copy_failed,
            stopping,
            ..
        } = m.back();
        (end_expected, copy_failed, stopping.len())
    };
    assert_eq!(back(vec![], false), (false, false, 0));
    assert_eq!(
        back(vec![], true),
        (true, false, 1),
        "a Stop without answer"
    );
    let refused = Report::StopRefused(error("no"));
    assert_eq!(back(vec![refused], true), (false, false, 0));
    assert_eq!(back(vec![Report::Ended], false), (true, false, 0));
    let failed = vec![Report::Ended, Report::NotCopied(Vec::new())];
    assert_eq!(back(failed, false), (true, true, 0));
}

/// Until its file is here or cannot come the capture is remembered, through every loss of the
/// connection.
#[test]
fn a_capture_is_forgotten_when_nothing_brings_it_back() {
    let lost = || Report::Failed(vec![Line::error("Lost.")]);
    for (what, reports, kept) in [
        ("lost while it ran", vec![lost()], true),
        (
            "a refused stop",
            vec![Report::StopRefused(error("no")), lost()],
            true,
        ),
        ("ended", vec![Report::Ended, lost()], true),
        ("nothing to fetch", vec![Report::Over, lost()], false),
        ("fetched", vec![file_here()], false),
    ] {
        let mut m = started();
        m.stop().unwrap();
        for r in reports {
            m.on(r);
        }
        assert_eq!(m.phase, Phase::Idle, "{what}");
        assert_eq!(back_at(&mut m, ADDRESS).is_some(), kept, "{what}");
    }

    let mut m = started();
    m.disconnect();
    m.connect().unwrap();
    m.on(lost());
    assert!(back_at(&mut m, ADDRESS).is_some(), "a failed Connect");
    m.connect().unwrap();
    answer(&mut m, nothing());
    m.disconnect();
    assert_eq!(back_at(&mut m, ADDRESS), None, "nothing found of it");
}

/// The answers of a Start: a refusal forgets, a loss keeps what is known by then.
#[test]
fn a_start_is_remembered_from_its_reservation_on() {
    let start = |reports: Vec<Report>| {
        let mut m = ready();
        m.start().unwrap();
        for r in reports {
            m.on(r);
        }
        if m.phase == Phase::Ready {
            m.disconnect();
        }
        back_at(&mut m, ADDRESS)
    };
    let lost = || Report::Failed(Vec::new());
    assert_eq!(start(vec![lost()]), None);
    assert_eq!(start(vec![reserved("r-1"), lost()]), Some(own("r-1", None)));
    let refused = || Report::Refused(error("no"));
    assert_eq!(start(vec![reserved("r-1"), Report::Over, refused()]), None);
}

/// How it ended stays readable while its file is copied, and when the copy fails.
#[test]
fn a_capture_that_ended_away_is_copied_under_its_sentence() {
    let ended = |frames: Option<u64>| {
        let mut m = started();
        m.disconnect();
        m.connect().unwrap();
        let found = Found::Ended {
            line: Line::good(words::ENDED_AWAY),
            size: 5000,
        };
        answer(&mut m, found);
        m.on(Report::Stopped(
            frames.map_or_else(Box::default, |n| finished(n, &[])),
        ));
        m
    };
    let mut m = ended(Some(7));
    assert!(matches!(m.phase, Phase::Fetching { size: 5000, .. }));
    assert_eq!(m.address_lines, [Line::good(words::ENDED_AWAY)]);
    assert_eq!(
        (m.end_system.as_deref(), m.frames["eth1"]),
        (Some("es-1"), Some(7))
    );
    assert_eq!(ended(None).frames, BTreeMap::new(), "not known");
    m.on(file_here());
    assert_eq!(m.take_opened(), Some(PathBuf::from("/out").join(RECORDING)));
    assert_eq!(m.address_lines, [], "the window makes room for the file");
    assert_eq!(back_at(&mut m, ADDRESS), None);

    // the copy failed for good
    let mut m = ended(None);
    m.on(Report::Over);
    m.on(Report::Failed(vec![Line::error("Not copied.")]));
    let lines = [Line::good(words::ENDED_AWAY), Line::error("Not copied.")];
    assert_eq!(m.address_lines, lines);
}

// --- somebody else ---

/// Start is off for the End System that is in use, and for no other; the line and Start follow the
/// next look, and the table stays.
#[test]
fn an_end_system_in_use_cannot_be_started_until_it_is_free() {
    let links = |taken: Vec<Taken>| Report::Links {
        ports: ports(),
        taken,
    };
    let mut m = ready();
    m.on(Report::Refused(error("Refused.")));
    m.on(links(vec![taken_by_alice("es-1")]));
    assert_eq!(m.taken(), Some(&taken_by_alice("es-1")));
    assert_eq!((m.can_start(), m.start()), (false, None));
    assert_eq!(m.phase, Phase::Ready);
    assert!(m.can_disconnect());
    let table = m.table.clone();
    assert!(table.is_some());
    assert_eq!(m.refusal, error("Refused."), "still so");

    m.on(links(Vec::new()));
    assert_eq!((m.taken(), m.can_start()), (None, true));
    assert_eq!(m.table, table);
    assert_eq!(m.refusal, [], "it spoke of the use that is over");

    m.on(links(vec![taken_by_alice("es-1")]));
    m.choose_end_system("es-2");
    choose_table(&mut m, "new.bin", Ok(good_table(100)));
    assert_eq!(start_job(&mut m).end_system, "es-2");
}

#[test]
fn who_uses_an_end_system_comes_from_the_status() {
    let reserved = |id: &str, end_systems: &[&str]| Reservation {
        id: id.into(),
        end_systems: end_systems.iter().map(|e| (*e).to_owned()).collect(),
        who: "alice@laptop".into(),
        why: "board test".into(),
        held_ms: 1,
        lost: false,
    };
    let captured = |end_system: &str| Running {
        end_system: end_system.into(),
        ..running(1, 1, &[])
    };
    let status = Status {
        captures: vec![captured("es-1"), captured("es-3"), captured("es-4")],
        last: Vec::new(),
        reservations: vec![
            reserved("r-1", &["es-1", "es-2"]),
            reserved("r-2", &["es-4"]),
        ],
        max_capture_mb: 2000,
        owed: Vec::new(),
    };
    let only_captured = |end_system: &str| Taken {
        end_system: end_system.into(),
        by: None,
    };
    let [one, two, four] = ["es-1", "es-2", "es-4"].map(taken_by_alice);
    let three = only_captured("es-3");
    assert_eq!(
        in_use(&status, &[]),
        [one, two, four.clone(), three.clone()],
        "a capture in a reservation is told once, by its holder"
    );
    assert_eq!(
        in_use(&status, &["r-1".into()]),
        [four, three],
        "not the own"
    );
}
