// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! `capture --recording`: the recorder's own file of each port, fetched unchanged beside the capture
//! file whatever else failed, the lines for the record of a run, and the exit status.

use sha2::{Digest, Sha256};

use super::pcap::teed;
use super::put_back::capture_failing_put_back;
use super::*;

/// [`capture`] with `--recording` and `args`.
fn capture_recording(env: &CaptureEnv, args: &[&str]) -> std::process::Command {
    let mut cmd = capture(env, &env.unix());
    cmd.arg("--recording").args(args);
    cmd
}

/// The lines of `stdout` for the record of a run, their times and the sha256 cut off.
fn record_of(stdout: &str) -> Vec<String> {
    let lines = stdout.lines().filter(|l| !l.starts_with("wrote "));
    let cut = lines.map(|l| l.rsplit_once(' ').unwrap().0.to_owned());
    cut.collect()
}

/// What [`record_of`] gives for a capture of `cap0`.
const RECORD: [&str; 5] = [
    "agent.toml sha256",
    "cards set",
    "port cap0: recorder started",
    "port cap0: recorder ended",
    "cards put back",
];

/// The file goes beside OUT byte for byte, also together with the pcap, and nothing stays on the
/// agent. The record of the run is printed; without `--recording` there is neither.
#[test]
fn the_recording_is_fetched_beside_the_output() {
    for args in [&[][..], &["--pcap"]] {
        let env = CaptureEnv::new();
        let server = env.serve(&teed(&env, "nopace"));
        let mut job = Job::spawn(capture_recording(&env, args));
        job.until("started");
        Client::connect(&env).recorded();
        job.ctrl_c();
        let r = job.end();
        assert_eq!(r.code, Some(0), "{args:?}: {}", r.stderr);
        let bytes = fs::read(env.path("out-A.pcapng")).unwrap();
        assert_eq!(bytes, fs::read(env.path("cap0.out")).unwrap(), "{args:?}");
        assert_eq!(fetched_frames(&env), 2240);
        assert_eq!(env.path("out-A.pcap").exists(), !args.is_empty());
        assert_eq!(env.host_files(), [""; 0], "{args:?}");
        assert_eq!(record_of(&r.stdout), RECORD, "{args:?}");
        let config = Sha256::digest(fs::read(env.path("agent.toml")).unwrap());
        let mut line = "agent.toml sha256 ".to_owned();
        for b in config {
            write!(line, "{b:02x}").unwrap();
        }
        assert_eq!(r.stdout.lines().next(), Some(line.as_str()));
        drop(server);
        env.assert_no_leftovers();
    }
    let env = CaptureEnv::new();
    let _server = env.serve("cap0=idle");
    let mut cmd = capture(&env, &env.unix());
    cmd.args(["--seconds", "0"]);
    let r = Job::spawn(cmd).end();
    assert_eq!(r.code, Some(0), "{}", r.stderr);
    assert_eq!(record_of(&r.stdout), [""; 0]);
    assert!(!env.path("out-A.pcapng").exists());
}

/// A file with a name that a recording may get, or its `.part`: refused before the start.
#[test]
fn an_existing_recording_is_refused_before_the_capture_starts() {
    for taken in [
        "out-A.pcapng",
        "out-A.pcapng.failed",
        "out-A.pcapng.part",
        "out-A.pcapng.failed.part",
    ] {
        let env = CaptureEnv::new();
        let _server = env.serve("cap0=idle");
        fs::write(env.path(taken), b"keep").unwrap();
        let r = Job::spawn(capture_recording(&env, &["--seconds", "0"])).end();
        assert_eq!(r.code, Some(1), "{taken}: {}", r.stderr);
        let said = format!("{}: exists", env.path(taken).display());
        assert!(r.stderr.contains(&said), "{taken}: {}", r.stderr);
        assert!(!r.stderr.contains("started"), "{taken}: {}", r.stderr);
        assert_eq!(fs::read(env.path(taken)).unwrap(), b"keep");
    }
}

