// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! `capture` holds its End System from before the start until the capture has ended, unless it runs
//! in the reservation of `SCOPE_RESERVATION`.

use super::*;

/// The refusal of what another client asks of `es-1` while `tester` captures it.
const REFUSED: &str = "es-1 is reserved by tester@";

/// What a `capture` that lost its connection says of the capture it had started.
const ENDS_SOON: &str =
    "; the agent ends the capture x.scope.pcapng within about a minute and keeps the file";

/// [`capture`] of `tester` at the socket of `env`.
fn testers(env: &CaptureEnv) -> std::process::Command {
    let mut cmd = capture(env, &env.unix());
    cmd.env("USER", "tester");
    cmd
}

/// `reserve` of `es-1` by `other`.
fn reserve(other: &mut Client) -> Value {
    other.cmd(r#"{"cmd":"reserve","end_systems":["es-1"],"who":"other","why":"next"}"#)
}

#[test]
fn nobody_else_stops_or_captures_its_end_system() {
    let env = CaptureEnv::new();
    let server = env.serve(FAST);
    let mut job = Job::spawn(testers(&env));
    job.until("started");
    let mut other = Client::connect(&env);
    let file = other.recorded();
    for line in [
        &format!(r#"{{"cmd":"stop","file":"{file}"}}"#),
        r#"{"cmd":"start","ports":["cap0"],"speed_mbps":100}"#,
    ] {
        let refused = other.cmd(line);
        assert_eq!(refused["ev"], "error", "{line}: {refused}");
        let msg = refused["msg"].as_str().unwrap();
        assert!(
            msg.starts_with(REFUSED) && msg.ends_with(": a capture"),
            "{line}: {msg}"
        );
    }

    // Another `capture` says who holds it, and starts and writes nothing.
    let mut second = env.command();
    second
        .args(["capture", "--host", &env.unix(), "--speed", "100", "-o"])
        .arg(env.path("second.scope.pcapng"));
    let r = Job::spawn(second).end();
    assert_eq!(r.code, Some(1), "{}", r.stderr);
    let last = r.stderr.lines().last().unwrap();
    assert!(
        last.contains(REFUSED) && last.ends_with(": a capture"),
        "{}",
        r.stderr
    );
    assert!(!r.stderr.contains("started"), "{}", r.stderr);
    assert!(!env.path("second.scope.pcapng").exists());

    assert_eq!(other.running()["file"], file.as_str());
    job.ctrl_c();
    let r = job.end();
    assert_eq!(r.code, Some(0), "{}", r.stderr);
    assert_eq!(fetched_frames(&env), 2240);
    assert!(env.host_files().is_empty(), "{:?}", env.host_files());
    drop(server);
    env.assert_no_leftovers();
}

#[test]
fn the_end_system_is_free_before_the_fetch() {
    let env = CaptureEnv::new();
    let _server = env.serve(FAST);
    let mut job = Job::spawn(testers(&env));
    job.until("started");
    let mut other = Client::connect(&env);
    other.recorded();
    let refused = reserve(&mut other);
    assert_eq!(refused["ev"], "error", "{refused}");
    job.ctrl_c();
    job.until("fetching");
    let reserved = reserve(&mut other);
    assert_eq!(reserved["ev"], "reserved", "{reserved}");
    let r = job.end();
    assert_eq!(r.code, Some(0), "{}", r.stderr);
    assert_eq!(fetched_frames(&env), 2240);
    assert!(env.host_files().is_empty(), "{:?}", env.host_files());

    let (_, cmds, r) = scripted(&[
        ("status", RUNNING),
        ("stop", STOPPED),
        ("fetch", ABC),
        ("delete", DELETED),
    ]);
    assert_eq!(r.code, Some(0), "{}", r.stderr);
    let want = [
        "hello", "list", "reserve", "start", "status", "stop", "release", "fetch", "delete",
    ];
    assert_eq!(cmds, want);
}

/// A capture that this one does not end, as somebody released its reservation by the id: the file
/// is fetched, and the capture that another client has started since is left alone.
#[test]
fn a_capture_whose_reservation_was_released_is_fetched() {
    let env = CaptureEnv::new();
    let server = env.serve(FAST);
    let mut job = Job::spawn(testers(&env));
    job.until("started");
    let mut other = Client::connect(&env);
    other.recorded();
    other.release();
    let started = other.cmd(r#"{"cmd":"start","ports":["cap0"],"speed_mbps":100}"#);
    assert_eq!(started["ev"], "started", "{started}");

    let r = job.end();
    assert_eq!(r.code, Some(0), "{}", r.stderr);
    assert!(
        r.stderr
            .contains("was stopped elsewhere (its reservation has ended"),
        "{}",
        r.stderr
    );
    // That there is nothing left to release is no news.
    assert!(!r.stderr.contains("not held"), "{}", r.stderr);
    assert!(r.stdout.contains("2240 frames"), "{}", r.stdout);
    assert_eq!(fetched_frames(&env), 2240);
    let running = other.running();
    assert_eq!(running["file"], started["file"], "{running}");
    let mut left = env.host_files();
    // the recorder's file of the running capture
    left.retain(|f| !f.starts_with('.'));
    assert_eq!(left, [started["file"].as_str().unwrap()]);
    drop(server);
    env.assert_no_leftovers();
}

#[test]
fn a_refused_reservation_starts_nothing() {
    for answer in [
        "{\"ev\":\"error\",\"cmd\":\"reserve\",\
          \"msg\":\"es-1 is reserved by alice@laptop: board test\"}\n",
        "{\"ev\":\"error\",\"cmd\":\"reserve\",\
          \"msg\":\"End System es-1 is being captured (y.scope.pcapng); stop it first\"}\n",
    ] {
        let (_, cmds, r) = scripted(&[("reserve", answer)]);
        assert_eq!(r.code, Some(1), "{}", r.stderr);
        let answer: Value = serde_json::from_str(answer).unwrap();
        assert!(
            r.stderr.contains(answer["msg"].as_str().unwrap()),
            "{}",
            r.stderr
        );
        assert_eq!(cmds, ["hello", "list", "reserve"]);
    }
}

#[test]
fn a_refused_start_leaves_the_end_system_free() {
    let env = CaptureEnv::new();
    let _server = env.serve("cap0=refuse:busy");
    let r = Job::spawn(testers(&env)).end();
    assert_eq!(r.code, Some(1), "{}", r.stderr);
    assert!(r.stderr.contains("agent refused `start`: "), "{}", r.stderr);
    let reserved = reserve(&mut Client::connect(&env));
    assert_eq!(reserved["ev"], "reserved", "{reserved}");
    assert!(env.host_files().is_empty(), "{:?}", env.host_files());

    let (_, cmds, r) = scripted(&[("start", REFUSED_START)]);
    assert_eq!(r.code, Some(1), "{}", r.stderr);
    assert_eq!(cmds, ["hello", "list", "reserve", "start", "release"]);
    let last = r.stderr.lines().last().unwrap();
    assert_eq!(last, "softes664-scope capture: agent refused `start`: no");
}

#[test]
fn a_killed_capture_leaves_its_file_and_a_free_end_system() {
    let env = CaptureEnv::new();
    let server = env.serve(FAST);
    let mut job = Job::spawn(testers(&env));
    job.until("started");
    let mut other = Client::connect(&env);
    let file = other.recorded();
    job.signal(libc::SIGKILL);
    let deadline = Instant::now() + WAIT;
    loop {
        let status = other.cmd(r#"{"cmd":"status"}"#);
        if status["reservations"] == json!([]) && status["captures"] == json!([]) {
            assert_eq!(status["last"][0]["file"], file.as_str(), "{status}");
            break;
        }
        assert!(Instant::now() < deadline, "{status}");
        thread::sleep(Duration::from_millis(20));
    }
    // The file is whole: it has its `stats`.
    let kept = env.path("home/captures").join(&file);
    let kept = scope_file::pcapng::read(&fs::read(kept).unwrap()).unwrap();
    assert_eq!(kept.stats.expect("finished stats").drops, [0]);
    drop((job, server));
    env.assert_no_leftovers();
}

#[test]
fn inside_a_reservation_it_takes_and_releases_nothing() {
    let (_, cmds, r) = scripted_in(
        "b-7",
        &[
            ("status", RUNNING),
            ("stop", STOPPED),
            ("fetch", ABC),
            ("delete", DELETED),
        ],
    );
    assert_eq!(r.code, Some(0), "{}", r.stderr);
    let want = [
        "hello", "list", "start", "status", "stop", "fetch", "delete",
    ];
    assert_eq!(cmds, want);

    let (_, cmds, r) = scripted_in("b-7", &[("start", REFUSED_START)]);
    assert_eq!(r.code, Some(1), "{}", r.stderr);
    assert_eq!(cmds, ["hello", "list", "start"]);
}

/// The last line of a `capture` whose connection ends at `cmd`, in the reservation `id`.
#[track_caller]
fn lost_at(cmd: &'static str, id: &str) -> String {
    let (_, cmds, r) = scripted_in(id, &[(cmd, CLOSE)]);
    assert_eq!(r.code, Some(1), "{}", r.stderr);
    assert_eq!(cmds.last().unwrap(), cmd);
    assert!(r.stderr.contains("connection closed"), "{}", r.stderr);
    r.stderr.lines().last().unwrap().to_owned()
}

#[test]
fn a_lost_connection_says_what_becomes_of_the_capture() {
    let own = lost_at("status", "");
    assert!(own.ends_with(ENDS_SOON), "{own}");
    let inside = lost_at("status", "b-7");
    let want = "; the capture x.scope.pcapng lasts as long as the reservation b-7, and the agent \
                keeps the file (`softes664-scope status` shows both while they last)";
    assert!(inside.ends_with(want), "{inside}");
}

#[test]
fn a_connection_lost_at_the_stop_or_the_release_fetches_nothing() {
    let last = |answers: &[(&'static str, &'static str)]| {
        let (_, cmds, r) = scripted(&[&[("status", RUNNING)], answers].concat());
        assert_eq!(r.code, Some(1), "{}", r.stderr);
        assert_eq!(cmds.last().unwrap(), answers.last().unwrap().0);
        assert!(!r.stderr.contains("fetching"), "{}", r.stderr);
        r.stderr.lines().last().unwrap().to_owned()
    };
    let stop = last(&[("stop", CLOSE)]);
    assert!(stop.ends_with(ENDS_SOON), "{stop}");
    // The capture has ended, and its file is whole.
    for answer in [CLOSE, STARTED] {
        let release = last(&[("stop", STOPPED), ("release", answer)]);
        let want = "; x.scope.pcapng stays on the agent";
        assert!(release.ends_with(want), "{release}");
    }
}

/// The agent carries out a `start` that it has read, also when its answer does not arrive.
#[test]
fn a_start_without_an_answer_may_have_started_a_capture() {
    let own = lost_at("start", "");
    let want =
        "; if a capture has started, the agent ends it within about a minute and keeps the file";
    assert!(own.ends_with(want), "{own}");
    let inside = lost_at("start", "b-7");
    let want = "; if a capture has started, it lasts as long as the reservation b-7, and the \
                agent keeps the file (`softes664-scope status` shows both while they last)";
    assert!(inside.ends_with(want), "{inside}");
}
