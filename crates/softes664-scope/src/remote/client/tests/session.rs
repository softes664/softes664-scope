// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The commands of a session: a whole capture, and answers that end or break it.

use super::*;
use crate::remote::address::Address;
use crate::remote::proto::{FileInfo, Finished, Outcome, Recorded, Stopped, TableInfo, Totals};

fn client(env: &Env) -> Session {
    let addr = Address::parse(&format!("unix://{}", env.socket().display())).unwrap();
    Session::open(&addr, quick(), &AtomicBool::new(false)).unwrap()
}

#[test]
fn a_session_runs_a_whole_capture() {
    let env = Env::new();
    let _server = env.serve();
    let mut s = client(&env);
    let ports = s.list(None).unwrap();
    assert_eq!(ports.len(), 1);
    assert!(ports[0].link);
    let file = s.start(start(), None).unwrap();
    // Until the fake has sent all of tx_100.
    let deadline = Instant::now() + Duration::from_secs(15);
    while s.status(None).unwrap().captures[0].frames["cap0"] < 2240 {
        assert!(Instant::now() < deadline, "not 2240 frames within 15 s");
        thread::sleep(Duration::from_millis(50));
    }
    let stopped = s.stop(&file, None).unwrap();
    assert_eq!(stopped.file, file);
    assert_eq!(stopped.totals.frames["cap0"], 2240);
    assert_eq!(stopped.totals.drops["cap0"], Some(0));
    let host = env.path("home/captures").join(&file);
    let host_sha = sha256_hex(&fs::read(&host).unwrap());
    assert!(s.files().unwrap().iter().any(|f| f.name == file));

    let dest = env.path("mac/out.scope.pcapng");
    let got = s.fetch(&file, &dest, &AtomicBool::new(false)).unwrap();
    assert_eq!(got.size, stopped.totals.size);
    assert_eq!(got.sha256, host_sha);
    assert_eq!(sha256_hex(&fs::read(&dest).unwrap()), host_sha);
    assert!(!part_path(&dest).exists());
    assert_eq!(
        scope_file::open(&dest).unwrap().channels[0].frames.len(),
        2240
    );
    s.discard(&file).unwrap();
    assert!(!host.exists());
    let left = s.files().unwrap();
    assert!(left.is_empty(), "{left:?}");
    drop(s);
}

#[test]
fn file_names_from_the_agent_must_be_bare() {
    let mut s = answered(vec![
        Event::Stopped(Stopped {
            file: "../x.scope.pcapng".into(),
            totals: Totals {
                frames: [].into(),
                drops: [].into(),
                size: 1,
                ..Totals::default()
            },
        }),
        Event::Started {
            file: ".x.scope.pcapng".into(),
        },
    ]);
    for err in [
        s.stop("x.scope.pcapng", None).unwrap_err(),
        s.start(start(), None).unwrap_err(),
    ] {
        assert!(
            err.to_string().contains("not a bare capture file name"),
            "{err}"
        );
    }
}

/// A pcap name from the agent becomes a local path as well.
#[test]
fn pcap_names_from_the_agent_must_be_bare() {
    let totals = |name: &str| Totals {
        pcap: vec![FileInfo {
            name: name.into(),
            size: 1,
        }],
        ..Totals::default()
    };
    let last = Finished {
        file: "x.scope.pcapng".into(),
        end_system: "es-1".into(),
        outcome: Outcome::Done(totals("x-C.pcap")),
    };
    let mut s = answered(vec![
        Event::Stopped(Stopped {
            file: "x.scope.pcapng".into(),
            totals: totals("../x-A.pcap"),
        }),
        Event::Status {
            captures: Vec::new(),
            last: vec![last],
            reservations: Vec::new(),
            owed: Vec::new(),
        },
    ]);
    for err in [
        s.stop("x.scope.pcapng", None).unwrap_err(),
        s.status(None).unwrap_err(),
    ] {
        assert!(err.to_string().contains("not a bare pcap name"), "{err}");
    }
}

/// So does the name of a recording, also in a capture that failed without its file.
#[test]
fn recording_names_from_the_agent_must_be_bare() {
    let recorded = |name: &str| {
        let name = name.into();
        Some(Box::new(Recorded {
            recording: vec![FileInfo { name, size: 1 }],
            ..Recorded::default()
        }))
    };
    let last = Finished {
        file: "x.scope.pcapng".into(),
        end_system: "es-1".into(),
        outcome: Outcome::Failed {
            error: "disk".into(),
            kept: None,
            recorded: recorded("../x-A.pcapng"),
        },
    };
    let mut s = answered(vec![
        Event::Stopped(Stopped {
            file: "x.scope.pcapng".into(),
            totals: Totals {
                recorded: recorded("x-C.pcapng.failed"),
                ..Totals::default()
            },
        }),
        Event::Status {
            captures: Vec::new(),
            last: vec![last],
            reservations: Vec::new(),
            owed: Vec::new(),
        },
    ]);
    for err in [
        s.stop("x.scope.pcapng", None).unwrap_err(),
        s.status(None).unwrap_err(),
    ] {
        let err = err.to_string();
        assert!(err.contains("not a bare recording name"), "{err}");
    }
}

