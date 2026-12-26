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
        of(c, end_system).filter(|r| r.frames.get(port).is_some_and(|f| *f >= n))
    })
}

/// The frames per interface in the stats of the capture file `file`, which must have them.
fn stats_frames(env: &Env, file: &str) -> Vec<u64> {
    env.capture(file).stats.expect("a stats block").frames
}

#[test]
fn two_end_systems_are_captured_at_once() {
    let env = Env::new("pb=net:B");
    let server = env.serve();
    let (mut a, mut b) = (server.connect(), server.connect());
    let one = started_file(a.cmd(&start_line(&["cap0"])));
    let two = started_file(b.cmd(&start_line(&["pa", "pb"])));
    assert_ne!(one, two);
    reaches(&mut a, "es-1", "cap0", 2240);
    reaches(&mut a, "es-2", "pb", 2240);
    let (captures, last) = a.status();
    let seen: Vec<(&str, &str)> = captures
        .iter()
        .map(|r| (r.end_system.as_str(), r.file.as_str()))
        .collect();
    assert_eq!(seen, [("es-1", one.as_str()), ("es-2", two.as_str())]);
    assert_eq!(last, []);

    assert_eq!(b.stop(&one).totals.frames["cap0"], 2240);
    assert_eq!(a.stop(&two).totals.frames["pa"], 2240);
    assert_eq!(stats_frames(&env, &one), [2240]);
    assert_eq!(stats_frames(&env, &two), [2240, 2240]);
}

#[test]
fn a_second_start_of_an_end_system_is_refused_by_its_name() {
    let env = Env::new("cap0=idle");
    let server = env.serve();
    let (mut a, mut b) = (server.connect(), server.connect());
    let file = started_file(a.cmd(&start_line(&["cap0"])));
    for c in [&mut a, &mut b] {
        let msg = error_msg(c.cmd(&start_line(&["cap0"])), "start");
        assert_eq!(
            msg,
            format!("End System es-1 is being captured ({file}); stop it first")
        );
    }
    assert_eq!(env.shown_files(), [file.as_str()]);
    a.stop(&file);
}

#[test]
fn stopping_one_capture_leaves_the_other_running() {
    let env = Env::new("cap0=speed:1;pa=idle;pb=idle");
    let server = env.serve();
    let mut c = server.connect();
    let one = started_file(c.cmd(&start_line(&["cap0"])));
    let two = started_file(c.cmd(&start_line(&["pa", "pb"])));
    let before = reaches(&mut c, "es-1", "cap0", 1);
    c.stop(&two);
    let after = reaches(&mut c, "es-1", "cap0", before.frames["cap0"] + 1);
    assert_eq!((&after.file, &after.errors[..]), (&one, &[][..]));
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

/// `es-1`'s capture `file`, whose port ended: the status names it, and its stop is quick and
/// gives the whole file.
#[track_caller]
fn assert_ended_and_stopped(env: &Env, c: &mut Client, file: &str) {
    let run = of(c, "es-1").expect("es-1 is being captured");
    let [msg] = run.errors.as_slice() else {
        panic!("not one error: {run:?}");
    };
    assert!(msg.contains("port cap0: the recorder stopped"), "{msg}");
    let t0 = Instant::now();
    let st = c.stop(file);
    assert!(t0.elapsed() < KILL, "{:?}", t0.elapsed());
    assert_eq!(st.totals.frames["cap0"], 5);
    assert_eq!(stats_frames(env, file), [5]);
}

#[test]
fn a_port_that_ends_while_another_capture_starts_is_not_lost() {
    let (env, go) = ending_beside("pa=idle,setup_ms:1500;pb=idle");
    let server = env.serve();
    let (mut a, mut b) = (server.connect(), server.connect());
    let one = started_file(a.cmd(&start_line(&["cap0"])));
    b.send(&start_line(&["pa", "pb"]));
    // The start has begun: its file is there beside the other one.
    until("the file of the start", || {
        (env.shown_files().len() == 2).then_some(())
    });
    fs::write(&go, "").unwrap();
    let two = started_file(b.ev());
    assert_ended_and_stopped(&env, &mut a, &one);
    b.stop(&two);
}

#[test]
fn a_port_that_ends_while_another_capture_stops_is_not_lost() {
    let (env, go) = ending_beside("pa=idle,ignore_int;pb=idle");
    let mut server = env.serve();
    let (mut a, mut b) = (server.connect(), server.connect());
    let one = started_file(a.cmd(&start_line(&["cap0"])));
    let two = started_file(b.cmd(&start_line(&["pa", "pb"])));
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
        let file = started_file(c.cmd(&start_line(ports)));
        let st = c.stop(&file);
        (file, st.totals)
    };
    let (first, _) = stop_one(&mut c, &["cap0"]);
    let (two, two_totals) = stop_one(&mut c, &["pa", "pb"]);
    let (one, one_totals) = stop_one(&mut c, &["cap0"]);
    assert_ne!(first, one);
    let finished = |file: &str, end_system: &str, totals: proto::Totals| proto::Finished {
        file: file.into(),
        end_system: end_system.into(),
        outcome: proto::Outcome::Done(totals),
    };
    let (captures, last) = c.status();
    assert_eq!(captures, []);
    assert_eq!(
        last,
        [
            finished(&one, "es-1", one_totals),
            finished(&two, "es-2", two_totals)
        ]
    );
}

