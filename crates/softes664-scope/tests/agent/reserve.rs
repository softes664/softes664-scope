// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Reservations: `reserve` and `release`, the `reservation` of `start` and `stop`, and the end of
//! a reservation with its connection or its silence, which ends the capture started in it.

use super::*;

#[test]
fn a_start_of_a_reserved_end_system_needs_its_id() {
    let env = Env::new("cap0=idle;pa=idle;pb=idle");
    let server = env.serve();
    let (mut holder, mut other) = (server.connect(), server.connect());
    let id = reserve(&mut holder, &["es-1"]);
    let [held] = <[proto::Reservation; 1]>::try_from(reservations(&mut other)).unwrap();
    assert_eq!(
        (
            &held.id,
            &held.end_systems[..],
            &held.who[..],
            &held.why[..]
        ),
        (&id, &["es-1".to_string()][..], WHO, WHY)
    );

    // Free, without an id: starts.
    let free = started(other.cmd(&start_line(&["pa", "pb"])));
    other.stop(&free);

    // Reserved, without an id or with another one: refused, the holder named.
    let msg = error_msg(other.cmd(&start_line(&["cap0"])), "start");
    assert_eq!(msg, held_by_tester("es-1"));
    let id_2 = reserve(&mut other, &["es-2"]);
    let msg = error_msg(other.cmd(&start_in(&["cap0"], &id_2)), "start");
    assert_eq!(msg, held_by_tester("es-1"));
    assert_eq!(env.files(), files_of(&free, &["A", "B"]));

    // Reserved, the right id: starts.
    let capture = started(holder.cmd(&start_in(&["cap0"], &id)));

    // Free, with an id that has ended or that holds other End Systems: refused.
    let released = Event::Released { id: id_2.clone() };
    assert_eq!(other.cmd(&release_line(&id_2)), released);
    let msg = error_msg(other.cmd(&start_in(&["pa"], &id_2)), "start");
    assert_eq!(msg, format!("the reservation {id_2} has ended"));
    let id_3 = reserve(&mut other, &["spare-1"]);
    let msg = error_msg(other.cmd(&start_in(&["pa", "pb"], &id_3)), "start");
    assert_eq!(msg, format!("the reservation {id_3} does not hold es-2"));
    let mut files = vec![format!(".{capture}-A.rec")];
    files.extend(files_of(&free, &["A", "B"]));
    assert_eq!(env.files(), files, "only the capture that runs");
    assert!(matches!(
        holder.cmd(&stop_in(&capture, &id)),
        Event::Stopped(_)
    ));
}

#[test]
fn a_start_in_a_reservation_that_has_ended_is_refused() {
    let env = Env::new("cap0=idle");
    let server = env.serve();
    let mut c = server.connect();
    let id = reserve(&mut c, &["es-1"]);
    assert_eq!(
        c.cmd(&release_line(&id)),
        Event::Released { id: id.clone() }
    );
    assert_eq!(reservations(&mut c), []);
    let (prefix, _) = id.split_once('-').unwrap();
    for gone in [id.clone(), format!("{prefix}-99"), "0000000a-1".into()] {
        let msg = error_msg(c.cmd(&start_in(&["cap0"], &gone)), "start");
        assert_eq!(msg, format!("the reservation {gone} has ended"));
    }
    let msg = error_msg(c.cmd(&release_line(&id)), "release");
    assert_eq!(msg, format!("the reservation {id} is not held"));
    assert!(env.files().is_empty(), "{:?}", env.files());
}

#[test]
fn a_stop_of_a_reserved_end_system_needs_its_id() {
    let env = Env::new("cap0=idle;pa=idle;pb=idle");
    let server = env.serve();
    let (mut holder, mut other) = (server.connect(), server.connect());

    // Free: stops, whatever id.
    let free = started(other.cmd(&start_line(&["pa", "pb"])));
    assert!(matches!(
        other.cmd(&stop_in(&free, "0000000a-1")),
        Event::Stopped(_)
    ));

    let id = reserve(&mut holder, &["es-1"]);
    let capture = started(holder.cmd(&start_in(&["cap0"], &id)));
    let id_2 = reserve(&mut other, &["es-2"]);
    for line in [
        stop_line(&capture),
        stop_in(&capture, &id_2),
        stop_in(&capture, "x"),
    ] {
        let msg = error_msg(other.cmd(&line), "stop");
        assert_eq!(msg, held_by_tester("es-1"), "{line}");
    }
    assert_eq!(other.status().0.len(), 1);
    assert!(matches!(
        holder.cmd(&stop_in(&capture, &id)),
        Event::Stopped(_)
    ));

    // Free: an id that has ended stops a capture too.
    let released = Event::Released { id: id_2.clone() };
    assert_eq!(other.cmd(&release_line(&id_2)), released);
    let capture = started(other.cmd(&start_line(&["pa", "pb"])));
    assert!(matches!(
        other.cmd(&stop_in(&capture, &id_2)),
        Event::Stopped(_)
    ));
}