/// `files` gives captures, pcaps and recordings alike, and refuses any other name.
#[test]
fn files_gives_every_file_of_a_capture() {
    let files = |names: &[&str]| Event::Files {
        files: names
            .iter()
            .map(|&name| FileInfo {
                name: name.into(),
                size: 1,
            })
            .collect(),
    };
    let all = [
        "x-A.pcap",
        "x-A.pcapng",
        "x-B.pcapng.failed",
        "x.scope.pcapng",
    ];
    let bad = ["x.scope.pcapng.failed", "x-C.pcapng", "../x-A.pcapng"];
    let mut answers = vec![files(&all)];
    answers.extend(bad.map(|name| files(&["x.scope.pcapng", name])));
    let mut s = answered(answers);
    let names: Vec<String> = s.files().unwrap().into_iter().map(|f| f.name).collect();
    assert_eq!(names, all);
    for name in bad {
        let err = s.files().unwrap_err().to_string();
        assert!(err.contains(&format!("{name:?}, not a bare name")), "{err}");
    }
}

#[test]
fn the_newest_table_comes_first() {
    let t = |path: &str, mtime| TableInfo {
        path: path.into(),
        size: 1,
        mtime,
    };
    let tables = vec![t("/a", 5), t("/b", 9), t("/c", 9), t("/d", 1)];
    let mut s = answered(vec![Event::Tables { tables }]);
    let sorted = [t("/c", 9), t("/b", 9), t("/a", 5), t("/d", 1)];
    assert_eq!(s.tables(None).unwrap(), sorted);
}

/// A command may wait behind the slow starts and stops of other clients' captures; a payload
/// that stops coming is given up much sooner.
#[test]
fn the_limits_of_a_session() {
    let t = Timeouts::default();
    assert_eq!(
        (t.hello, t.answer, t.payload, t.alive),
        (
            Duration::from_secs(20),
            Duration::from_secs(360),
            Duration::from_secs(30),
            Duration::from_secs(15)
        )
    );
}

/// With shortened limits: the answer comes after more than the wait of a payload.
#[test]
fn an_answer_may_take_longer_than_a_payload_waits() {
    let t = Timeouts {
        answer: Duration::from_secs(10),
        payload: Duration::from_millis(300),
        ..quick()
    };
    let (mut s, peer) = scripted(t, |_, to| {
        thread::sleep(Duration::from_secs(1));
        proto::write_event(to, &Event::Ports { ports: Vec::new() }).unwrap();
    });
    assert_eq!(s.list(None).unwrap(), []);
    assert_eq!(s.list(None).unwrap(), []);
    assert_eq!(peer.commands(s), ["list", "list"]);
}

#[test]
fn an_unanswered_command_times_out_and_ends_the_session() {
    let t = Timeouts {
        answer: Duration::from_millis(300),
        ..quick()
    };
    let (mut s, peer) = scripted(t, |_, _| {});
    let err = s.list(None).unwrap_err();
    assert!(matches!(err, Error::Timeout(_)), "{err}");
    let err = s.files().unwrap_err();
    assert!(err.to_string().contains("out of step"), "{err}");
    // A late answer could be taken for one of the next command, so none is sent.
    assert_eq!(peer.commands(s), ["list"]);
}

/// An agent that takes no more bytes holds the write of a large command; closing from another
/// thread ends it.
#[test]
fn a_closed_session_ends_a_write_that_is_held() {
    let (ours, mut theirs) = UnixStream::pair().unwrap();
    let hello = Event::Hello {
        version: "0.1.0".into(),
        proto: PROTO,
    };
    proto::write_event(&mut theirs, &hello).unwrap();
    let cancel = AtomicBool::new(false);
    let mut s = Session::over(ours, None, "here".into(), quick(), &cancel).unwrap();
    let closer = s.closer();
    let (tx, rx) = std::sync::mpsc::channel();
    thread::spawn(move || {
        let large = Start {
            table_b64: Some("A".repeat(16 << 20)),
            ..start()
        };
        tx.send(s.start(large, None)).unwrap();
    });
    let held = rx.recv_timeout(Duration::from_millis(300));
    assert!(held.is_err(), "the peer has read nothing: {held:?}");
    closer.close();
    let err = rx.recv_timeout(Duration::from_secs(3)).unwrap();
    assert!(matches!(err, Err(Error::Closed { .. })), "{err:?}");
    drop(theirs);
}

#[test]
fn payload_bytes_outside_a_fetch_break_the_session() {
    let (mut s, peer) = scripted(quick(), |_, to| {
        // The second answer may meet a connection the client has closed.
        let _ = to.write_all(b"{\"ev\":\"data\",\"size\":3}\nabc");
    });
    let err = s.list(None).unwrap_err();
    assert!(err.to_string().contains("unexpected answer"), "{err}");
    let err = s.files().unwrap_err();
    assert!(err.to_string().contains("payload bytes"), "{err}");
    let err = s.files().unwrap_err();
    assert!(err.to_string().contains("out of step"), "{err}");
    assert_eq!(peer.commands(s), ["list", "files"]);
}

#[test]
fn agent_errors_are_returned() {
    let env = Env::new();
    let _server = env.serve();
    let mut s = client(&env);
    let err = s.stop("x.scope.pcapng", None).unwrap_err();
    assert!(
        matches!(&err, Error::Agent { cmd, .. } if cmd == "stop"),
        "{err}"
    );
    // The session goes on.
    let files = s.files().unwrap();
    assert!(files.is_empty(), "{files:?}");
}
