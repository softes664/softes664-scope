// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The agent's capture: it belongs to the agent, not to the connection that started it.

use super::*;

/// The running capture and the last one that ended, of the one End System `es-1` that these
/// tests capture at a time.
fn status(c: &mut Client) -> (Option<proto::Running>, Option<proto::Finished>) {
    let (mut captures, mut last) = c.status();
    assert!(
        captures.len() <= 1 && last.len() <= 1,
        "{captures:?} {last:?}"
    );
    (captures.pop(), last.pop())
}

fn running(c: &mut Client) -> proto::Running {
    status(c).0.expect("a running capture")
}

fn start(c: &mut Client, ports: &[&str]) -> String {
    started_file(c.cmd(&start_line(ports)))
}

fn stopped(c: &mut Client, file: &str) -> proto::Stopped {
    match c.cmd(&stop_line(file)) {
        Event::Stopped(st) => st,
        ev => panic!("expected stopped, got {ev:?}"),
    }
}

/// The UTC second in a capture's file name.
fn stamp(file: &str) -> &str {
    &file[.."20261211T101500Z".len()]
}

/// The running capture once `port` has at least `n` frames.
fn frames_reach(c: &mut Client, port: &str, n: u64) -> proto::Running {
    until("the frames", || {
        Some(running(c)).filter(|run| run.frames[port] >= n)
    })
}

fn read_capture(env: &Env, file: &str) -> pcapng::Capture {
    pcapng::read(&fs::read(env.captures().join(file)).unwrap()).unwrap()
}

#[test]
fn a_capture_outlives_its_client_and_another_one_stops_it() {
    let env = Env::new("cap0=speed:1");
    let server = env.serve();
    let mut first = server.connect();
    let file = start(&mut first, &["cap0"]);
    let mut second = leave(&server, first);

    let before = running(&mut second);
    assert_eq!(
        (&before.file, &before.ports[..]),
        (&file, &["cap0".into()][..])
    );
    let after = until("a growing capture", || {
        let run = running(&mut second);
        let grown = run.frames["cap0"] > before.frames["cap0"]
            && run.elapsed_ms > before.elapsed_ms
            && run.bytes > before.bytes;
        grown.then_some(run)
    });
    assert_eq!(after.file, file);

    let st = stopped(&mut second, &file);
    assert_eq!(st.file, file);
    assert!(st.totals.frames["cap0"] >= after.frames["cap0"], "{st:?}");
    let cap = read_capture(&env, &file);
    assert_eq!(cap.stats.unwrap().frames, [st.totals.frames["cap0"]]);
}

/// A client may still ask by the name of a capture that another one has deleted.
#[test]
fn the_name_of_a_deleted_capture_is_not_given_again() {
    let env = Env::new("cap0=idle");
    let server = env.serve();
    let (mut mine, mut other) = (server.connect(), server.connect());
    until("two captures in one second", || {
        let old = start(&mut mine, &["cap0"]);
        stopped(&mut other, &old);
        let gone = other.cmd(&delete_line(&old));
        assert_eq!(gone, Event::Deleted { file: old.clone() });
        let new = start(&mut other, &["cap0"]);
        let same_second = stamp(&old) == stamp(&new);
        assert_ne!(old, new);

        let refused = error_msg(mine.cmd(&stop_line(&old)), "stop");
        assert_eq!(refused, format!("{old} is not a running capture"));
        for (cmd, line) in [("fetch", fetch_line(&old)), ("delete", delete_line(&old))] {
            let refused = error_msg(mine.cmd(&line), cmd);
            assert_eq!(refused, proto::no_such_file(&old));
        }
        assert_eq!(running(&mut mine).file, new);
        stopped(&mut other, &new);
        same_second.then_some(())
    });
}

#[test]
fn a_start_whose_client_has_gone_still_starts() {
    let env = Env::new("cap0=idle,setup_ms:300");
    let server = env.serve();
    let mut first = server.connect();
    status(&mut first);
    first.send(&start_line(&["cap0"]));
    drop(first);
    let mut second = server.connect();
    let run = until("the capture", || status(&mut second).0);
    stopped(&mut second, &run.file);
}

