// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Captures of several End Systems at once: `es-1` (`cap0`) and `es-2` (`pa`, `pb`).

use super::*;

/// The running capture of the End System `end_system`.
fn of(c: &mut Client, end_system: &str) -> Option<Running> {
    let (captures, _) = c.status();
    captures.into_iter().find(|r| r.end_system == end_system)
}

/// The running capture of `end_system` once `port` has at least `n` frames.
fn reaches(c: &mut Client, end_system: &str, port: &str, n: u64) -> Running {
    until("the frames", || {
        of(c, end_system).filter(|r| r.frames.get(port).is_some_and(|f| *f >= Some(n)))
    })
}

/// The frames in the recordings of the capture `capture` on the networks `nets`.
fn recorded(env: &Env, capture: &str, nets: &[&str]) -> Vec<usize> {
    let frames = nets.iter().map(|net| env.frames(capture, net).0.len());
    frames.collect()
}

/// The files of two captures on `cap0` and on `pa` and `pb`, whose recorders have all ended well, sorted.
fn files_of_both(one: &str, two: &str) -> Vec<String> {
    let mut files = [files_of(one, &["A"]), files_of(two, &["A", "B"])].concat();
    files.sort();
    files
}

#[test]
fn two_end_systems_are_captured_at_once() {
    let env = Env::new("pb=net:B");
    let server = env.serve();
    let (mut a, mut b) = (server.connect(), server.connect());
    let one = started(a.cmd(&start_line(&["cap0"])));
    let two = started(b.cmd(&start_line(&["pa", "pb"])));
    assert_ne!(one, two);
    reaches(&mut a, "es-1", "cap0", 2240);
    reaches(&mut a, "es-2", "pb", 2240);
    let (captures, last) = a.status();
    let seen: Vec<(&str, &str)> = captures
        .iter()
        .map(|r| (r.end_system.as_str(), r.capture.as_str()))
        .collect();
    assert_eq!(seen, [("es-1", one.as_str()), ("es-2", two.as_str())]);
    assert_eq!(last, []);

    assert_eq!(b.stop(&one).frames["cap0"], Some(2240));
    assert_eq!(a.stop(&two).frames["pa"], Some(2240));
    assert_eq!(recorded(&env, &one, &["A"]), [2240]);
    assert_eq!(recorded(&env, &two, &["A", "B"]), [2240, 2240]);
}

#[test]
fn a_second_start_of_an_end_system_is_refused_by_its_name() {
    let env = Env::new("cap0=idle");
    let server = env.serve();
    let (mut a, mut b) = (server.connect(), server.connect());
    let capture = started(a.cmd(&start_line(&["cap0"])));
    for c in [&mut a, &mut b] {
        let msg = error_msg(c.cmd(&start_line(&["cap0"])), "start");
        assert_eq!(
            msg,
            format!("End System es-1 is being captured ({capture}); stop it first")
        );
    }
    assert_eq!(env.files(), [format!(".{capture}-A.rec")]);
    a.stop(&capture);
}

#[test]
fn stopping_one_capture_leaves_the_other_running() {
    let env = Env::new("cap0=speed:1;pa=idle;pb=idle");
    let server = env.serve();
    let mut c = server.connect();
    let one = started(c.cmd(&start_line(&["cap0"])));
    let two = started(c.cmd(&start_line(&["pa", "pb"])));
    let before = reaches(&mut c, "es-1", "cap0", 1);
    c.stop(&two);
    let after = reaches(&mut c, "es-1", "cap0", before.frames["cap0"].unwrap() + 1);
    assert_eq!((&after.capture, &after.errors[..]), (&one, &[][..]));
    assert_eq!(of(&mut c, "es-2"), None);
    c.stop(&one);
}

/// `es-1`'s port ends after 5 frames once the file `go` exists; `es-2`'s capture runs in the
/// modes `es_2`.
fn ending_beside(es_2: &str) -> (Env, PathBuf) {
    let mut env = Env::new("");
    let go = env.dir.path().join("go");
    env.fake_modes = format!("cap0=from:{},exit_after:5;{es_2}", go.display());
    (env, go)
}

/// `es-1`'s capture `capture`, whose port ended: the status names it, and its stop is quick and
/// gives every frame.
#[track_caller]
fn assert_ended_and_stopped(env: &Env, c: &mut Client, capture: &str) {
    let run = of(c, "es-1").expect("es-1 is being captured");
    let [msg] = run.errors.as_slice() else {
        panic!("not one error: {run:?}");
    };
    assert!(msg.contains("port cap0: the recorder stopped"), "{msg}");
    let t0 = Instant::now();
    let st = c.stop(capture);
    assert!(t0.elapsed() < KILL, "{:?}", t0.elapsed());
    assert_eq!(st.frames["cap0"], Some(5));
    assert_eq!(recorded(env, capture, &["A"]), [5]);
}

#[test]
fn a_port_that_ends_while_another_capture_starts_is_not_lost() {
    let (env, go) = ending_beside("pa=idle,setup_ms:1500;pb=idle");
    let mut server = env.serve();
    let (mut a, mut b) = (server.connect(), server.connect());
    let one = started(a.cmd(&start_line(&["cap0"])));
    b.send(&start_line(&["pa", "pb"]));
    // The start has begun.
    server.logged("pa: ", "recorder pid");
    fs::write(&go, "").unwrap();
    let two = started(b.ev());
    assert_ended_and_stopped(&env, &mut a, &one);
    b.stop(&two);
}

