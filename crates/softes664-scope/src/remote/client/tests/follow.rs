// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! A client's own capture, beside other clients of the same agent.

use base64::Engine as _;

use super::*;
use crate::remote::address::Address;
use crate::remote::proto::{Outcome, Running, Stopped};
use crate::test_data::table_of;

const NAME: &str = "x.scope.pcapng";

fn client(env: &Env) -> Session {
    let addr = Address::parse(&format!("unix://{}", env.socket().display())).unwrap();
    Session::open(&addr, quick(), &AtomicBool::new(false)).unwrap()
}

/// A capture file of the agent.
fn put(env: &Env, name: &str, size: usize) -> PathBuf {
    let path = env.path("home/captures").join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, vec![7u8; size]).unwrap();
    path
}

fn running(s: &mut Session, file: &str) -> Running {
    match s.follow(file).unwrap() {
        Followed::Running(r) => r,
        ended @ Followed::Ended(_) => panic!("{file} ended: {ended:?}"),
    }
}

fn done(st: &Stopped) -> Outcome {
    Outcome::Done(st.totals.clone())
}

/// The capture `file` of `end_system` on `port`, as `status` shows it.
fn running_on(file: &str, end_system: &str, port: &str) -> Running {
    Running {
        file: file.into(),
        end_system: end_system.into(),
        ports: vec![port.into()],
        elapsed_ms: 1,
        frames: [(port.to_owned(), 1)].into(),
        bytes: 1,
        errors: Vec::new(),
    }
}

fn finished(file: &str, end_system: &str, outcome: Outcome) -> proto::Finished {
    proto::Finished {
        file: file.into(),
        end_system: end_system.into(),
        outcome,
    }
}

/// Another End System's captures, running and ended, beside mine.
#[test]
fn a_capture_is_found_among_those_of_other_end_systems() {
    let mine = Outcome::Failed {
        error: "disk".into(),
        kept: None,
        recorded: None,
    };
    let other = Outcome::Failed {
        error: "other".into(),
        kept: None,
        recorded: None,
    };
    let mut s = answered(vec![
        Event::Status {
            captures: vec![
                running_on("a.scope.pcapng", "es-0", "pa"),
                running_on(NAME, "es-1", "cap0"),
            ],
            last: vec![finished("b.scope.pcapng", "es-0", other.clone())],
            reservations: Vec::new(),
            owed: Vec::new(),
        },
        Event::Status {
            captures: vec![running_on("a.scope.pcapng", "es-0", "pa")],
            last: vec![
                finished("b.scope.pcapng", "es-0", other.clone()),
                finished(NAME, "es-1", mine.clone()),
            ],
            reservations: Vec::new(),
            owed: Vec::new(),
        },
        // Another End System's capture ended since: mine is still known.
        Event::Status {
            captures: Vec::new(),
            last: vec![
                finished("a.scope.pcapng", "es-0", other.clone()),
                finished(NAME, "es-1", mine.clone()),
            ],
            reservations: Vec::new(),
            owed: Vec::new(),
        },
        // Another capture of my End System ended since.
        Event::Status {
            captures: Vec::new(),
            last: vec![finished("c.scope.pcapng", "es-1", other)],
            reservations: Vec::new(),
            owed: Vec::new(),
        },
    ]);
    assert_eq!(
        s.follow(NAME).unwrap(),
        Followed::Running(running_on(NAME, "es-1", "cap0"))
    );
    assert_eq!(s.follow(NAME).unwrap(), Followed::Ended(Some(mine.clone())));
    assert_eq!(s.follow(NAME).unwrap(), Followed::Ended(Some(mine)));
    assert_eq!(s.follow(NAME).unwrap(), Followed::Ended(None));
}

#[test]
fn a_capture_is_followed_by_its_file_name() {
    let env = Env::new();
    let _server = env.serve();
    let (mut mine, mut other) = (client(&env), client(&env));
    let file = mine.start(start(), None).unwrap();
    assert_eq!(running(&mut mine, &file).file, file);

    let stopped = other.stop(&file, None).unwrap();
    let ended = Followed::Ended(Some(done(&stopped)));
    assert_eq!(mine.follow(&file).unwrap(), ended);

    // Another capture runs: mine has ended all the same.
    let second = other.start(start(), None).unwrap();
    assert_eq!(mine.follow(&file).unwrap(), ended);
    assert_eq!(running(&mut other, &second).file, second);
    // Once that one is the last to end, how mine ended is no longer known.
    other.stop(&second, None).unwrap();
    assert_eq!(mine.follow(&file).unwrap(), Followed::Ended(None));
}

#[test]
fn a_late_stop_tells_how_the_capture_ended_and_stops_no_other() {
    let env = Env::new();
    let _server = env.serve();
    let (mut mine, mut other) = (client(&env), client(&env));
    let end_systems = ["es-1".to_owned()];
    let id = mine.reserve(&end_systems, "w", "y", false, None).unwrap();
    // the other client is in the reservation too
    let start = || Start {
        reservation: Some(id.clone()),
        ..start()
    };
    let file = mine.start(start(), None).unwrap();
    let stopped = other.stop(&file, Some(&id)).unwrap();
    // `no capture runs`
    assert_eq!(mine.finish(&file, &id).unwrap(), Some(done(&stopped)));
    // `<file> is not a running capture`
    let second = other.start(start(), None).unwrap();
    assert_eq!(mine.finish(&file, &id).unwrap(), Some(done(&stopped)));
    assert_eq!(running(&mut other, &second).file, second);
    // The one that stops it has the result at once.
    let outcome = other.finish(&second, &id).unwrap();
    assert!(matches!(outcome, Some(Outcome::Done(_))), "{outcome:?}");
}