#[test]
fn status_keeps_the_result_of_the_last_capture() {
    let env = Env::new("cap0=idle,drops:3");
    let server = env.serve();
    let mut c = server.connect();
    assert_eq!(status(&mut c), (None, None));
    let file = start(&mut c, &["cap0"]);
    assert_eq!(status(&mut c).1, None);
    let st = stopped(&mut c, &file);
    assert_eq!(st.totals.drops["cap0"], Some(3));
    let last = proto::Finished {
        file,
        end_system: "es-1".into(),
        outcome: proto::Outcome::Done(st.totals),
    };
    let mut other = leave(&server, c);
    assert_eq!(status(&mut other), (None, Some(last.clone())));
    // The next capture does not hide it.
    let next = start(&mut other, &["cap0"]);
    let (capture, kept) = status(&mut other);
    assert_eq!((capture.unwrap().file, kept), (next, Some(last)));
}

#[test]
fn a_failed_port_is_in_the_status_and_the_other_goes_on() {
    let env = Env::new("pa=speed:1;pb=net:B,exit_after:100");
    let server = env.serve();
    let mut c = server.connect();
    let file = start(&mut c, &["pa", "pb"]);
    let failed = until("the failed port", || {
        Some(running(&mut c)).filter(|run| !run.errors.is_empty())
    });
    let run = frames_reach(&mut c, "pa", failed.frames["pa"] + 1);
    assert_eq!(run.errors, failed.errors);
    let [msg] = run.errors.as_slice() else {
        panic!("not one error: {run:?}");
    };
    assert!(msg.contains("port pb: the recorder stopped: "), "{msg}");
    let st = stopped(&mut c, &file);
    assert_eq!(
        (
            st.totals.frames["pa"] >= run.frames["pa"],
            st.totals.frames["pb"]
        ),
        (true, 100)
    );
    assert_eq!(
        (st.totals.drops["pa"], st.totals.drops["pb"]),
        (Some(0), None)
    );
}

/// SIGHUP comes when the terminal of an agent started by hand closes.
#[test]
fn a_signal_finishes_the_running_capture() {
    for sig in ENDING {
        let env = Env::new("cap0=speed:1,drops:4");
        let mut server = env.serve();
        let mut c = server.connect();
        let file = start(&mut c, &["cap0"]);
        let run = frames_reach(&mut c, "cap0", 1);
        server.signal(sig);
        assert_eq!(server.wait_exit(WAIT).code(), Some(0), "signal {sig}");
        assert!(!env.socket().exists());

        assert_eq!(env.files(), [file.as_str()]);
        let cap = read_capture(&env, &file);
        let stats = cap.stats.expect("a stats block");
        assert!(stats.frames[0] >= run.frames["cap0"], "{stats:?}");
        assert_eq!(stats.frames, [cap.channels[0].ranges.len() as u64]);
        assert_eq!(stats.drops, [4], "the recorder ended in order");
    }
}

/// The start is given up like a refused one, whether its recorder is still in its set-up or records
/// and the start waits for another port: an answer, no file, the cards put back.
#[test]
fn a_signal_during_a_start_gives_it_up() {
    for (fake, begun) in [
        ("pa=no_file;pb=no_file", false),
        ("pa=early_signal:10000;pb=setup_ms:10000", false),
        ("pa=speed:1;pb=setup_ms:10000", true),
    ] {
        let env = Env::new(fake);
        env.set_sys("pa", "card", AUTO);
        env.set_sys("pb", "card", AUTO);
        let mut server = env.serve();
        let mut c = server.connect();
        c.send(&start_line(&["pa", "pb"]));
        until("the recorders", || {
            let log = server.log_now();
            let pids = log.iter().filter(|l| l.contains("recorder pid")).count();
            let records = log.iter().any(|l| l.contains("port pa: records"));
            (pids == 2 && records == begun).then_some(())
        });
        assert_eq!(env.card("pa"), fixed(100));
        let t0 = Instant::now();
        assert_eq!(server.terminate().code(), Some(0), "{fake}");
        // none had to be killed
        assert!(t0.elapsed() < KILL, "{:?}", t0.elapsed());
        let msg = error_msg(c.ev(), "start");
        assert!(msg.contains("the agent is ending"), "{fake}: {msg}");
        assert!(env.files().is_empty(), "{fake}: {:?}", env.files());
        assert_eq!((env.card("pa"), env.card("pb")), (AUTO.into(), AUTO.into()));
        assert!(!env.socket().exists());
    }
}