#[test]
fn a_signal_finishes_both_captures_and_puts_their_cards_back() {
    let env = Env::new("cap0=speed:1,drops:1;pa=speed:1,drops:2;pb=net:B,speed:1,drops:3");
    for port in ["cap0", "pa", "pb"] {
        env.set_sys(port, "card", AUTO);
    }
    let mut server = env.serve();
    let mut c = server.connect();
    let one = started_file(c.cmd(&start_line(&["cap0"])));
    let two = started_file(c.cmd(&start_line(&["pa", "pb"])));
    reaches(&mut c, "es-1", "cap0", 1);
    reaches(&mut c, "es-2", "pb", 1);
    for port in ["cap0", "pa", "pb"] {
        assert_eq!(env.card(port), fixed(100), "{port} while it runs");
    }
    assert_eq!(server.terminate().code(), Some(0));
    let mut want = vec![one.clone(), two.clone()];
    want.sort();
    assert_eq!(env.files(), want);
    for (file, drops) in [(&one, vec![1]), (&two, vec![2, 3])] {
        let cap = env.capture(file);
        let stats = cap.stats.expect("a stats block");
        assert_eq!(stats.drops, drops, "{file}");
        let records: Vec<u64> = cap.channels.iter().map(|c| c.ranges.len() as u64).collect();
        assert_eq!(stats.frames, records, "{file}");
    }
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
    // The start has begun: its file is there.
    until("the file of the start", || env.files().pop());
    let mut b = server.connect();
    let hello = b.cmd(r#"{"cmd":"hello"}"#);
    assert!(matches!(hello, Event::Hello { proto: 4, .. }), "{hello:?}");
    let records = |l: &String| l.contains("port pa: records");
    assert!(!server.log_now().iter().any(records), "the start is over");
    let file = started_file(a.ev());
    a.stop(&file);
}

/// At a signal the captures are stopped one after another; `es-1`'s port that ends while `es-2`
/// is stopped is not waited for, and its file is whole.
#[test]
fn a_port_that_ends_while_a_signal_stops_another_capture_is_not_lost() {
    let (env, go) = ending_beside("pa=idle,ignore_int;pb=idle");
    let mut server = env.serve();
    let mut c = server.connect();
    let one = started_file(c.cmd(&start_line(&["cap0"])));
    let two = started_file(c.cmd(&start_line(&["pa", "pb"])));
    // `es-2` is stopped first; the guard of `pa` waits 5 s before it kills its recorder.
    let t0 = Instant::now();
    server.signal(libc::SIGTERM);
    server.is_stopping(&two);
    fs::write(&go, "").unwrap();
    assert_eq!(server.wait_exit(WAIT).code(), Some(0));
    assert!(t0.elapsed() < 2 * KILL, "{:?}", t0.elapsed());
    let mut want = vec![one.clone(), two];
    want.sort();
    assert_eq!(env.files(), want);
    assert_eq!(stats_frames(&env, &one), [5]);
}

/// A Ctrl-C in the terminal of an agent started by hand reaches the agent, the guards and the
/// recorders at once. The recorders of `es-1` have ended before the agent comes to its stop, and
/// were asked to all the same: both files are whole, with the drops of every port.
#[test]
fn a_ctrl_c_to_the_whole_group_ends_every_capture_well() {
    let env =
        Env::new("cap0=nopace,drops:1;pa=nopace,drops:2,stop_ms:1000;pb=nopace,net:B,drops:3");
    let (mut server, mut c) = env.client();
    let one = started_file(c.cmd(&start_line(&["cap0"])));
    let two = started_file(c.cmd(&start_line(&["pa", "pb"])));
    reaches(&mut c, "es-1", "cap0", 2240);
    reaches(&mut c, "es-2", "pa", 2240);
    reaches(&mut c, "es-2", "pb", 2240);
    server.group.signal(libc::SIGINT);
    assert_eq!(server.wait_exit(WAIT).code(), Some(0));
    let log = server.last_log();
    let faults: Vec<&String> = log.iter().filter(|l| l.contains("the recorder ")).collect();
    assert_eq!(faults, [""; 0], "{log:#?}");
    let drops = |file: &str| env.capture(file).stats.expect("a stats block").drops;
    assert_eq!((drops(&one), drops(&two)), (vec![1], vec![2, 3]));
    let mut files = vec![one, two];
    files.sort();
    assert_eq!(env.files(), files);
}
