// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! A client's own capture, beside other clients of the same agent.

use super::*;
use crate::remote::address::Address;
use crate::remote::proto::{Finished, Running};

const NAME: &str = "x";
const RECORDING: &str = "x-A.pcapng";

fn client(env: &Env) -> Session {
    let addr = Address::parse(&format!("unix://{}", env.socket().display())).unwrap();
    Session::open(&addr, quick(), &AtomicBool::new(false)).unwrap()
}

/// A file of a capture of the agent.
fn put(env: &Env, name: &str, size: usize) -> PathBuf {
    let path = env.path("home/captures").join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, vec![7u8; size]).unwrap();
    path
}

fn running(s: &mut Session, capture: &str) -> Running {
    match s.follow(capture).unwrap() {
        Followed::Running(r) => r,
        ended @ Followed::Ended(_) => panic!("{capture} ended: {ended:?}"),
    }
}

/// The capture `capture` of `end_system` on `port`, as `status` shows it.
fn running_on(capture: &str, end_system: &str, port: &str) -> Running {
    Running {
        capture: capture.into(),
        end_system: end_system.into(),
        ports: vec![port.into()],
        elapsed_ms: 1,
        frames: [(port.to_owned(), Some(1))].into(),
        size: 1,
        max_mb: 2000,
        errors: Vec::new(),
    }
}

fn finished(capture: &str, end_system: &str) -> Finished {
    Finished {
        capture: capture.into(),
        end_system: end_system.into(),
        ..Finished::default()
    }
}

/// Another End System's captures, running and ended, beside mine.
#[test]
fn a_capture_is_found_among_those_of_other_end_systems() {
    let mine = || finished(NAME, "es-1");
    let mut s = answered(vec![
        Event::Status {
            captures: vec![
                running_on("a", "es-0", "pa"),
                running_on(NAME, "es-1", "cap0"),
            ],
            last: vec![finished("b", "es-0")],
            reservations: Vec::new(),
            max_capture_mb: 2000,
            owed: Vec::new(),
        },
        Event::Status {
            captures: vec![running_on("a", "es-0", "pa")],
            last: vec![finished("b", "es-0"), mine()],
            reservations: Vec::new(),
            max_capture_mb: 2000,
            owed: Vec::new(),
        },
        // Another End System's capture ended since: mine is still known.
        Event::Status {
            captures: Vec::new(),
            last: vec![finished("a", "es-0"), mine()],
            reservations: Vec::new(),
            max_capture_mb: 2000,
            owed: Vec::new(),
        },
        // Another capture of my End System ended since.
        Event::Status {
            captures: Vec::new(),
            last: vec![finished("c", "es-1")],
            reservations: Vec::new(),
            max_capture_mb: 2000,
            owed: Vec::new(),
        },
    ]);
    assert_eq!(
        s.follow(NAME).unwrap(),
        Followed::Running(running_on(NAME, "es-1", "cap0"))
    );
    assert_eq!(s.follow(NAME).unwrap(), Followed::Ended(Some(mine())));
    assert_eq!(s.follow(NAME).unwrap(), Followed::Ended(Some(mine())));
    assert_eq!(s.follow(NAME).unwrap(), Followed::Ended(None));
}

#[test]
fn a_capture_is_followed_by_its_name() {
    let env = Env::new();
    let _server = env.serve();
    let (mut mine, mut other) = (client(&env), client(&env));
    let capture = mine.start(start(), None).unwrap();
    assert_eq!(running(&mut mine, &capture).capture, capture);

    let stopped = other.stop(&capture, None).unwrap();
    let ended = Followed::Ended(Some(stopped));
    assert_eq!(mine.follow(&capture).unwrap(), ended);

    // Another capture runs: mine has ended all the same.
    let second = other.start(start(), None).unwrap();
    assert_eq!(mine.follow(&capture).unwrap(), ended);
    assert_eq!(running(&mut other, &second).capture, second);
    // Once that one is the last to end, how mine ended is no longer known.
    other.stop(&second, None).unwrap();
    assert_eq!(mine.follow(&capture).unwrap(), Followed::Ended(None));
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
    let capture = mine.start(start(), None).unwrap();
    let stopped = other.stop(&capture, Some(&id)).unwrap();
    // `no capture runs`
    assert_eq!(mine.finish(&capture, &id).unwrap().as_ref(), Some(&stopped));
    // `<capture> is not a running capture`
    let second = other.start(start(), None).unwrap();
    assert_eq!(mine.finish(&capture, &id).unwrap().as_ref(), Some(&stopped));
    assert_eq!(running(&mut other, &second).capture, second);
    // The one that stops it has the result at once.
    let finished = other.finish(&second, &id).unwrap();
    assert_eq!(finished.map(|f| f.capture), Some(second));
}

#[test]
fn a_stop_refused_while_the_capture_runs_is_an_error() {
    let mut s = answered(vec![
        Event::error("stop", "not now"),
        Event::Status {
            captures: vec![running_on(NAME, "es-1", "cap0")],
            last: Vec::new(),
            reservations: Vec::new(),
            max_capture_mb: 2000,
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
            cards: None,
        }
    );
}

#[test]
fn a_fetch_of_a_file_that_is_gone_says_who_has_it() {
    let env = Env::new();
    let _server = env.serve();
    let mut s = client(&env);
    let dest = env.path("mac/out-A.pcapng");
    let err = s
        .fetch(RECORDING, &dest, &AtomicBool::new(false))
        .unwrap_err();
    assert_eq!(err, Error::Gone(RECORDING.into()));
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
    let host = put(&env, RECORDING, 10);
    s.discard(RECORDING, None).unwrap();
    assert!(!host.exists());
    // Another client has deleted it.
    s.discard(RECORDING, None).unwrap();

    // Another client still fetches it: more than the socket takes without a reader.
    let host = put(&env, RECORDING, 8 << 20);
    let mut other = UnixStream::connect(env.socket()).unwrap();
    writeln!(other, "{{\"cmd\":\"fetch\",\"file\":\"{RECORDING}\"}}").unwrap();
    let mut lines = BufReader::with_capacity(1, other.try_clone().unwrap()).lines();
    let data = lines.next().unwrap().unwrap();
    assert!(data.contains("\"data\""), "{data}");
    s.discard(RECORDING, None).unwrap();
    assert!(host.exists());

    // Any other refusal is an error.
    let err = s.discard("../x", None).unwrap_err();
    assert!(matches!(err, Error::Agent { .. }), "{err}");
}
