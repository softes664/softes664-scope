// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Error cases: bad commands, refused ports, tables and names, failed starts, a closed
//! stderr during a capture, and the confinement of fetch and delete.

use super::*;

#[test]
fn unknown_command_and_bad_lines_keep_the_agent_up() {
    let env = Env::new("");
    let (_server, mut a) = env.client();
    error_msg(a.cmd(r#"{"cmd":"reboot"}"#), "reboot");
    error_msg(a.cmd("not json"), "");
    error_msg(a.cmd(&stop_line(OTHER)), "stop");
    assert!(matches!(a.cmd(r#"{"cmd":"hello"}"#), Event::Hello { .. }));
}

#[test]
fn unusable_ports_are_refused() {
    let env = Env::new("pa=nohw");
    let (_server, mut a) = env.client();
    for (port, why) in [
        ("pa", "hardware"),
        ("gone", "restart of the agent"),
        ("nope", "unknown"),
    ] {
        let msg = error_msg(a.cmd(&start_line(&[port])), "start");
        assert!(msg.contains(port) && msg.contains(why), "{msg}");
    }
    let msg = error_msg(a.cmd(&start_line(&[])), "start");
    assert!(msg.contains("port"), "{msg}");
    let msg = error_msg(a.cmd(&start_line(&["cap0", "cap0"])), "start");
    assert!(msg.contains("twice"), "{msg}");
    assert!(env.files().is_empty(), "{:?}", env.files());
}

#[test]
fn failed_starts_remove_the_partial_file() {
    for (mode, why) in [("fail_start", "exited"), ("tstamp_fallback", "warning")] {
        let env = Env::new(&format!("cap0={mode}"));
        let (_server, mut a) = env.client();
        let msg = error_msg(a.cmd(&start_line(&["cap0"])), "start");
        assert!(msg.contains("cap0") && msg.contains(why), "{mode}: {msg}");
        assert!(env.files().is_empty(), "{mode}: {:?}", env.files());
        // The agent is free for the next capture.
        let msg = error_msg(a.cmd(&stop_line(OTHER)), "stop");
        assert!(msg.contains("no capture"), "{msg}");
    }
}

#[test]
fn missing_header_times_out_after_three_seconds() {
    let env = Env::new("cap0=no_header");
    let (_server, mut a) = env.client();
    let t0 = Instant::now();
    let msg = error_msg(a.cmd(&start_line(&["cap0"])), "start");
    let took = t0.elapsed();
    assert!(msg.contains("cap0") && msg.contains("3 s"), "{msg}");
    assert!(took >= Duration::from_secs(3), "{took:?}");
    assert!(took < Duration::from_secs(10), "{took:?}");
    assert!(env.files().is_empty(), "{:?}", env.files());
}

#[test]
fn quick_captures_get_different_names() {
    let env = Env::new("cap0=idle");
    let (_server, mut a) = env.client();
    let first = started_file(a.cmd(&start_line(&["cap0"])));
    a.stop(&first);
    let before = fs::read(env.captures().join(&first)).unwrap();
    let second = started_file(a.cmd(&start_line(&["cap0"])));
    a.stop(&second);
    assert_ne!(first, second);
    assert_eq!(fs::read(env.captures().join(&first)).unwrap(), before);
    assert_eq!(env.files().len(), 2);
}

#[test]
fn port_exit_during_capture_is_an_error_of_the_capture() {
    let env = Env::new("cap0=exit_after:1000");
    let (_server, mut a) = env.client();
    let file = started_file(a.cmd(&start_line(&["cap0"])));
    let msg = a.error();
    assert!(
        msg.contains("cap0") && msg.contains("interface disappeared"),
        "{msg}"
    );
    let proto::Totals { frames, drops, .. } = a.stop(&file).totals;
    assert_eq!(frames["cap0"], 1000);
    assert_eq!(drops["cap0"], None);
    let path = env.captures().join(&file);
    let cap = pcapng::read(&fs::read(&path).unwrap()).unwrap();
    let stats = cap.stats.unwrap();
    assert_eq!(stats.frames, [1000]);
    assert!(stats.drops.is_empty(), "drops unknown → no drops tag");
    assert_eq!(
        scope_file::open(&path).unwrap().channels[0].frames.len(),
        1000
    );
}

/// Whoever read the agent's stderr is gone. Its own log lines then fail to write; it must still
/// finish the file, with the drops of tcpdump's summary.
#[test]
fn stderr_closed_mid_capture_still_finishes_the_file() {
    let env = Env::new("cap0=idle,drops:4");
    let group = Group::new();
    let mut child = group.spawn(&mut env.server_command(&env.socket())).unwrap();
    let mut err = BufReader::new(child.stderr.take().unwrap());
    let mut server = Server::watched(child, group, mpsc::channel().1, &env.socket());
    let mut line = String::new();
    while !line.contains("serving on") {
        line.clear();
        assert_ne!(err.read_line(&mut line).unwrap(), 0, "it ended");
    }
    drop(err);
    let mut a = server.connect();
    let file = started_file(a.cmd(&start_line(&["cap0"])));
    assert_eq!(server.terminate().code(), Some(0));
    let stats = env.capture(&file).stats.expect("stats block written");
    assert_eq!(stats.drops, [4], "tcpdump's summary was read");
}

#[test]
fn bad_tables_are_refused() {
    let env = Env::new("cap0=idle");
    let mut old = fs::read(data("tx_100.table.bin")).unwrap();
    old[5] = 3; // version 3
    let (_server, mut a) = env.client();
    for (table, why) in [
        (b64(&old), "version 3"),
        ("AAEC".into(), "not a configuration table"),
        ("%%%".into(), "base64"),
    ] {
        let line =
            format!(r#"{{"cmd":"start","ports":["cap0"],"table_b64":"{table}","speed_mbps":100}}"#);
        let msg = error_msg(a.cmd(&line), "start");
        assert!(msg.contains(why), "{table}: {msg}");
    }
    assert!(env.files().is_empty(), "{:?}", env.files());
}

#[test]
fn zero_periods_is_refused() {
    let env = Env::new("cap0=idle");
    let (_server, mut a) = env.client();
    let line = format!(
        r#"{{"cmd":"start","ports":["cap0"],"table_b64":"{}","speed_mbps":100,"periods":0}}"#,
        table_b64()
    );
    let msg = error_msg(a.cmd(&line), "start");
    assert!(msg.contains("periods"), "{msg}");
    assert!(env.files().is_empty(), "{:?}", env.files());
}

#[test]
fn fetch_and_delete_are_confined() {
    let env = Env::new("cap0=idle");
    fs::create_dir_all(env.captures()).unwrap();
    let old = "20260101T000000Z-old.scope.pcapng";
    fs::write(env.captures().join(old), b"old capture").unwrap();
    fs::write(env.home().join("x.scope.pcapng"), b"outside").unwrap();
    let (_server, mut a) = env.client();
    for name in [
        "../x.scope.pcapng",
        "../x",
        "/etc/passwd",
        "",
        "x.pcap",
        "missing.scope.pcapng",
    ] {
        for cmd in ["fetch", "delete"] {
            let line = format!(r#"{{"cmd":"{cmd}","file":"{name}"}}"#);
            error_msg(a.cmd(&line), cmd);
        }
    }
    assert!(env.home().join("x.scope.pcapng").exists());

    let running = started_file(a.cmd(&start_line(&["cap0"])));
    for cmd in ["fetch", "delete"] {
        let line = format!(r#"{{"cmd":"{cmd}","file":"{running}"}}"#);
        let msg = error_msg(a.cmd(&line), cmd);
        assert!(msg.contains("running capture's file"), "{cmd}: {msg}");
    }
    assert!(env.captures().join(&running).exists());
    a.stop(&running);

    assert_eq!(a.fetch(old), b"old capture");
}
