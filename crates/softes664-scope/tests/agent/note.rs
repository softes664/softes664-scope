// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The agent's note beside the recordings (`NAME.capture.json`).

use proto::{NOTE, note_name};
use scope_core::model::Net;
use scope_file::capture::{Clocks, FORMAT};

use super::*;

/// The note of the capture `capture`, as a client gets it.
fn note_of(c: &mut Client, capture: &str) -> Note {
    Note::from_json(&c.fetch(&note_name(capture))).unwrap()
}

/// No capture has a note, under any name.
#[track_caller]
fn assert_no_note(env: &Env) {
    let files = env.files();
    assert!(
        files.iter().all(|f| !f.contains(".capture.json")),
        "{files:?}"
    );
}

/// The note has the End System, the speed, the network of the port and the sha256 of the bytes that the
/// agent read at its start. It is listed and deleted like a recording.
#[test]
fn the_note_of_one_port() {
    let env = Env::with_clocks("cap0=idle", "cap0=0,0");
    let (_server, mut c) = env.client();
    let config = env.dir.path().join("agent.toml");
    let read = fs::read(&config).unwrap();
    fs::write(&config, "changed").unwrap();
    let capture = started(c.cmd(&start_line(&["cap0"])));
    assert_no_note(&env);
    c.stop(&capture);
    let note = note_of(&mut c, &capture);
    let [port] = &note.ports[..] else {
        panic!("{note:?}")
    };
    assert_eq!((port.network, &*port.port), (Net::A, "cap0"));
    assert_eq!(port.failed, None);
    let want = Note {
        format: FORMAT,
        agent: env!("CARGO_PKG_VERSION").into(),
        end_system: "es-1".into(),
        speed_mbps: 100,
        clocks: None,
        agent_toml_sha256: sha256_hex(&read),
        // these have tests of their own
        ports: note.ports.clone(),
        cards_set: note.cards_set.clone(),
        cards_back: note.cards_back.clone(),
        reached_max_mb: None,
    };
    assert_eq!(note, want);
    let name = note_name(&capture);
    let Event::Files { files } = c.cmd(r#"{"cmd":"files"}"#) else {
        panic!("no files")
    };
    assert!(files.iter().any(|f| f.name == name), "{files:?}");
    assert!(matches!(c.cmd(&delete_line(&name)), Event::Deleted { .. }));
    assert_no_note(&env);
}

/// The times of a capture are there for each port and in their order; the one form of them sorts by
/// itself.
#[test]
fn the_note_has_the_times_in_their_order() {
    let env = Env::new("pa=idle;pb=nopace,net:B,exit_after:10");
    for port in ["pa", "pb"] {
        env.set_sys(port, "card", AUTO);
    }
    let (_server, mut c) = env.client();
    let capture = started(c.cmd(&start_line(&["pa", "pb"])));
    c.error();
    // the recorder of pb is gone well before the stop
    std::thread::sleep(Duration::from_millis(50));
    c.stop(&capture);
    let note = note_of(&mut c, &capture);
    let ended = note.ports.iter().map(|port| {
        let ended = port.ended.as_ref().unwrap();
        let back = note.cards_back.as_ref().unwrap();
        let order = [&note.cards_set, &port.started, ended, back];
        assert!(order.is_sorted(), "{note:?}");
        ended
    });
    let ended: Vec<&String> = ended.collect();
    assert!(ended[1] < ended[0], "{note:?}");
}

/// The ports stand in the order of the capture, and the offsets of the clocks in that order too.
#[test]
fn the_note_of_two_ports_has_the_offsets_of_their_clocks() {
    let env = Env::with_clocks("pa=nopace;pb=nopace,net:B", "pa=0,0;pb=2000000,2000150");
    let (_server, mut c) = env.client();
    for (ports, first, last) in [
        (["pa", "pb"], 2_000_000, 2_000_150),
        (["pb", "pa"], -2_000_000, -2_000_150),
    ] {
        let capture = started(c.cmd(&start_line(&ports)));
        c.frames_reach(&[("pa", 2240), ("pb", 2240)]);
        c.stop(&capture);
        let note = note_of(&mut c, &capture);
        let order: Vec<&str> = note.ports.iter().map(|p| p.port.as_str()).collect();
        assert_eq!(order, ports);
        let clocks = Clocks {
            first: vec![0, first],
            last: vec![0, last],
            error_ns: 0,
        };
        assert_eq!(note.clocks, Some(clocks));
    }
}