#[test]
fn a_holder_that_leaves_ends_its_capture_and_the_next_one_starts() {
    let env = Env::new("cap0=speed:1");
    env.set_sys("cap0", "card", AUTO);
    let server = env.serve();
    let mut holder = server.connect();
    let id = reserve(&mut holder, &["es-1"]);
    let capture = started(holder.cmd(&start_in(&["cap0"], &id)));
    assert_eq!(env.card("cap0"), fixed(100));
    let mut other = server.connect();
    close(holder, &mut other, &[]);

    let (captures, last) = other.status();
    assert_eq!(captures, []);
    let [ended] = <[Finished; 1]>::try_from(last).unwrap();
    assert!(
        ended.capture == capture && ended.failed.is_empty() && ended.cards.is_none(),
        "{ended:?}"
    );
    assert_eq!(reservations(&mut other), []);
    assert_eq!(env.card("cap0"), AUTO);
    assert!(finished(&env, &capture));
    let next = started(other.cmd(&start_line(&["cap0"])));
    other.stop(&next);
}

/// The `start` waits behind the slow stop of another End System when its client closes the
/// connection. It is carried out, and its capture ends with the reservation.
#[test]
fn a_waiting_start_whose_holder_has_left_leaves_no_capture() {
    let env = Env::new("cap0=idle;pa=idle,ignore_int;pb=idle");
    let server = env.serve();
    let (mut holder, mut other) = (server.connect(), server.connect());
    let two = started(other.cmd(&start_line(&["pa", "pb"])));
    let id = reserve(&mut holder, &["es-1"]);
    other.send(&stop_line(&two));
    holder.send(&start_in(&["cap0"], &id));
    drop(holder);
    assert!(matches!(other.ev(), Event::Stopped(_)));
    let capture = until("the end of the capture", || {
        let (_, last) = other.status();
        let ended = last.into_iter().find(|l| l.end_system == "es-1");
        ended.map(|l| l.capture)
    });
    assert_eq!(
        (other.status().0, reservations(&mut other)),
        (vec![], vec![])
    );
    assert!(finished(&env, &capture));
    let next = started(other.cmd(&start_line(&["cap0"])));
    other.stop(&next);
}

#[test]
fn a_silent_holder_loses_its_reservation_and_its_capture() {
    let env = Env::new("cap0=speed:1");
    env.set_sys("cap0", "card", AUTO);
    let mut server = env.serve_with_silence(1000);
    let mut holder = server.connect();
    let id = reserve(&mut holder, &["es-1"]);
    let capture = started(holder.cmd(&start_in(&["cap0"], &id)));
    // A holder that speaks keeps it.
    for _ in 0..6 {
        thread::sleep(Duration::from_millis(300));
        assert_eq!(reservations(&mut holder).len(), 1);
    }

    // Silent: nobody sends the agent anything.
    let t0 = Instant::now();
    until("the capture ended", || {
        (env.card("cap0") == AUTO && finished(&env, &capture)).then_some(())
    });
    assert!(
        t0.elapsed() >= Duration::from_millis(900),
        "{:?}",
        t0.elapsed()
    );
    server.logged(&id, "its holder was silent");

    let mut other = server.connect();
    assert_eq!(reservations(&mut other), []);
    let (captures, last) = other.status();
    assert_eq!((captures.len(), last.len()), (0, 1));
    let msg = error_msg(holder.cmd(&start_in(&["cap0"], &id)), "start");
    assert_eq!(msg, format!("the reservation {id} has ended"));
}

#[test]
fn a_capture_without_a_reservation_goes_on_after_its_client() {
    let env = Env::new("cap0=idle;pa=idle;pb=idle");
    let server = env.serve();
    let mut c = server.connect();
    let capture = started(c.cmd(&start_line(&["cap0"])));
    reserve(&mut c, &["es-2"]);
    let mut other = server.connect();
    close(c, &mut other, &[]);

    let (captures, _) = other.status();
    assert_eq!(captures.len(), 1, "{captures:?}");
    assert_eq!(captures[0].capture, capture);
    assert_eq!(reservations(&mut other), []);
    other.stop(&capture);
}

