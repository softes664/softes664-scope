// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The recorder's own file of each port, which every `capture` brings unchanged whatever else failed, the
//! lines for the record of a run, and the exit status.

use super::home::kill;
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

/// The file comes byte for byte, with the note, and nothing stays on the agent. The record of the run is
/// printed. `--recording` changes nothing.
#[test]
fn the_recording_is_fetched_with_the_note() {
    for args in [&[][..], &["--recording"], &["--recording", "--pcap"]] {
        let env = CaptureEnv::new();
        let server = env.serve(&teed(&env, "nopace"));
        let mut cmd = capture(&env, &env.unix());
        cmd.args(args);
        let mut job = Job::spawn(cmd);
        job.until("started");
        Client::connect(&env).recorded();
        job.ctrl_c();
        let r = job.end();
        assert_eq!(r.code, Some(0), "{args:?}: {}", r.stderr);
        let bytes = fs::read(env.path("out-A.pcapng")).unwrap();
        assert_eq!(bytes, fs::read(env.path("cap0.out")).unwrap(), "{args:?}");
        assert_eq!(fetched_frames(&env), 2240);
        let mut want = vec!["out-A.pcapng", "out.capture.json", "out.table.bin"];
        if args.contains(&"--pcap") {
            want.insert(0, "out-A.pcap");
        }
        assert_eq!(env.outputs(), want, "{args:?}");
        assert!(env.host_files().is_empty(), "{:?}", env.host_files());
        assert_eq!(record_of(&r.stdout), RECORD, "{args:?}");
        let config = Sha256::digest(fs::read(env.path("agent.toml")).unwrap());
        let mut line = "agent.toml sha256 ".to_owned();
        for b in config {
            write!(line, "{b:02x}").unwrap();
        }
        assert_eq!(r.stdout.lines().next(), Some(line.as_str()));
        let last = r.stdout.lines().last().unwrap();
        assert!(last.contains("out-A.pcapng: 2240 frames, "), "{last}");
        drop(server);
        env.assert_no_leftovers();
    }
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
    assert!(env.host_files().is_empty(), "{:?}", env.host_files());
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
        assert!(env.host_files().is_empty(), "{:?}", env.host_files());
    }
}

/// The agent is killed in the capture: status 1, and the capture is named. The next agent names its
/// recording, which opens with the table once it is copied by hand into the folder that `capture` made.
#[test]
fn the_recording_of_a_killed_agent_opens_in_the_folder_of_its_capture() {
    let env = CaptureEnv::new();
    let server = env.serve(FAST);
    let mut cmd = env.command();
    cmd.args(["capture", "--host", &env.unix(), "--end-system", "es-1"])
        .arg("--table")
        .arg(data().join("tx_100.table.bin"));
    let mut job = Job::spawn(cmd);
    job.until("started");
    let name = Client::connect(&env).recorded();
    kill(&env, "/scope agent --config ");
    let r = job.end();
    assert_eq!(r.code, Some(1), "{}", r.stderr);
    let last = r.stderr.lines().last().unwrap();
    assert!(last.contains(&name), "{last}");
    let folder = env.path("user/Documents/softes664-scope/captures");
    let folder = folder.join(&name);
    assert!(folder.join(format!("{name}.table.bin")).exists());

    let next = env.serve("");
    let failed = format!("{name}-A.pcapng.failed");
    assert_eq!(env.host_files(), [failed.as_str()]);
    let copy = folder.join(&failed);
    fs::copy(env.path("home/captures").join(&failed), &copy).unwrap();
    let info = env.command().args(["info", "--json"]).arg(&copy).output();
    let info: Value = serde_json::from_slice(&info.unwrap().stdout).unwrap();
    let channel = &info["channels"][0];
    assert_eq!(channel["frames"], 2240, "{info}");
    // only a table says it
    assert_eq!(channel["vls"][0]["bag_ns"], 8_000_000, "{info}");
    drop((server, next));
    env.assert_no_leftovers();
}

/// `text` as an answer of the scripted agent.
fn answer(text: &str) -> &'static str {
    Box::leak(format!("{text}\n").into_boxed_str())
}