/// A terminal that closes signals every process of the agent's group, so its guards and their
/// recorders too.
#[test]
fn a_sighup_to_the_whole_group_finishes_the_running_capture() {
    let env = Env::new("cap0=speed:1,drops:4");
    env.set_sys("cap0", "card", AUTO);
    let mut server = env.serve();
    let mut c = server.connect();
    let file = start(&mut c, &["cap0"]);
    let run = frames_reach(&mut c, "cap0", 1);
    server.group.signal(libc::SIGHUP);
    assert_eq!(server.wait_exit(WAIT).code(), Some(0));
    assert!(!env.socket().exists());
    let cap = env.capture(&file);
    let stats = cap.stats.expect("a stats block");
    assert!(stats.frames[0] >= run.frames["cap0"], "{stats:?}");
    assert_eq!(stats.frames, [cap.channels[0].ranges.len() as u64]);
    assert_eq!(stats.drops, [4], "the recorder ended in order");
    assert_eq!(env.card("cap0"), AUTO);
}

/// `nohup`: the agent and its capture go on when the terminal closes.
#[test]
fn an_inherited_ignore_of_sighup_is_kept() {
    let env = Env::new("pa=speed:1;pb=speed:1,net:B");
    let socket = env.socket();
    let mut cmd = env.server_command(&socket);
    start_with(&mut cmd, &[libc::SIGHUP], libc::SIG_IGN);
    let mut server = Server::spawn(cmd, &socket);
    server.serves().unwrap();
    let mut c = server.connect();
    let file = start(&mut c, &["pa", "pb"]);
    frames_reach(&mut c, "pa", 1);
    frames_reach(&mut c, "pb", 1);
    server.group.signal(libc::SIGHUP);
    // the whole recording, which lasts 5 s from the start
    c.frames_reach(&[("pa", 2240), ("pb", 2240)]);
    assert_eq!(running(&mut c).errors, [""; 0]);
    let st = stopped(&mut c, &file);
    assert_eq!(
        (st.totals.drops["pa"], st.totals.drops["pb"]),
        (Some(0), Some(0))
    );
    let cap = env.capture(&file);
    assert_eq!(cap.stats.expect("a stats block").frames, [2240, 2240]);
    assert!(cap.channels.iter().all(|ch| ch.ranges.len() == 2240));
    assert_eq!(server.terminate().code(), Some(0));
}

#[test]
fn a_second_start_of_the_end_system_is_refused_from_any_client() {
    let env = Env::new("cap0=idle");
    let server = env.serve();
    let (mut a, mut b) = (server.connect(), server.connect());
    let file = start(&mut a, &["cap0"]);
    for c in [&mut a, &mut b] {
        let msg = error_msg(c.cmd(&start_line(&["cap0"])), "start");
        assert!(
            msg.contains("es-1 is being captured") && msg.contains(&file),
            "{msg}"
        );
    }
    assert_eq!(running(&mut b).file, file);
    assert_eq!(env.shown_files(), [file]);
}

#[test]
fn only_the_running_file_cannot_be_fetched() {
    let env = Env::new("cap0=idle;pa=idle");
    let server = env.serve();
    let (mut a, mut b) = (server.connect(), server.connect());
    let finished = start(&mut a, &["cap0"]);
    stopped(&mut a, &finished);
    let current = start(&mut a, &["pa"]);
    for c in [&mut a, &mut b] {
        let msg = error_msg(c.cmd(&fetch_line(&current)), "fetch");
        assert_eq!(msg, format!("{current} is the running capture's file"));

        let Event::Data { size } = c.cmd(&fetch_line(&finished)) else {
            panic!("no data")
        };
        let bytes = c.payload(size).unwrap();
        assert_eq!(bytes, fs::read(env.captures().join(&finished)).unwrap());
        let sha256 = sha256_hex(&bytes);
        assert_eq!(c.ev(), Event::Done { sha256 });
    }
    assert_eq!(running(&mut b).file, current);
}

#[test]
fn a_late_stop_does_not_end_the_capture_of_another_client() {
    let env = Env::new("pa=idle;cap0=speed:1");
    let server = env.serve();
    let (mut a, mut b) = (server.connect(), server.connect());
    let first = start(&mut a, &["pa"]);
    stopped(&mut b, &first);
    let second = start(&mut b, &["cap0"]);
    assert_ne!(first, second);

    let msg = error_msg(a.cmd(&stop_line(&first)), "stop");
    assert_eq!(msg, format!("{first} is not a running capture"));
    let before = running(&mut b);
    assert_eq!(before.file, second);
    frames_reach(&mut b, "cap0", before.frames["cap0"] + 1);
    stopped(&mut b, &second);
}
