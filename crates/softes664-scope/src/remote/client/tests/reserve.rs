// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Reservations at the client: `reserve`, `release`, the id in `start` and `stop`, the wait of a
//! holder between its signs of life.

use std::sync::Mutex;

use super::*;
use crate::remote::proto::{Command, Reservation, Reserve, Stopped, Totals};

/// A session whose peer answers every command with the next of `answers`, and the commands it got.
fn recorded(answers: Vec<Event>) -> (Session, Arc<Mutex<Vec<Command>>>) {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let kept = Arc::clone(&seen);
    let mut answers = answers.into_iter();
    let (s, _) = scripted(quick(), move |cmd, to| {
        kept.lock().unwrap().push(cmd.clone());
        proto::write_event(to, &answers.next().expect("an answer")).unwrap();
    });
    (s, seen)
}

#[test]
fn reserve_resume_and_release_send_their_lines() {
    let id = "5f3a91c2-1";
    let (mut s, seen) = recorded(vec![
        Event::Reserved { id: id.into() },
        Event::Reserved { id: id.into() },
        Event::Released { id: id.into() },
    ]);
    let es = vec!["es-1".to_owned(), "es-2".to_owned()];
    assert_eq!(s.reserve(&es, "me@mac", "a test", true, None).unwrap(), id);
    s.resume(id, None).unwrap();
    s.release(id, None).unwrap();
    let want = [
        Command::Reserve(Reserve {
            end_systems: es,
            who: "me@mac".into(),
            why: "a test".into(),
            resumable: true,
        }),
        Command::Resume { id: id.into() },
        Command::Release { id: id.into() },
    ];
    assert_eq!(*seen.lock().unwrap(), want);
}

#[test]
fn an_unexpected_answer_to_reserve_or_release_is_an_error() {
    let mut s = answered(vec![
        Event::Released { id: "a-1".into() },
        Event::Reserved { id: "a-1".into() },
        Event::Released { id: "a-2".into() },
    ]);
    let err = s
        .reserve(&["es-1".into()], "me", "why", false, None)
        .unwrap_err();
    assert!(
        err.to_string().contains("unexpected answer to `reserve`"),
        "{err}"
    );
    let err = s.release("a-1", None).unwrap_err();
    assert!(
        err.to_string().contains("unexpected answer to `release`"),
        "{err}"
    );
    // Another id released than the one asked for.
    let err = s.release("a-1", None).unwrap_err();
    assert!(
        err.to_string().contains("unexpected answer to `release`"),
        "{err}"
    );
}

#[test]
fn a_refused_reserve_or_release_gives_the_agents_reason() {
    let mut s = answered(vec![
        Event::error("reserve", "es-1 is reserved by deploy: new agent version"),
        Event::error("release", "the reservation a-1 is not held"),
    ]);
    let err = s
        .reserve(&["es-1".into()], "me", "why", false, None)
        .unwrap_err();
    assert_eq!(
        err.to_string(),
        "agent refused `reserve`: es-1 is reserved by deploy: new agent version"
    );
    let err = s.release("a-1", None).unwrap_err();
    assert!(
        matches!(&err, Error::Agent { cmd, .. } if cmd == "release"),
        "{err}"
    );
}

#[test]
fn a_resume_gives_the_agents_reason_and_takes_no_other_id() {
    let mut s = answered(vec![
        Event::error("resume", "the reservation a-1 is not held"),
        Event::Reserved { id: "a-2".into() },
    ]);
    let err = s.resume("a-1", None).unwrap_err();
    assert_eq!(
        err.to_string(),
        "agent refused `resume`: the reservation a-1 is not held"
    );
    let err = s.resume("a-1", None).unwrap_err();
    assert!(
        err.to_string().contains("unexpected answer to `resume`"),
        "{err}"
    );
}

/// A `release` that waits for its answer ends at once when it is aborted.
#[test]
fn a_release_without_an_answer_is_aborted() {
    let (mut s, _) = scripted(quick(), |_, _| {});
    let abort = Arc::new(AtomicBool::new(false));
    set_soon(&abort);
    let t0 = Instant::now();
    assert_eq!(s.release("a-1", Some(&abort)).unwrap_err(), Error::Aborted);
    assert!(t0.elapsed() < Duration::from_secs(2), "{:?}", t0.elapsed());
}