/// The counts of a result and its recording `x-A.pcapng`.
const GOOD: &str =
    r#""frames":{"cap0":7},"drops":{"cap0":0},"recordings":[{"name":"x-A.pcapng","size":3}]"#;

/// `status` with the ended capture `x` whose further fields are `fields`.
fn ended(fields: &str) -> &'static str {
    answer(&format!(
        r#"{{"ev":"status","captures":[],"last":[{{"capture":"x","end_system":"es-1",{fields}}}],"reservations":[],"max_capture_mb":2000}}"#
    ))
}

/// The same output whether the result came as the answer to the own `stop` or from `status`: after a
/// good stop, one without a note, with a card that was not put back and with a port that failed. The
/// recording is fetched each time.
#[test]
fn the_output_is_the_same_by_either_way() {
    let card = "port cap0: its former setting is not back: no";
    let port = "the recorder stopped: no link";
    for (more, error, code) in [
        (String::new(), "", 0),
        (r#","missing":{"note":"disk"}"#.to_owned(), "", 0),
        (format!(r#","cards":"{card}""#), card, 1),
        (format!(r#","failed":{{"cap0":"{port}"}}"#), port, 1),
    ] {
        let fields = format!("{GOOD}{more}");
        let stop = format!(r#"{{"ev":"stopped","capture":"x","end_system":"es-1",{fields}}}"#);
        let own = [
            ("status", RUNNING),
            ("stop", answer(&stop)),
            ("status", ended(&fields)),
        ];
        let other = [("status", ended(&fields))];
        let said = [&own[..], &other].map(|answers| {
            let env = CaptureEnv::new();
            let agent = Scripted::serve(&env, answers);
            let r = Job::spawn(capture_recording(&env, &["--seconds", "0"])).end();
            assert_eq!(r.code, Some(code), "{error}: {}", r.stderr);
            assert_eq!(fetched_frames(&env), 3);
            let deleted = agent.cmds().iter().filter(|c| *c == "delete").count();
            assert_eq!(deleted, 2, "{error}");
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
/// taken from `files`, status 1. When there is none, the table stays here.
#[test]
fn the_recordings_of_an_unknown_outcome_are_found() {
    let since = answer(&format!(
        r#"{{"ev":"status","captures":[],"last":[{{"capture":"y","end_system":"es-1",{GOOD}}}],"reservations":[],"max_capture_mb":2000}}"#
    ));
    for there in [true, false] {
        let mut names = vec!["x-2-A.pcapng", "y-A.pcapng"];
        names.extend(there.then_some("x-A.pcapng.failed"));
        let files: Vec<Value> = names
            .iter()
            .map(|n| json!({"name": n, "size": 3}))
            .collect();
        let files = answer(&json!({"ev": "files", "files": files}).to_string());
        let (env, _, r) = scripted(&[("status", since), ("files", files)]);
        assert_eq!(r.code, Some(1), "{}", r.stderr);
        assert!(r.stderr.contains("how the capture ended is not known"));
        let no_file = "no recording of x is on the agent";
        assert_eq!(r.stderr.contains(no_file), !there, "{}", r.stderr);
        if there {
            let want = ["out-A.pcapng.failed", "out.capture.json", "out.table.bin"];
            assert_eq!(env.outputs(), want);
        } else {
            assert_eq!(env.outputs(), ["out.table.bin"]);
        }
    }
}

/// A second Ctrl-C while the recording is fetched: the partial file and the note go, every copy stays on
/// the agent.
#[test]
fn an_aborted_fetch_keeps_the_recording_on_the_agent() {
    let env = CaptureEnv::new();
    let answers = [
        ("status", RUNNING),
        ("stop", STOPPED),
        ("fetch", FILE),
        ("fetch", STALLED),
    ];
    let agent = Scripted::serve(&env, &answers);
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
    let last = r.stderr.lines().last().unwrap();
    let want = "aborted; the files of x stay on the agent";
    assert!(last.ends_with(want), "{last}");
    assert_eq!(env.outputs(), ["out.table.bin"]);
    assert!(!agent.cmds().contains(&"delete".to_owned()));
}
