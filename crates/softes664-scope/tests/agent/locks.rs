// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The lock of a port, held as long as a recorder may run on it: at the start of the agent, at a
//! `start`, and after the end of a capture whose recorder has lost its guard.

use std::os::unix::fs::PermissionsExt;

use softes664_traffic_sender::locks::RunFolder;

use super::recorder::hidden;
use super::*;

/// The lock file of `port`, held as by a recorder of a former agent.
fn hold(env: &Env, port: &str) -> fs::File {
    let path = env.home().join(format!("recorder-{port}.lock"));
    let file = fs::File::create(path).unwrap();
    file.try_lock().unwrap();
    file
}

/// Also for a port that the configuration no longer has; no client is served meanwhile, and what the
/// recorder may still write keeps its hidden name.
#[test]
fn a_new_agent_waits_for_the_recorders_of_a_former_one() {
    let env = Env::new("");
    let locks = [hold(&env, "pa"), hold(&env, "old")];
    fs::create_dir_all(env.captures()).unwrap();
    fs::write(env.captures().join(hidden("s-es", "A")), b"abc").unwrap();
    let mut server = env.spawn_within(&[]);
    server.says("port old, pa: waiting for the recorder of a former agent");
    thread::sleep(Duration::from_millis(300));
    assert!(!env.socket().exists());
    assert_eq!(env.files(), [hidden("s-es", "A")]);
    drop(locks);
    server.serves().unwrap();
    assert_eq!(env.files(), [name_of("s-es", "A", ".failed")]);
    assert!(matches!(
        server.connect().cmd(r#"{"cmd":"hello"}"#),
        Event::Hello { .. }
    ));
}

#[test]
fn a_recorder_that_does_not_end_refuses_the_new_agent() {
    let env = Env::new("");
    let _lock = hold(&env, "pa");
    let mut server = env.spawn_within(&[("SCOPE_TEST_LOCKS_MS", 500)]);
    let said = server.serves().unwrap_err();
    assert!(said.contains("port pa: the recorder of a former agent may still run"));
    assert!(!env.socket().exists());
}

/// Neither card is touched when one lock is held: all are taken before the first card is set.
#[test]
fn a_start_on_a_port_that_is_held_is_refused_before_a_card_is_set() {
    let env = Env::new("pa=idle;pb=idle");
    for port in ["pa", "pb"] {
        env.set_sys(port, "card", AUTO);
    }
    let (_server, mut c) = env.client();
    for held in ["pa", "pb"] {
        let lock = hold(&env, held);
        let msg = error_msg(c.cmd(&start_line(&["pa", "pb"])), "start");
        assert!(
            msg.starts_with(&format!("port {held}: a recorder may still run on it")),
            "{msg}"
        );
        // not by its end: a server that another test starts just then has a copy
        lock.unlock().unwrap();
    }
    for port in ["pa", "pb"] {
        assert!(env.card_log(port).iter().all(|l| !l.starts_with("set")));
    }
    assert_eq!(env.files(), [""; 0]);
    let capture = started(c.cmd(&start_line(&["pa", "pb"])));
    c.stop(&capture);
}

/// No traffic sender runs: its mark alone says that a port is not put back yet.
#[test]
fn a_start_on_a_port_that_traffic_is_sent_on_is_refused_before_a_card_is_set() {
    let env = Env::new("pa=idle;pb=idle");
    for port in ["pa", "pb"] {
        env.set_sys(port, "card", AUTO);
    }
    fs::create_dir(env.sender_run()).unwrap();
    let sender = RunFolder::new(env.sender_run());
    sender.mark("cap0").unwrap();
    let (_server, mut c) = env.client();
    for marked in ["pa", "pb"] {
        sender.mark(marked).unwrap();
        let msg = error_msg(c.cmd(&start_line(&["pa", "pb"])), "start");
        assert_eq!(
            msg,
            format!("traffic is being sent on port {marked}, or was and is not put back yet")
        );
        sender.unmark(marked).unwrap();
    }
    for port in ["pa", "pb"] {
        assert!(env.card_log(port).iter().all(|l| !l.starts_with("set")));
    }
    assert_eq!(env.files(), [""; 0]);
    let capture = started(c.cmd(&start_line(&["pa", "pb"])));
    c.stop(&capture);
}

/// The traffic sender looks at the locks of the ports through the group of the agent: at those of an
/// older agent, also of a port no longer configured, and at a new one. The agent's own lock is its own.
#[test]
fn the_group_may_read_the_locks_of_the_ports() {
    let env = Env::new("pa=idle");
    let mode = |name: &str| {
        let file = fs::metadata(env.home().join(name)).unwrap();
        file.permissions().mode() & 0o7777
    };
    let locks = ["pa", "old"].map(|port| format!("recorder-{port}.lock"));
    for lock in &locks {
        let path = env.home().join(lock);
        fs::write(&path, "").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    }
    let (_server, mut c) = env.client();
    assert_eq!(locks.map(|lock| mode(&lock)), [0o640; 2]);
    assert_eq!(mode("agent.lock"), 0o600);
    let capture = started(c.cmd(&start_line(&["cap0"])));
    assert_eq!(mode("recorder-cap0.lock"), 0o640);
    c.stop(&capture);
}

/// Ports `pa`, whose recorder no signal ends, and `pb` with cards that a capture sets, and a server
/// that waits only 300 ms for a recorder to end before it kills it.
fn outliving(pb: &str) -> (Env, Server) {
    let env = Env::new(&format!("pa=idle,stuck;pb=net:B,{pb}"));
    for port in ["pa", "pb"] {
        env.set_sys(port, "card", AUTO);
    }
    let server = env.serve_within(&[("SCOPE_TEST_KILL_MS", 300)]);
    (env, server)
}

/// What was to be done for the capture is not: its cards are set, its files have their names.
#[track_caller]
fn assert_left(env: &Env, files: &[String]) {
    assert_eq!([env.card("pa"), env.card("pb")], [fixed(100), fixed(100)]);
    assert_eq!(env.files(), files);
}

/// Ends the recorder of `pa`, and waits until all of the environment have ended.
fn let_go(env: &Env) {
    kill(env.holder("pa"));
    env.recorders_end();
}

/// A capture whose recorder on `pa` runs without its guard; gives its name and its files.
fn start_and_lose_the_guard(env: &Env, c: &mut Client) -> (String, Vec<String>) {
    let capture = started(c.cmd(&start_line(&["pa", "pb"])));
    let files = env.files();
    assert_eq!(files.len(), 2, "{files:?}");
    kill(env.process("pa", true));
    (capture, files)
}

/// A guard that was killed alone: its recorder gets the signals of the stop from the agent, SIGINT, by
/// which it ends its file with the totals, and SIGKILL when it goes on. The capture ends as any other,
/// but nobody saw how that recorder ended.
#[test]
fn a_recorder_without_its_guard_is_ended_by_the_stop() {
    for (mode, killed) in [("nopace", false), ("nopace,ignore_int", true)] {
        let env = Env::new(&format!("pa={mode};pb=idle,net:B"));
        env.set_sys("pa", "card", AUTO);
        let server = env.serve_within(&[("SCOPE_TEST_KILL_MS", 1000)]);
        let mut c = server.connect();
        let capture = started(c.cmd(&start_line(&["pa", "pb"])));
        c.frames_reach(&[("pa", 2240)]);
        kill(env.process("pa", true));
        let finished = c.stop(&capture);
        assert_eq!(env.recorders(), [], "{mode}");
        assert_eq!(finished.frames["pa"], Some(2240), "{mode}");
        assert_eq!(
            (finished.drops["pa"], finished.drops["pb"]),
            (None, Some(0))
        );
        let why = &finished.failed["pa"];
        assert!(why.contains("guard's signal: 9"), "{mode}: {why}");
        let recordings = finished.recordings;
        let name = &recordings[0].name;
        assert!(name.ends_with("-A.pcapng.failed"), "{mode}: {name}");
        assert_eq!(env.card("pa"), AUTO);
        assert_eq!(killed, !has_totals(&env, name), "{mode}");
    }
}

/// A guard that hangs: at the stop it is killed after all the waits, and its recorder with it. The
/// recording has every frame until then, the port has failed, and the card is put back.
#[test]
fn a_guard_that_hangs_is_killed_with_its_recorder() {
    let env = Env::new("cap0=nopace");
    env.set_sys("cap0", "card", AUTO);
    let server = env.serve_within(&[("SCOPE_TEST_KILL_MS", 300)]);
    let mut c = server.connect();
    let capture = started(c.cmd(&start_line(&["cap0"])));
    c.frames_reach(&[("cap0", 2240)]);
    signal(env.process("cap0", true), libc::SIGSTOP);
    let finished = c.stop(&capture);
    assert_eq!(env.recorders(), []);
    assert_eq!(
        (finished.frames["cap0"], finished.drops["cap0"]),
        (Some(2240), None)
    );
    let why = &finished.failed["cap0"];
    assert!(why.contains("guard's signal: 9"), "{why}");
    assert_eq!(env.card("cap0"), AUTO);
    let files = [
        name_of(&capture, "A", ".failed"),
        proto::note_name(&capture),
    ];
    assert_eq!(env.files(), files);
}

/// The name of a lock file says nothing about a recorder that holds it: taken from the folder, the
/// port still records and ends as any other.
#[test]
fn a_lock_file_that_is_removed_does_not_end_a_recording() {
    let env = Env::new("pa=speed:1,stop_ms:300,drops:2;pb=idle,net:B");
    let (_server, mut c) = env.client();
    let capture = started(c.cmd(&start_line(&["pa", "pb"])));
    fs::remove_file(env.home().join("recorder-pa.lock")).unwrap();
    let before = c.running().frames["pa"];
    until("more frames", || {
        (c.running().frames["pa"] > before.map(|n| n + 20)).then_some(())
    });
    assert_eq!(c.running().errors, [""; 0]);
    let finished = c.stop(&capture);
    assert_eq!(finished.failed, [].into());
    assert_eq!(
        (finished.drops["pa"], finished.drops["pb"]),
        (Some(2), Some(0))
    );
}

/// A file that cannot be read any more does not end the watch over its recorder: as long as that may run,
/// its card is not put back.
#[test]
fn a_reader_that_failed_still_waits_for_its_recorder() {
    let env = Env::new("pa=nopace,bad_block:5,stuck;pb=idle,net:B");
    for port in ["pa", "pb"] {
        env.set_sys(port, "card", AUTO);
    }
    let server = env.serve_within(&[("SCOPE_TEST_KILL_MS", 300)]);
    let mut c = server.connect();
    let (capture, files) = start_and_lose_the_guard(&env, &mut c);
    assert!(c.error().contains("cannot be read any more"));
    let waiting = c.stop(&capture);
    assert!(waiting.waits.is_some(), "{waiting:?}");
    assert_eq!((waiting.frames["pa"], waiting.drops["pa"]), (None, None));
    assert_left(&env, &files);
    let_go(&env);
    let last = c.status().1.remove(0);
    assert_eq!((last.waits, last.cards), (None, None));
    assert_eq!([env.card("pa"), env.card("pb")], [AUTO, AUTO]);
}

/// The exit status of `softes664-scope status` and what it prints.
fn status_command(env: &Env) -> (Option<i32>, String) {
    let host = format!("unix://{}", env.socket().display());
    let mut status = Command::new(env!("CARGO_BIN_EXE_softes664-scope"));
    status.args(["status", "--host", &host]);
    let out = status.output().unwrap();
    (out.status.code(), String::from_utf8(out.stdout).unwrap())
}

/// The stop says why there are no files yet; the next command after the end of the recorder makes up for
/// it.
#[test]
fn a_stop_leaves_everything_to_a_recorder_that_goes_on() {
    let (env, server) = outliving("idle");
    let mut c = server.connect();
    let (capture, files) = start_and_lose_the_guard(&env, &mut c);
    let waiting = c.stop(&capture);
    let waits = waiting.waits.as_deref().unwrap();
    for part in [
        "the recorder of port pa may still run",
        "not put back (pa, pb)",
    ] {
        assert!(waits.contains(part), "{part}: {waits}");
    }
    let nothing_yet = (
        &waiting.recordings[..],
        waiting.missing.len(),
        &waiting.cards,
    );
    assert_eq!(nothing_yet, (&[][..], 0, &None));
    // that of port pb has ended, and its numbers are known
    assert_eq!(
        (waiting.frames["pb"], waiting.drops["pb"]),
        (Some(0), Some(0))
    );
    assert_eq!(c.status(), (Vec::new(), vec![waiting.clone()]));
    assert_left(&env, &files);
    // nobody gets at the recordings
    let name = name_of(&capture, "A", "");
    let msg = error_msg(c.cmd(&fetch_line(&name)), "fetch");
    assert_eq!(msg, proto::no_such_file(&name));
    // neither port is recorded on, nor is the End System free, for `reserve` and for people
    let owed = "its cards are not put back yet, as the recorder of port pa may still run";
    let refused = format!("es-2: {owed}; try again when it has ended");
    for port in ["pa", "pb"] {
        let msg = error_msg(c.cmd(&start_line(&[port])), "start");
        assert_eq!(msg, refused, "{port}");
    }
    let reserve = reserve_line(&["es-2"], "u@h", "power-off");
    assert_eq!(error_msg(c.cmd(&reserve), "reserve"), refused);
    assert_eq!(status_command(&env), (Some(3), format!("es-2: {owed}\n")));
    assert_left(&env, &files);

    let_go(&env);
    // the rest of the result is said where it was missing
    env.set_sys("pb", "card.error", &libc::EIO.to_string());
    let last = c.status().1.remove(0);
    let kept = [
        name_of(&capture, "A", ".failed"),
        name_of(&capture, "B", ""),
    ];
    let named: Vec<&String> = last.recordings.iter().map(|f| &f.name).collect();
    assert_eq!(named, kept.iter().collect::<Vec<_>>());
    let cards = last.cards.as_deref().unwrap();
    let left = "port pb: its former setting is not back";
    assert!(cards.starts_with(left), "{cards}");
    let want = Finished {
        recordings: last.recordings.clone(),
        cards: last.cards.clone(),
        waits: None,
        ..waiting
    };
    assert_eq!(last, want, "what was known stays");
    assert_eq!(env.card("pa"), AUTO);
    let files = [&kept[..], &[proto::note_name(&capture)]].concat();
    assert_eq!(env.files(), files);
    fs::remove_file(env.dir.path().join("sys/class/net/pb/card.error")).unwrap();
    assert_eq!(status_command(&env), (Some(0), "free\n".to_owned()));
    let next = started(c.cmd(&start_line(&["pa", "pb"])));
    kill(env.holder("pa"));
    c.stop(&next);
}

/// Another capture of the End System would take the place of the result that is still owed: the start is
/// refused also on the channel that the capture had left free, and the client gets the whole result.
#[test]
fn a_start_on_a_free_channel_waits_for_a_recorder_that_goes_on() {
    let (env, server) = outliving("idle");
    let mut c = server.connect();
    let capture = started(c.cmd(&start_line(&["pa"])));
    kill(env.process("pa", true));
    assert!(c.stop(&capture).waits.is_some());
    let msg = error_msg(c.cmd(&start_line(&["pb"])), "start");
    let why = "es-2: its cards are not put back yet, as the recorder of port pa may still run";
    assert_eq!(msg, format!("{why}; try again when it has ended"));
    let_go(&env);
    let last = c.status().1.remove(0);
    assert_eq!((last.capture, last.waits), (capture, None));
    assert_eq!(last.recordings.len(), 1);
    let next = started(c.cmd(&start_line(&["pb"])));
    c.stop(&next);
}

/// A start that fails after the guard was lost leaves the same, made up for at the end of the agent.
#[test]
fn a_failed_start_leaves_everything_to_a_recorder_that_goes_on() {
    let (env, mut server) = outliving("setup_ms:10000");
    let mut c = server.connect();
    c.send(&start_line(&["pa", "pb"]));
    until("the recorder of pa", || {
        let log = server.log_now();
        log.iter()
            .any(|l| l.contains("port pa: records"))
            .then_some(())
    });
    kill(env.process("pa", true));
    // the recorder of the other port ends: the start has failed
    kill(env.process("pb", false));
    let msg = error_msg(c.ev(), "start");
    assert!(
        msg.starts_with("port pb: the recorder ended with signal 9")
            && msg.contains("the recorder of port pa may still run"),
        "{msg}"
    );
    // the recorder of the other port had made no file yet
    let files = env.files();
    assert_eq!(files.len(), 1, "{files:?}");
    assert_left(&env, &files);

    let_go(&env);
    assert_left(&env, &files);
    assert_eq!(server.terminate().code(), Some(0));
    assert_eq!([env.card("pa"), env.card("pb")], [AUTO, AUTO]);
    assert_eq!(env.files(), [""; 0]);
}

/// A recorder that still runs at the end of the agent keeps its card and its file, and the next
/// agent waits for it.
#[test]
fn the_end_of_the_agent_leaves_a_card_under_a_recorder() {
    let (env, mut server) = outliving("idle");
    let mut c = server.connect();
    let (_, files) = start_and_lose_the_guard(&env, &mut c);
    // not `terminate`, which kills what is left of the group
    server.signal(libc::SIGTERM);
    until("the end of the agent", || server.child.try_wait().unwrap());
    assert_left(&env, &files);
    let log = server.log_now();
    let said = "port pa: the recorder may still run; not put back: the cards of pa, pb";
    assert!(log.iter().any(|l| l.contains(said)), "{log:#?}");
    let mut next = env.spawn_within(&[]);
    next.says("port pa: waiting for the recorder of a former agent");
    kill(env.holder("pa"));
    next.serves().unwrap();
}

/// SIGKILL of the agent and another one at once: it serves only when the recorder of the first,
/// which takes a second to end, is gone.
#[test]
fn an_agent_started_again_at_once_has_no_second_recorder_on_the_port() {
    let env = Env::new("pa=idle,stop_ms:1000");
    let (mut server, mut c) = env.client();
    started(c.cmd(&start_line(&["pa"])));
    let first = env.process("pa", false);
    server.child.kill().unwrap();
    let next = env.serve();
    assert_eq!(env.recorders(), []);
    let mut c = next.connect();
    let capture = started(c.cmd(&start_line(&["pa"])));
    assert_ne!(env.process("pa", false), first);
    c.stop(&capture);
}
