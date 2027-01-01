// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! `capture --speed`: a capture without a configuration table, at the speed given.

use super::*;

/// `capture --seconds 1 --speed SPEED` of `es-1` into `out.scope.pcapng`, with the card of `cap0`
/// negotiating its speed before; its output.
fn capture_at(env: &CaptureEnv, speed: &str) -> Ended {
    fs::write(env.cap0("card"), AUTO).unwrap();
    let mut cmd = env.command();
    cmd.args(["capture", "--host", &env.unix(), "--seconds", "1"])
        .args(["--speed", speed, "-o"])
        .arg(env.path("out.scope.pcapng"));
    Job::spawn(cmd).end()
}

#[test]
fn a_capture_at_a_given_speed_has_no_table() {
    let env = CaptureEnv::new();
    let _server = env.serve(FAST);
    let r = capture_at(&env, "100");
    assert_eq!(r.code, Some(0), "{}", r.stderr);
    assert!(fetched_frames(&env) > 0);
    let source = fetched(&env);
    assert_eq!((source.table_bytes, source.table_file), (None, None));
    assert_eq!(source.meta.speed_mbps, Some(100));
    let set = format!("set {}", fixed(100));
    assert_eq!(env.card_log()[..3], ["supported", "current", &set]);
    assert_eq!(env.card(), AUTO);
    assert!(env.host_files().is_empty(), "{:?}", env.host_files());
}

/// At a speed the board does not use there is no link: the capture ends well without a frame, its
/// files are fetched (the pcap is its header alone) and the card is put back.
#[test]
fn a_capture_without_a_link_ends_well_and_empty() {
    let env = CaptureEnv::new();
    let _server = env.serve("cap0=idle");
    fs::write(env.cap0("card"), AUTO).unwrap();
    let mut cmd = env.command();
    cmd.args(["capture", "--host", &env.unix(), "--seconds", "1"])
        .args(["--speed", "10", "--pcap", "-o"])
        .arg(env.path("out.scope.pcapng"));
    let r = Job::spawn(cmd).end();
    assert_eq!(r.code, Some(0), "{}", r.stderr);
    assert_eq!(fetched_frames(&env), 0);
    assert_eq!(fetched(&env).meta.speed_mbps, Some(10));
    assert_eq!(fs::read(env.path("out-A.pcap")).unwrap().len(), 24);
    assert_eq!(env.card(), AUTO);
    assert!(env.host_files().is_empty(), "{:?}", env.host_files());
}

#[test]
fn the_speed_is_one_that_cards_have() {
    let env = CaptureEnv::new();
    let unix = env.unix();
    let host = ["--host", &unix];
    for bad in ["1000", "0", "x"] {
        let err = usage_error(&env, &[&host[..], &["--speed", bad]].concat());
        assert!(err.contains("possible values: 10, 100"), "{bad}: {err}");
    }
}

/// `info` has the speed from the agent's note, and nothing that only a table tells.
#[test]
fn info_opens_a_capture_without_a_table() {
    let env = CaptureEnv::new();
    let _server = env.serve(FAST);
    let r = capture_at(&env, "100");
    assert_eq!(r.code, Some(0), "{}", r.stderr);
    let out = env.path("out-A.pcapng");
    let text = scope().arg("info").arg(&out).output().unwrap();
    assert!(text.status.success());
    let text = String::from_utf8(text.stdout).unwrap();
    assert!(text.contains("\nspeed: 100 Mb/s\n"), "{text}");
    assert!(text.contains("\n  VL 17: "), "{text}");
    for word in ["BAG", "fact: ", "result "] {
        assert!(!text.contains(word), "{word}: {text}");
    }
    let json = scope().args(["info", "--json"]).arg(&out).output().unwrap();
    assert!(json.status.success());
    let json: Value = serde_json::from_slice(&json.stdout).unwrap();
    assert_eq!(json["speed_mbps"], 100);
    assert_eq!(json["channels"][0]["vls"][0]["bag_ns"], Value::Null);
    assert_eq!((&json["facts"], &json["results"]), (&json!([]), &json!([])));
}
