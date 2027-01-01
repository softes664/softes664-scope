// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! A capture that the agent stops at its maximum size, that of `--max-size` or that of the capture
//! machine: its files are fetched, and the status tells which of the two it was.

use super::*;

/// What `capture` says of the end, after the name of the capture.
const REACHED: &str = " reached the size limit set for it, 1 MB: the agent stopped it";

/// `capture` with `args` until the agent stops it at 1 MB; its files are here, and nothing is left on the
/// agent.
#[track_caller]
fn ends_by_itself(env: &CaptureEnv, args: &[&str]) -> Ended {
    let _server = env.serve("cap0=loop");
    let mut cmd = capture(env, &env.unix());
    cmd.args(args);
    let r = Job::spawn(cmd).end();
    assert!(r.stderr.contains(REACHED), "{}", r.stderr);
    assert!(!r.stderr.contains("was stopped elsewhere"), "{}", r.stderr);
    assert!(fetched_frames(env) > 0);
    let recording = fs::metadata(env.path("out-A.pcapng")).unwrap();
    assert!(recording.len() >= 1_000_000, "{recording:?}");
    let note = fs::read(env.path("out.capture.json")).unwrap();
    let note: Value = serde_json::from_slice(&note).unwrap();
    assert_eq!(note["reached_max_mb"], 1, "{note}");
    assert!(env.host_files().is_empty(), "{:?}", env.host_files());
    let status = Client::connect(env).cmd(r#"{"cmd":"status"}"#);
    assert_eq!(status["reservations"], json!([]), "{status}");
    r
}

#[test]
fn a_capture_that_reaches_the_size_asked_for_is_a_good_one() {
    let env = CaptureEnv::new();
    let r = ends_by_itself(&env, &["--max-size", "1"]);
    assert_eq!(r.code, Some(0), "{}", r.stderr);
}

/// Nobody asked for this end, so a script must not take the capture for the one it wanted.
#[test]
fn a_capture_that_the_machines_maximum_ended_has_status_1() {
    let env = CaptureEnv::new();
    let path = env.path("agent.toml");
    let config = fs::read_to_string(&path).unwrap();
    fs::write(&path, format!("max_capture_mb = 1\n{config}")).unwrap();
    let r = ends_by_itself(&env, &[]);
    assert_eq!(r.code, Some(1), "{}", r.stderr);
    let last = r.stderr.lines().last().unwrap();
    let why = "the size limit set by the capture machine, 1 MB, ended the capture (--max-size gives another)";
    assert_eq!(last, format!("softes664-scope capture: {why}"));
}

/// The stop came too late, and a recorder still ran: the result is read twice, and the line comes once.
#[test]
fn the_maximum_size_is_said_once() {
    let refused = "{\"ev\":\"error\",\"cmd\":\"stop\",\"msg\":\"no capture runs\"}\n";
    let waits = "{\"ev\":\"status\",\"captures\":[],\"last\":[{\"capture\":\"x\",\
                 \"end_system\":\"es-1\",\"frames\":{\"cap0\":3},\"drops\":{\"cap0\":null},\
                 \"recordings\":[],\"waits\":\"a recorder may still run\",\
                 \"reached_max_mb\":1}],\"reservations\":[],\"max_capture_mb\":2000}\n";
    let settled = "{\"ev\":\"status\",\"captures\":[],\"last\":[{\"capture\":\"x\",\
                   \"end_system\":\"es-1\",\"frames\":{\"cap0\":3},\"drops\":{\"cap0\":0},\
                   \"recordings\":[{\"name\":\"x-A.pcapng\",\"size\":3}],\
                   \"reached_max_mb\":1}],\"reservations\":[],\"max_capture_mb\":2000}\n";
    let (env, cmds, r) = scripted(&[
        ("status", RUNNING),
        ("stop", refused),
        ("status", waits),
        ("status", settled),
    ]);
    let asked = cmds.iter().filter(|cmd| *cmd == "status").count();
    assert_eq!(asked, 3, "{cmds:?}");
    let line = format!("x{REACHED}");
    let said = r.stderr.lines().filter(|l| *l == line).count();
    assert_eq!(said, 1, "{}", r.stderr);
    assert_eq!(fetched_frames(&env), 3);
}