#[test]
fn a_port_that_ends_while_another_capture_stops_is_not_lost() {
    let (env, go) = ending_beside("pa=idle,ignore_int;pb=idle");
    let mut server = env.serve();
    let (mut a, mut b) = (server.connect(), server.connect());
    let one = started(a.cmd(&start_line(&["cap0"])));
    let two = started(b.cmd(&start_line(&["pa", "pb"])));
    // The guard of `pa` waits 5 s before it kills its recorder.
    b.send(&stop_line(&two));
    server.is_stopping(&two);
    fs::write(&go, "").unwrap();
    assert!(matches!(b.ev(), Event::Stopped(_)));
    assert_ended_and_stopped(&env, &mut a, &one);
}

#[test]
fn last_keeps_one_capture_per_end_system() {
    let env = Env::new("cap0=idle;pa=idle;pb=idle");
    let server = env.serve();
    let mut c = server.connect();
    let stop_one = |c: &mut Client, ports: &[&str]| {
        let capture = started(c.cmd(&start_line(ports)));
        c.stop(&capture)
    };
    let first = stop_one(&mut c, &["cap0"]);
    let two = stop_one(&mut c, &["pa", "pb"]);
    let one = stop_one(&mut c, &["cap0"]);
    assert_ne!(first.capture, one.capture);
    assert_eq!((&*one.end_system, &*two.end_system), ("es-1", "es-2"));
    let (captures, last) = c.status();
    assert_eq!(captures, []);
    assert_eq!(last, [one, two]);
}

#[test]
fn a_signal_finishes_both_captures_and_puts_their_cards_back() {
    let env = Env::new("cap0=speed:1;pa=speed:1;pb=net:B,speed:1");
    for port in ["cap0", "pa", "pb"] {
        env.set_sys(port, "card", AUTO);
    }
    let mut server = env.serve();
    let mut c = server.connect();
    let one = started(c.cmd(&start_line(&["cap0"])));
    let two = started(c.cmd(&start_line(&["pa", "pb"])));
    reaches(&mut c, "es-1", "cap0", 1);
    reaches(&mut c, "es-2", "pb", 1);
    for port in ["cap0", "pa", "pb"] {
        assert_eq!(env.card(port), fixed(100), "{port} while it runs");
    }
    assert_eq!(server.terminate().code(), Some(0));
    assert_eq!(env.files(), files_of_both(&one, &two));
    assert!(finished(&env, &one) && finished(&env, &two));
    for port in ["cap0", "pa", "pb"] {
        assert_eq!(env.card(port), AUTO, "{port} put back");
    }
}

/// `hello` does not wait behind a start: the connection's reader answers it.
#[test]
fn a_new_client_gets_its_hello_while_a_slow_start_runs() {
    let env = Env::new("pa=idle,setup_ms:4000;pb=idle");
    let mut server = env.serve();
    let mut a = server.connect();
    a.send(&start_line(&["pa", "pb"]));
    // The start has begun.
    server.logged("pa: ", "recorder pid");
    let mut b = server.connect();
    let hello = b.cmd(r#"{"cmd":"hello"}"#);
    assert!(matches!(hello, Event::Hello { proto: 6, .. }), "{hello:?}");
    let records = |l: &String| l.contains("port pa: records");
    assert!(!server.log_now().iter().any(records), "the start is over");
    let capture = started(a.ev());
    a.stop(&capture);
}

/// At a signal the captures are stopped one after another; `es-1`'s port that ends while `es-2`
/// is stopped is not waited for, and has all its frames.
#[test]
fn a_port_that_ends_while_a_signal_stops_another_capture_is_not_lost() {
    let (env, go) = ending_beside("pa=idle,ignore_int;pb=idle");
    let mut server = env.serve();
    let mut c = server.connect();
    let one = started(c.cmd(&start_line(&["cap0"])));
    let two = started(c.cmd(&start_line(&["pa", "pb"])));
    // `es-2` is stopped first; the guard of `pa` waits 5 s before it kills its recorder.
    let t0 = Instant::now();
    server.signal(libc::SIGTERM);
    server.is_stopping(&two);
    fs::write(&go, "").unwrap();
    assert_eq!(server.wait_exit(WAIT).code(), Some(0));
    assert!(t0.elapsed() < 2 * KILL, "{:?}", t0.elapsed());
    assert!(finished(&env, &two), "{:?}", env.files());
    assert_eq!(recorded(&env, &one, &["A"]), [5]);
}

/// A Ctrl-C in the terminal of an agent started by hand reaches the agent, the guards and the
/// recorders at once. The recorders of `es-1` have ended before the agent comes to its stop, and
/// were asked to all the same: every recording is whole.
#[test]
fn a_ctrl_c_to_the_whole_group_ends_every_capture_well() {
    let env = Env::new("cap0=nopace;pa=nopace,stop_ms:1000;pb=nopace,net:B");
    let (mut server, mut c) = env.client();
    let one = started(c.cmd(&start_line(&["cap0"])));
    let two = started(c.cmd(&start_line(&["pa", "pb"])));
    reaches(&mut c, "es-1", "cap0", 2240);
    reaches(&mut c, "es-2", "pa", 2240);
    reaches(&mut c, "es-2", "pb", 2240);
    server.group.signal(libc::SIGINT);
    assert_eq!(server.wait_exit(WAIT).code(), Some(0));
    let log = server.last_log();
    let faults: Vec<&String> = log.iter().filter(|l| l.contains("the recorder ")).collect();
    assert_eq!(faults, [""; 0], "{log:#?}");
    assert_eq!(env.files(), files_of_both(&one, &two));
    assert!(finished(&env, &one) && finished(&env, &two));
}