#[test]
fn release_ends_the_capture_started_in_the_reservation() {
    let env = Env::new("cap0=idle");
    env.set_sys("cap0", "card", AUTO);
    let server = env.serve();
    let mut c = server.connect();
    let id = reserve(&mut c, &["es-1"]);
    let capture = started(c.cmd(&start_in(&["cap0"], &id)));
    assert_eq!(c.cmd(&release_line(&id)), Event::Released { id });
    let (captures, last) = c.status();
    assert_eq!((captures.len(), &last[0].capture), (0, &capture));
    assert_eq!(env.card("cap0"), AUTO);
    assert!(finished(&env, &capture));
}

/// The captures of a reservation end one after another: a port of the second (`pa`) that ends
/// while the first is stopped is not waited for, and has all its frames.
#[test]
fn a_port_that_ends_while_its_reservation_ends_is_not_lost() {
    let mut env = Env::new("");
    let go = env.dir.path().join("go");
    // The guard of `cap0` waits 5 s before it kills its recorder; `pa` ends after 5 frames once
    // `go` exists.
    env.fake_modes = format!(
        "cap0=idle,ignore_int;pa=from:{},exit_after:5;pb=idle",
        go.display()
    );
    let server = env.serve();
    let mut c = server.connect();
    let id = reserve(&mut c, &["es-1", "es-2"]);
    started(c.cmd(&start_in(&["cap0"], &id)));
    let two = started(c.cmd(&start_in(&["pa", "pb"], &id)));
    let t0 = Instant::now();
    c.send(&release_line(&id));
    thread::sleep(Duration::from_millis(300));
    fs::write(&go, "").unwrap();
    assert_eq!(c.ev(), Event::Released { id });
    assert!(t0.elapsed() < Duration::from_secs(8), "{:?}", t0.elapsed());
    let (captures, last) = c.status();
    assert_eq!(captures, []);
    let ended = last
        .iter()
        .find(|f| f.capture == two)
        .expect("es-2 in last");
    assert_eq!(ended.frames["pa"], Some(5));
    assert_eq!(env.frames(&two, "A").0.len(), 5);
}

#[test]
fn an_end_system_that_is_captured_is_not_reserved() {
    let env = Env::new("cap0=idle");
    let server = env.serve();
    let mut c = server.connect();
    let capture = started(c.cmd(&start_line(&["cap0"])));
    for es in [&["es-1"][..], &["es-2", "es-1"]] {
        let msg = error_msg(c.cmd(&reserve_line(es, WHO, WHY)), "reserve");
        assert_eq!(
            msg,
            format!("End System es-1 is being captured ({capture}); stop it first")
        );
    }
    // All or nothing: es-2 is not held either.
    assert_eq!(reservations(&mut c), []);
    c.stop(&capture);
    reserve(&mut c, &["es-2", "es-1"]);
}

