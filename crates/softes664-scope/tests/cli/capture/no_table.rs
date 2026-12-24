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
    let cap = scope_file::pcapng::read(&fs::read(env.path("out.scope.pcapng")).unwrap()).unwrap();
    assert_eq!(cap.table, None);
    assert_eq!(cap.meta.unwrap().speed_mbps, Some(100));
    let set = format!("set {}", fixed(100));
    assert_eq!(env.card_log()[..3], ["supported", "current", &set]);
    assert_eq!(env.card(), AUTO);
    assert!(env.host_files().is_empty(), "{:?}", env.host_files());
}

/// At a speed the board does not use there is no link: the capture ends well without a frame, its
/// files are fetched (the pcap is tcpdump's header alone) and the card is put back.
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
    let cap = scope_file::pcapng::read(&fs::read(env.path("out.scope.pcapng")).unwrap()).unwrap();
    assert_eq!(cap.stats.expect("finished stats").drops, [0]);
    assert!(cap.channels.iter().all(|c| c.stamps.is_empty()));
    assert_eq!(cap.meta.unwrap().speed_mbps, Some(10));
    assert_eq!(fs::read(env.path("out-A.pcap")).unwrap().len(), 24);
    assert_eq!(env.card(), AUTO);
    assert!(env.host_files().is_empty(), "{:?}", env.host_files());
}

#[test]
fn speed_stands_in_for_the_table() {
    let env = CaptureEnv::new();
    let unix = env.unix();
    let host = ["--host", &unix];
    for table in [
        &["--table", "t.bin"][..],
        &["--host-table", "/t.bin"],
        &["--newest-host-table"],
    ] {
        let err = usage_error(&env, &[&host[..], table, &["--speed", "100"]].concat());
        assert!(err.contains("cannot be used with"), "{table:?}: {err}");
    }
    for bad in ["1000", "0", "x"] {
        let err = usage_error(&env, &[&host[..], &["--speed", bad]].concat());
        assert!(err.contains("possible values: 10, 100"), "{bad}: {err}");
    }
    let none = usage_error(&env, &host);
    assert!(
        none.contains("--speed") && none.contains("--table"),
        "{none}"
    );
}

/// `info` takes the wire time of its frames from the speed in the file, and has no warning but the
/// missing table.
#[test]
fn info_opens_a_capture_without_a_table() {
    let env = CaptureEnv::new();
    let _server = env.serve(FAST);
    let r = capture_at(&env, "100");
    assert_eq!(r.code, Some(0), "{}", r.stderr);
    let out = env.path("out.scope.pcapng");
    let text = scope().arg("info").arg(&out).output().unwrap();
    assert!(text.status.success());
    let text = String::from_utf8(text.stdout).unwrap();
    assert!(text.contains("\nspeed: 100 Mb/s\n"), "{text}");
    let (_, warnings) = text.split_once("\nwarnings: ").expect("warnings");
    assert_eq!(warnings, "1\n  no table: 1\n");
    let json = scope().args(["info", "--json"]).arg(&out).output().unwrap();
    assert!(json.status.success());
    let json: Value = serde_json::from_slice(&json.stdout).unwrap();
    assert_eq!(json["speed_mbps"], 100);
    // not known without the table's VLs
    assert_eq!(json["allowed_jitter_ns"], json!({"A": null, "B": null}));
    assert_eq!(
        json["warnings"],
        json!({"total": 1, "by_kind": {"no_table": 1}})
    );
}