/// A port that failed has the words of the result; the other one has none.
#[test]
fn the_note_says_why_a_port_failed() {
    let env = Env::new("pa=nopace;pb=nopace,net:B,exit_after:10");
    let (_server, mut c) = env.client();
    let capture = started(c.cmd(&start_line(&["pa", "pb"])));
    c.error();
    let finished = c.stop(&capture);
    let ports = note_of(&mut c, &capture).ports;
    let failed: Vec<Option<&String>> = ports.iter().map(|p| p.failed.as_ref()).collect();
    assert_eq!(failed, [None, finished.failed.get("pb")]);
    assert!(failed[1].is_some());
}

/// A card that is not put back: there is a note, and it gives no time for that.
#[test]
fn the_note_of_a_card_not_put_back() {
    let env = Env::new("cap0=idle");
    env.set_sys("cap0", "card", AUTO);
    let (_server, mut c) = env.client();
    let capture = started(c.cmd(&start_line(&["cap0"])));
    env.set_sys("cap0", "card.error", &libc::EIO.to_string());
    assert!(c.stop(&capture).cards.is_some());
    assert_eq!(note_of(&mut c, &capture).cards_back, None);
}

#[test]
fn there_is_no_note_after_a_refused_start() {
    let env = Env::new("pa=idle;pb=refuse:busy");
    let (_server, mut c) = env.client();
    error_msg(c.cmd(&start_line(&["pa", "pb"])), "start");
    assert_no_note(&env);
}

/// As long as a recorder may still run the result says that files are to come, and there is no note. Both
/// change once the capture is made up for; nobody saw when that recorder ended.
#[test]
fn a_recorder_that_goes_on_is_waited_for_and_noted_after_its_end() {
    let env = Env::new("cap0=idle,stuck");
    let server = env.serve_within(&[("SCOPE_TEST_KILL_MS", 300)]);
    let mut c = server.connect();
    let capture = started(c.cmd(&start_line(&["cap0"])));
    kill(env.process("cap0", true));
    assert!(c.stop(&capture).waits.is_some());
    assert_no_note(&env);
    kill(env.holder("cap0"));
    env.recorders_end();
    assert_eq!(c.status().1.remove(0).waits, None);
    let note = note_of(&mut c, &capture);
    assert!(note.cards_back.is_some());
    let [port] = &note.ports[..] else {
        panic!("{note:?}")
    };
    assert_eq!(port.ended, None);
    assert!(port.failed.is_some());
}

/// The capture is good without its note, and the result says why there is none. What is there under its
/// name is not replaced.
#[test]
fn a_note_that_cannot_be_written_does_not_fail_the_capture() {
    let env = Env::new("cap0=idle");
    let (mut server, mut c) = env.client();
    let capture = started(c.cmd(&start_line(&["cap0"])));
    let note = env.captures().join(note_name(&capture));
    fs::write(&note, b"old").unwrap();
    let finished = c.stop(&capture);
    let names: Vec<&str> = finished.recordings.iter().map(|f| &*f.name).collect();
    assert_eq!(names, [name_of(&capture, "A", "")]);
    let said = format!("the note {} cannot be written", note_name(&capture));
    let [(what, why)] = &finished.missing.iter().collect::<Vec<_>>()[..] else {
        panic!("{finished:?}")
    };
    assert!(*what == NOTE && why.starts_with(&said), "{finished:?}");
    assert_eq!(fs::read(&note).unwrap(), b"old");
    assert!(env.files().iter().all(|f| !f.starts_with('.')));
    let log = server.end_log();
    assert!(log.iter().any(|l| l.contains(&said)), "{log:#?}");
}