/// The recorder gave up: its file is fetched under the name that says so, status 1.
#[test]
fn an_aborted_recording_is_fetched_with_status_1() {
    let env = CaptureEnv::new();
    let _server = env.serve(&teed(&env, "idle,no_carrier"));
    let r = Job::spawn(capture_recording(&env, &["--seconds", "0"])).end();
    assert_eq!(r.code, Some(1), "{}", r.stderr);
    assert!(r.stderr.contains("port cap0 failed: "), "{}", r.stderr);
    let bytes = fs::read(env.path("out-A.pcapng.failed")).unwrap();
    assert_eq!(bytes, fs::read(env.path("cap0.out")).unwrap());
    assert!(!env.path("out-A.pcapng").exists());
    assert!(env.path("out.scope.pcapng").exists());
    assert_eq!(env.host_files(), [""; 0]);
}

/// A card that was not put back: every file is fetched, status 1, and the step is left out. The same
/// whoever ended the capture.
#[test]
fn a_card_not_put_back_still_fetches_the_recording() {
    for by_other in [false, true] {
        let env = CaptureEnv::new();
        let _server = env.serve(&teed(&env, "nopace"));
        let r = capture_failing_put_back(&env, &["--recording"], by_other);
        assert_eq!(r.code, Some(1), "{}", r.stderr);
        assert!(r.stderr.contains("not every card was put back"));
        let bytes = fs::read(env.path("out-A.pcapng")).unwrap();
        assert_eq!(bytes, fs::read(env.path("cap0.out")).unwrap());
        assert_eq!(fetched_frames(&env), 2240);
        assert_eq!(record_of(&r.stdout), RECORD[..4], "by other: {by_other}");
        assert_eq!(env.host_files(), [""; 0]);
    }
}

/// `text` as an answer of the scripted agent.
fn answer(text: &str) -> &'static str {
    Box::leak(format!("{text}\n").into_boxed_str())
}

/// The fields of a result with the recording `x-A.pcapng`.
const WITH: &str = r#""recording":[{"name":"x-A.pcapng","size":3}],"agent_toml_sha256":"ab","steps":{"cards_set":"T1","started":{"cap0":"T2"},"ended":{"cap0":"T3"}}"#;
const TOTALS: &str = r#""frames":{"cap0":7},"drops":{"cap0":0},"size":3"#;

/// `status` with the ended capture `x` whose further fields are `fields`.
fn ended(fields: &str) -> &'static str {
    answer(&format!(
        r#"{{"ev":"status","captures":[],"last":[{{"file":"x.scope.pcapng","end_system":"es-1",{fields}}}],"reservations":[]}}"#
    ))
}

