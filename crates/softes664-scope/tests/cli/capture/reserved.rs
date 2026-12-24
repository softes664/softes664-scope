// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! `capture` in a reservation: the id of `SCOPE_RESERVATION` goes with its `start` and `stop`.

use super::*;

/// A client that holds `es-1` for `tester` because of `board`; its id.
fn holder(env: &CaptureEnv) -> (Client, String) {
    let mut c = Client::connect(env);
    let reserved =
        c.cmd(r#"{"cmd":"reserve","end_systems":["es-1"],"who":"tester","why":"board"}"#);
    assert_eq!(reserved["ev"], "reserved", "{reserved}");
    let id = reserved["id"].as_str().unwrap().to_owned();
    (c, id)
}

/// `capture --seconds 1` of `es-1` with `SCOPE_RESERVATION` set to `id`.
fn capture_in(env: &CaptureEnv, id: &str) -> Ended {
    let mut cmd = capture(env, &env.unix());
    cmd.args(["--seconds", "1"]).env("SCOPE_RESERVATION", id);
    Job::spawn(cmd).end()
}

#[test]
fn a_capture_in_a_held_reservation_starts_stops_and_fetches() {
    let env = CaptureEnv::new();
    let server = env.serve(FAST);
    let (mut c, id) = holder(&env);
    let r = capture_in(&env, &id);
    assert_eq!(r.code, Some(0), "{}", r.stderr);
    fetched_frames(&env);
    assert!(env.host_files().is_empty(), "{:?}", env.host_files());
    // Still held: the capture did not take it.
    let status = c.cmd(r#"{"cmd":"status"}"#);
    assert_eq!(status["reservations"][0]["id"], id.as_str(), "{status}");
    drop((c, server));
    env.assert_no_leftovers();
}

#[test]
fn a_capture_in_an_ended_reservation_fails_before_it_starts() {
    let env = CaptureEnv::new();
    let _server = env.serve(FAST);
    let (mut c, id) = holder(&env);
    let released = c.cmd(&format!(r#"{{"cmd":"release","id":"{id}"}}"#));
    assert_eq!(released["ev"], "released", "{released}");
    let r = capture_in(&env, &id);
    assert_eq!(r.code, Some(1), "{}", r.stderr);
    let why = format!("the reservation {id} has ended");
    assert!(r.stderr.contains(&why), "{}", r.stderr);
    assert!(!r.stderr.contains("started"), "{}", r.stderr);
    assert!(env.host_files().is_empty(), "{:?}", env.host_files());
    assert!(!env.path("out.scope.pcapng").exists());
}

#[test]
fn a_capture_of_a_reserved_end_system_names_the_holder() {
    let env = CaptureEnv::new();
    let _server = env.serve(FAST);
    let (_c, _) = holder(&env);
    let mut cmd = capture(&env, &env.unix());
    cmd.args(["--seconds", "1"]);
    let r = Job::spawn(cmd).end();
    assert_eq!(r.code, Some(1), "{}", r.stderr);
    assert!(
        r.stderr.contains("es-1 is reserved by tester: board"),
        "{}",
        r.stderr
    );
    assert!(env.host_files().is_empty(), "{:?}", env.host_files());
}

#[test]
fn an_empty_reservation_variable_counts_as_not_set() {
    let env = CaptureEnv::new();
    let _server = env.serve(FAST);
    let r = capture_in(&env, "");
    assert_eq!(r.code, Some(0), "{}", r.stderr);
    fetched_frames(&env);
}