#[test]
fn bad_reservations_are_refused() {
    let env = Env::new("");
    let server = env.serve();
    let mut c = server.connect();
    reserve(&mut c, &["spare-1"]);
    let long = "x".repeat(201);
    let cases: [(&[&str], &str, &str, &str); 10] = [
        (
            &["es-1"][..],
            "",
            WHY,
            "`who` must have 1 to 200 characters, it has 0",
        ),
        (
            &["es-1"],
            WHO,
            "",
            "`why` must have 1 to 200 characters, it has 0",
        ),
        (
            &["es-1"],
            &long,
            WHY,
            "`who` must have 1 to 200 characters, it has 201",
        ),
        (
            &["es-1"],
            WHO,
            &long,
            "`why` must have 1 to 200 characters, it has 201",
        ),
        (&["es-1"], "a\u{1b}b", WHY, "`who` has a control character"),
        (&["es-1"], WHO, "a\nb", "`why` has a control character"),
        (
            &["es-1", "nope"],
            WHO,
            WHY,
            "End System nope unknown (not in the agent's configuration)",
        ),
        (
            &["es-1", "es-2", "es-1"],
            WHO,
            WHY,
            "End System es-1 given twice",
        ),
        (&[], WHO, WHY, "no End System given"),
        (
            &["es-1", "spare-1"],
            WHO,
            WHY,
            "spare-1 is reserved by tester: board test",
        ),
    ];
    for (es, who, why, want) in cases {
        let msg = error_msg(c.cmd(&reserve_line(es, who, why)), "reserve");
        assert_eq!(msg, want, "{es:?} {who:?} {why:?}");
    }
    let msg = error_msg(c.cmd(r#"{"cmd":"reserve","who":"a","why":"b"}"#), "reserve");
    assert!(msg.contains("`end_systems`"), "{msg}");
    assert_eq!(reservations(&mut c).len(), 1);
    assert_eq!(reserve(&mut c, &["es-1"]).split_once('-').unwrap().1, "2");
}

/// The id is no secret: another connection may release the reservation, and the capture in it ends.
#[test]
fn another_connection_may_release_a_reservation() {
    let env = Env::new("cap0=idle");
    let server = env.serve();
    let (mut holder, mut other) = (server.connect(), server.connect());
    let id = reserve(&mut holder, &["es-1"]);
    let capture = started(holder.cmd(&start_in(&["cap0"], &id)));
    assert_eq!(other.cmd(&release_line(&id)), Event::Released { id });
    assert_eq!(reservations(&mut holder), []);
    let (captures, last) = holder.status();
    assert_eq!((captures.len(), &last[0].capture), (0, &capture));
}

/// A `start` looks at "reserved" and "captured" before the cards: a refused one sets no card.
#[test]
fn a_refused_start_leaves_the_cards_alone() {
    let env = Env::new("cap0=idle;pa=idle;pb=idle");
    let server = env.serve();
    let (mut holder, mut other) = (server.connect(), server.connect());
    reserve(&mut holder, &["es-1"]);
    let log = |port: &str| {
        let path = env.dir.path().join("sys/class/net").join(port);
        fs::read_to_string(path.join("card.log")).unwrap_or_default()
    };
    let before = log("cap0");
    let msg = error_msg(other.cmd(&start_line(&["cap0"])), "start");
    assert_eq!(msg, held_by_tester("es-1"));
    assert_eq!(log("cap0"), before);

    let capture = started(other.cmd(&start_line(&["pa", "pb"])));
    let before = log("pa");
    let msg = error_msg(holder.cmd(&start_line(&["pa", "pb"])), "start");
    assert!(msg.contains("is being captured"), "{msg}");
    assert_eq!(log("pa"), before);
    other.stop(&capture);
}

/// A holder whose command waits in the agent (behind another client's slow stop) is not silent:
/// its reservation and its capture survive the wait.
#[test]
fn a_holder_whose_command_waits_is_not_silent() {
    let env = Env::new("cap0=idle;pa=idle,ignore_int;pb=idle");
    let mut server = env.serve_with_silence(1000);
    let (mut holder, mut other) = (server.connect(), server.connect());
    let id = reserve(&mut holder, &["es-1"]);
    let capture = started(holder.cmd(&start_in(&["cap0"], &id)));
    let two = started(other.cmd(&start_line(&["pa", "pb"])));
    // The guard of `pa` waits 5 s before it kills its recorder.
    other.send(&stop_line(&two));
    server.is_stopping(&two);
    holder.send(STATUS);
    assert!(matches!(other.ev(), Event::Stopped(_)));
    match holder.ev() {
        Event::Status {
            captures,
            reservations,
            ..
        } => {
            assert_eq!(captures.len(), 1, "{captures:?}");
            assert_eq!(captures[0].capture, capture);
            assert_eq!(reservations.len(), 1, "{reservations:?}");
        }
        ev => panic!("expected status, got {ev:?}"),
    }
    assert!(matches!(
        holder.cmd(&stop_in(&capture, &id)),
        Event::Stopped(_)
    ));
}

/// `hello` is a sign of life too, although the connection's reader answers it.
#[test]
fn a_holder_that_only_says_hello_keeps_its_reservation() {
    let env = Env::new("");
    let server = env.serve_with_silence(1000);
    let (mut holder, mut other) = (server.connect(), server.connect());
    let id = reserve(&mut holder, &["es-1"]);
    for _ in 0..8 {
        thread::sleep(Duration::from_millis(300));
        assert!(matches!(
            holder.cmd(r#"{"cmd":"hello"}"#),
            Event::Hello { .. }
        ));
    }
    let held = reservations(&mut other);
    assert_eq!(held.len(), 1, "{held:?}");
    assert_eq!(held[0].id, id);
}
