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
    let env = Env::new("");
    let (_server, mut a) = env.client();
    for (port, why) in [("gone", "not present on the host"), ("nope", "unknown")] {
        let msg = error_msg(a.cmd(&start_line(&[port])), "start");
        assert!(msg.contains(port) && msg.contains(why), "{msg}");
    }
    let msg = error_msg(a.cmd(&start_line(&[])), "start");
    assert!(msg.contains("port"), "{msg}");
    let msg = error_msg(a.cmd(&start_line(&["cap0", "cap0"])), "start");
    assert!(msg.contains("twice"), "{msg}");
    assert!(env.files().is_empty(), "{:?}", env.files());
}

/// A start refused because of a port names it, and says when it is not on the machine at all.
#[test]
fn a_start_names_the_port_that_cannot_record() {
    for (modes, ports, port) in [
        ("pa=refuse:busy;pb=idle", &["pa", "pb"][..], "pa"),
        ("pa=idle;pb=refuse_late:busy", &["pa", "pb"], "pb"),
        ("cap0=refuse:busy", &["cap0"], "cap0"),
    ] {
        let env = Env::new(modes);
        let (_server, mut a) = env.client();
        let refused = refused_port(a.cmd(&start_line(ports)));
        assert_eq!(refused, Some((port.into(), false)), "{modes}");
    }
    let env = Env::new("");
    let (_server, mut a) = env.client();
    let refused = refused_port(a.cmd(&start_line(&["gone"])));
    assert_eq!(refused, Some(("gone".into(), true)));
}

/// Every other refusal names none: nothing is wrong with the port that a client could leave out.
#[test]
fn other_refusals_of_a_start_name_no_port() {
    let env = Env::new("cap0=idle;pa=abort_first:no");
    let (_server, mut a) = env.client();
    let table = start_line(&["pa"]).replace(&table_b64(), "AAAA");
    for line in [
        start_line(&["nope"]),
        start_line(&["pa", "pa"]),
        start_line(&["pa", "cap0"]),
        start_at(&["pa"], 1000),
        table,
        // its recorder stopped, it did not refuse
        start_line(&["pa"]),
    ] {
        assert_eq!(refused_port(a.cmd(&line)), None, "{line}");
    }
    started_file(a.cmd(&start_line(&["cap0"])));
    assert_eq!(
        refused_port(a.cmd(&start_line(&["cap0"]))),
        None,
        "captured"
    );
    reserve(&mut a, &["es-2"]);
    assert_eq!(refused_port(a.cmd(&start_line(&["pa"]))), None, "reserved");
}

#[test]
fn failed_starts_remove_the_partial_file() {
    for (mode, why) in [
        ("refuse:busy", "the recorder refused: busy"),
        ("abort_first:no", "the recorder stopped: no"),
    ] {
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
fn a_recorder_that_does_not_begin_times_out_after_ten_seconds() {
    let env = Env::new("cap0=no_file");
    let (_server, mut a) = env.client();
    let t0 = Instant::now();
    let msg = error_msg(a.cmd(&start_line(&["cap0"])), "start");
    let took = t0.elapsed();
    assert!(msg.contains("cap0") && msg.contains("10 s"), "{msg}");
    assert!(took >= Duration::from_secs(10), "{took:?}");
    // it was not killed either
    assert!(took < Duration::from_secs(10) + KILL, "{took:?}");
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
        msg.starts_with("port cap0: the recorder stopped: "),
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
/// finish the file, with the drops of the recorder's totals.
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
    assert_eq!(stats.drops, [4], "the recorder's totals were read");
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