#[test]
fn the_reservation_goes_with_start_and_stop() {
    let totals = Totals {
        frames: [].into(),
        drops: [].into(),
        size: 1,
        ..Totals::default()
    };
    let (mut s, seen) = recorded(vec![
        Event::Started {
            file: "x.scope.pcapng".into(),
        },
        Event::Stopped(Stopped {
            file: "x.scope.pcapng".into(),
            totals: totals.clone(),
        }),
        Event::Stopped(Stopped {
            file: "x.scope.pcapng".into(),
            totals,
        }),
    ]);
    let table = CaptureTable::read(&data("tx_100.table.bin")).unwrap();
    let request = Request {
        ports: vec!["cap0".into()],
        ..Request::default()
    };
    let start = Start {
        reservation: Some("a-1".into()),
        ..request.with(&table)
    };
    s.start(start, None).unwrap();
    s.stop("x.scope.pcapng", Some("a-1")).unwrap();
    s.stop("x.scope.pcapng", None).unwrap();
    let seen = seen.lock().unwrap();
    let Command::Start(start) = &seen[0] else {
        panic!("{seen:?}")
    };
    assert_eq!(start.reservation.as_deref(), Some("a-1"));
    let stop = |reservation: Option<&str>| Command::Stop {
        file: "x.scope.pcapng".into(),
        reservation: reservation.map(str::to_owned),
    };
    assert_eq!(seen[1..], [stop(Some("a-1")), stop(None)]);
}

#[test]
fn status_gives_the_reservations() {
    let held = Reservation {
        id: "a-1".into(),
        end_systems: vec!["es-1".into()],
        who: "me".into(),
        why: "why".into(),
        held_ms: 61_000,
        lost: true,
    };
    let mut s = answered(vec![Event::Status {
        captures: Vec::new(),
        last: Vec::new(),
        reservations: vec![held.clone()],
        owed: Vec::new(),
    }]);
    assert_eq!(s.status(None).unwrap().reservations, [held]);
}

/// Between its signs of life a holder waits on the connection: until its time, until it is woken,
/// or until the connection ends.
#[test]
fn idle_waits_for_its_time_a_wake_or_the_end_of_the_connection() {
    let (mut s, peer) = scripted(quick(), |_, _| {});
    let t0 = Instant::now();
    let never = AtomicBool::new(false);
    s.idle(t0 + Duration::from_millis(300), &never).unwrap();
    assert!(t0.elapsed() >= Duration::from_millis(300));

    let wake = Arc::new(AtomicBool::new(false));
    set_soon(&wake);
    let t0 = Instant::now();
    s.idle(t0 + Duration::from_secs(10), &wake).unwrap();
    assert!(t0.elapsed() < Duration::from_secs(2), "{:?}", t0.elapsed());
    // Still in step.
    assert_eq!(peer.commands(s), Vec::<&str>::new());

    let (ours, theirs) = UnixStream::pair().unwrap();
    let hello = Event::Hello {
        version: "0.1.0".into(),
        proto: PROTO,
    };
    proto::write_event(&mut &theirs, &hello).unwrap();
    let mut s = Session::over(ours, None, "here".into(), quick(), &never).unwrap();
    thread::spawn(move || {
        thread::sleep(Duration::from_millis(300));
        drop(theirs);
    });
    let t0 = Instant::now();
    let err = s.idle(t0 + Duration::from_secs(10), &never).unwrap_err();
    assert!(matches!(err, Error::Closed { .. }), "{err}");
    assert!(t0.elapsed() < Duration::from_secs(2), "{:?}", t0.elapsed());
}

#[test]
fn an_unasked_line_breaks_an_idle_session() {
    let (ours, theirs) = UnixStream::pair().unwrap();
    let hello = Event::Hello {
        version: "0.1.0".into(),
        proto: PROTO,
    };
    proto::write_event(&mut &theirs, &hello).unwrap();
    let never = AtomicBool::new(false);
    let mut s = Session::over(ours, None, "here".into(), quick(), &never).unwrap();
    proto::write_event(&mut &theirs, &Event::Released { id: "a-1".into() }).unwrap();
    let err = s
        .idle(Instant::now() + Duration::from_secs(10), &never)
        .unwrap_err();
    assert!(err.to_string().contains("unasked"), "{err}");
    let err = s.list(None).unwrap_err();
    assert!(err.to_string().contains("out of step"), "{err}");
    drop(theirs);
}

#[test]
fn who_is_user_at_host() {
    let who = default_who();
    let (_, host) = who.split_once('@').unwrap();
    assert!(!host.is_empty() && host != "?", "{who}");
}