#[test]
fn a_failed_stop_gives_the_failure_of_the_capture() {
    let outcome = Outcome::Failed {
        error: "finishing x.scope.pcapng: disk".into(),
        kept: None,
        recorded: None,
    };
    let mut s = answered(vec![
        Event::error("stop", "finishing x.scope.pcapng: disk"),
        Event::Status {
            captures: Vec::new(),
            last: vec![proto::Finished {
                file: NAME.into(),
                end_system: "es-1".into(),
                outcome: outcome.clone(),
            }],
            reservations: Vec::new(),
            owed: Vec::new(),
        },
    ]);
    assert_eq!(s.finish(NAME, "r-1").unwrap(), Some(outcome));
}

#[test]
fn a_stop_refused_while_the_capture_runs_is_an_error() {
    let mut s = answered(vec![
        Event::error("stop", "not now"),
        Event::Status {
            captures: vec![running_on(NAME, "es-1", "cap0")],
            last: Vec::new(),
            reservations: Vec::new(),
            owed: Vec::new(),
        },
    ]);
    let err = s.finish(NAME, "r-1").unwrap_err();
    assert_eq!(
        err,
        Error::Agent {
            cmd: "stop".into(),
            msg: "not now".into(),
            refused: None,
        }
    );
}

#[test]
fn a_fetch_of_a_file_that_is_gone_says_who_has_it() {
    let env = Env::new();
    let _server = env.serve();
    let mut s = client(&env);
    let dest = env.path("mac/out.scope.pcapng");
    let err = s.fetch(NAME, &dest, &AtomicBool::new(false)).unwrap_err();
    assert_eq!(err, Error::Gone(NAME.into()));
    assert!(
        err.to_string()
            .contains("no longer on the agent (another client fetched it)"),
        "{err}"
    );
    // Any other refusal stays the agent's.
    let err = s.fetch("../x", &dest, &AtomicBool::new(false)).unwrap_err();
    assert!(matches!(err, Error::Agent { .. }), "{err}");
    assert!(s.status(None).is_ok());
}

#[test]
fn a_fetched_file_is_deleted_or_left_to_another_client() {
    let env = Env::new();
    let _server = env.serve();
    let mut s = client(&env);
    let host = put(&env, NAME, 10);
    s.discard(NAME).unwrap();
    assert!(!host.exists());
    // Another client has deleted it.
    s.discard(NAME).unwrap();

    // Another client still fetches it: more than the socket takes without a reader.
    let host = put(&env, NAME, 8 << 20);
    let mut other = UnixStream::connect(env.socket()).unwrap();
    writeln!(other, "{{\"cmd\":\"fetch\",\"file\":\"{NAME}\"}}").unwrap();
    let mut lines = BufReader::with_capacity(1, other.try_clone().unwrap()).lines();
    let data = lines.next().unwrap().unwrap();
    assert!(data.contains("\"data\""), "{data}");
    s.discard(NAME).unwrap();
    assert!(host.exists());

    // Any other refusal is an error.
    let file = s.start(start(), None).unwrap();
    let err = s.discard(&file).unwrap_err();
    assert!(matches!(err, Error::Agent { .. }), "{err}");
}

#[test]
fn a_table_of_the_host_is_read_and_checked() {
    let env = Env::new();
    let _server = env.serve();
    let mut s = client(&env);
    let folder = env.path("home/tables");
    fs::create_dir_all(&folder).unwrap();
    let mut table = |bytes: &[u8]| {
        let path = folder.join("t.bin");
        fs::write(&path, bytes).unwrap();
        s.table(TableSource::Host(path), &AtomicBool::new(false))
    };
    for mbps in [10, 100] {
        let bytes = table_of(mbps);
        let start = Request::default().with(&table(&bytes).unwrap());
        let sent = base64::engine::general_purpose::STANDARD.encode(&bytes);
        assert_eq!((start.table_b64, start.speed_mbps), (Some(sent), mbps));
    }
    for (mbps, why) in [
        (0, "no link speed"),
        (
            1000,
            "This table is for 1000 Mb/s. Capture supports 10 and 100 Mb/s.",
        ),
    ] {
        let err = table(&table_of(mbps)).unwrap_err();
        assert!(matches!(&err, Error::Table(m) if m.contains(why)), "{err}");
    }
    let err = table(b"junk").unwrap_err();
    assert!(
        matches!(&err, Error::Table(m) if m.contains("t.bin")),
        "{err}"
    );
    // the agent's own refusal
    let outside = TableSource::Host(env.path("agent.toml"));
    let err = s.table(outside, &AtomicBool::new(false)).unwrap_err();
    assert!(
        matches!(&err, Error::Agent { cmd, .. } if cmd == "table"),
        "{err}"
    );
    let aborted = s.table(
        TableSource::Host(folder.join("t.bin")),
        &AtomicBool::new(true),
    );
    assert_eq!(aborted, Err(Error::Aborted));
}

#[test]
fn a_start_without_a_table_carries_its_speed() {
    let start = Request {
        ports: vec!["cap0".into()],
        ..Request::default()
    }
    .at_speed(10);
    assert_eq!(start.table_b64, None);
    assert_eq!((start.ports, start.speed_mbps), (vec!["cap0".into()], 10));
}