/// The same output whether the result came as the answer to the own `stop` or from `status`: after a
/// good stop, a capture file that failed, a card that was not put back, and both. The recording is
/// fetched each time.
#[test]
fn the_output_is_the_same_by_either_way() {
    let card = "port cap0: its former setting is not back: no";
    let file = "finishing x.scope.pcapng: disk; it is now x.scope.pcapng.failed";
    let both = format!("{file}; {card}");
    for (error, kept, code) in [
        ("", true, 0),
        (file, false, 1),
        (card, true, 1),
        (&both, false, 1),
    ] {
        let fields = match (error, kept) {
            ("", _) => format!("{TOTALS},{WITH}"),
            (e, true) => format!(r#""error":"{e}","kept":{{{TOTALS},{WITH}}}"#),
            (e, false) => format!(r#""error":"{e}",{WITH}"#),
        };
        let stop = if error.is_empty() {
            format!(r#"{{"ev":"stopped","file":"x.scope.pcapng",{fields}}}"#)
        } else {
            format!(r#"{{"ev":"error","cmd":"stop","msg":"{error}"}}"#)
        };
        let own = [
            ("status", RUNNING),
            ("stop", answer(&stop)),
            ("status", ended(&fields)),
        ];
        let other = [("status", ended(&fields))];
        let said = [&own[..], &other].map(|answers| {
            let env = CaptureEnv::new();
            let rest = [("fetch", ABC), ("delete", DELETED)];
            let agent = Scripted::serve(&env, &[answers, &rest].concat());
            let r = Job::spawn(capture_recording(&env, &["--seconds", "0"])).end();
            assert_eq!(r.code, Some(code), "{error}: {}", r.stderr);
            assert_eq!(fs::read(env.path("out-A.pcapng")).unwrap(), b"abc");
            assert_eq!(env.path("out.scope.pcapng").exists(), kept, "{error}");
            let deleted = agent.cmds().iter().filter(|c| *c == "delete").count();
            assert_eq!(deleted, if kept { 2 } else { 1 }, "{error}");
            assert!(r.stderr.contains(error), "{error}: {}", r.stderr);
            let own_words = ["stopping", "was stopped elsewhere"];
            let mut lines: Vec<String> = r.stderr.lines().map(str::to_owned).collect();
            lines.retain(|l| !own_words.iter().any(|w| l.contains(w)));
            let folder = env.path("").display().to_string();
            format!("{}\n{}", lines.join("\n"), r.stdout).replace(&folder, "")
        });
        assert_eq!(said[0], said[1], "{error}");
    }
}

/// Another capture has ended since, so nobody knows how this one did: the recordings of its stem are
/// taken from `files`, status 1.
#[test]
fn the_recordings_of_an_unknown_outcome_are_found() {
    let since = answer(&format!(
        r#"{{"ev":"status","captures":[],"last":[{{"file":"y.scope.pcapng","end_system":"es-1",{TOTALS}}}],"reservations":[]}}"#
    ));
    for (there, found) in [(true, "out-A.pcapng.failed"), (false, "")] {
        let mut names = vec!["x.scope.pcapng", "x-2-A.pcapng", "y-A.pcapng"];
        names.extend(there.then_some("x-A.pcapng.failed"));
        let files: Vec<Value> = names
            .iter()
            .map(|n| json!({"name": n, "size": 3}))
            .collect();
        let files = answer(&json!({"ev": "files", "files": files}).to_string());
        let env = CaptureEnv::new();
        let _agent = Scripted::serve(
            &env,
            &[
                ("status", since),
                ("files", files),
                ("fetch", ABC),
                ("delete", DELETED),
            ],
        );
        let r = Job::spawn(capture_recording(&env, &["--seconds", "0"])).end();
        assert_eq!(r.code, Some(1), "{}", r.stderr);
        assert!(r.stderr.contains("how the capture ended is not known"));
        let no_file = "no recording of channel A is on the agent";
        assert_eq!(r.stderr.contains(no_file), !there, "{}", r.stderr);
        assert!(env.path("out.scope.pcapng").exists(), "{}", r.stderr);
        if there {
            assert_eq!(fs::read(env.path(found)).unwrap(), b"abc");
        }
    }
}

/// A second Ctrl-C while the recording is fetched: the partial file goes, every copy stays on the
/// agent.
#[test]
fn an_aborted_fetch_keeps_the_recording_on_the_agent() {
    let env = CaptureEnv::new();
    let stopped = answer(&format!(
        r#"{{"ev":"stopped","file":"x.scope.pcapng",{TOTALS},{WITH}}}"#
    ));
    let agent = Scripted::serve(
        &env,
        &[
            ("status", RUNNING),
            ("stop", stopped),
            ("fetch", ABC),
            // 10 of 100000 bytes, then nothing more.
            ("fetch", "{\"ev\":\"data\",\"size\":100000}\n0123456789"),
        ],
    );
    let mut cmd = capture_recording(&env, &[]);
    start_with(&mut cmd, &ENDING, libc::SIG_DFL);
    let mut job = Job::spawn(cmd);
    job.until("started");
    job.ctrl_c();
    let part = env.path("out-A.pcapng.part");
    let deadline = Instant::now() + WAIT;
    while fs::metadata(&part).map_or(0, |m| m.len()) < 10 {
        assert!(Instant::now() < deadline, "no payload of the recording");
        thread::sleep(Duration::from_millis(10));
    }
    job.ctrl_c();
    let r = job.end();
    assert_eq!(r.code, Some(1), "{}", r.stderr);
    assert!(
        r.stderr.contains("aborted") && r.stderr.contains("stay on the agent"),
        "{}",
        r.stderr
    );
    assert!(!part.exists() && !env.path("out-A.pcapng").exists());
    assert!(!agent.cmds().contains(&"delete".to_owned()));
}
