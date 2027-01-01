// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Error cases: bad commands, refused ports and names, failed starts, a closed
//! stderr during a capture, and the confinement of fetch and delete.

use super::*;

#[test]
fn unknown_command_and_bad_lines_keep_the_agent_up() {
    let env = Env::new("");
    let (_server, mut a) = env.client();
    // the tables are the client's
    for cmd in ["reboot", "tables", "table"] {
        let msg = error_msg(a.cmd(&format!(r#"{{"cmd":"{cmd}"}}"#)), cmd);
        assert_eq!(msg, format!("unknown command `{cmd}`"));
    }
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
    for line in [
        start_line(&["nope"]),
        start_line(&["pa", "pa"]),
        start_line(&["pa", "cap0"]),
        start_at(&["pa"], 1000),
        // its recorder stopped, it did not refuse
        start_line(&["pa"]),
    ] {
        assert_eq!(refused_port(a.cmd(&line)), None, "{line}");
    }
    started(a.cmd(&start_line(&["cap0"])));
    assert_eq!(
        refused_port(a.cmd(&start_line(&["cap0"]))),
        None,
        "captured"
    );
    reserve(&mut a, &["es-2"]);
    assert_eq!(refused_port(a.cmd(&start_line(&["pa"]))), None, "reserved");
}

#[test]
fn failed_starts_leave_no_file() {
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

/// Also within one second, by which captures are named.
#[test]
fn quick_captures_get_different_names() {
    let env = Env::new("cap0=idle");
    let (_server, mut a) = env.client();
    until("two captures in one second", || {
        let first = started(a.cmd(&start_line(&["cap0"])));
        a.stop(&first);
        let recording = env.captures().join(name_of(&first, "A", ""));
        let before = fs::read(&recording).unwrap();
        let second = started(a.cmd(&start_line(&["cap0"])));
        a.stop(&second);
        assert_eq!(fs::read(&recording).unwrap(), before);
        for capture in [&first, &second] {
            for name in files_of(capture, &["A"]) {
                assert!(env.files().contains(&name), "{name}");
            }
        }
        (second == format!("{first}-2")).then_some(())
    });
}

#[test]
fn port_exit_during_capture_is_an_error_of_the_capture() {
    let env = Env::new("cap0=exit_after:1000");
    let (_server, mut a) = env.client();
    let capture = started(a.cmd(&start_line(&["cap0"])));
    let msg = a.error();
    assert!(
        msg.starts_with("port cap0: the recorder stopped: "),
        "{msg}"
    );
    let Finished { frames, drops, .. } = a.stop(&capture);
    assert_eq!(frames["cap0"], Some(1000));
    assert_eq!(drops["cap0"], None);
    assert_eq!(env.frames(&capture, "A").0.len(), 1000);
    let files = [
        name_of(&capture, "A", ".failed"),
        proto::note_name(&capture),
    ];
    assert_eq!(env.files(), files);
}

/// Whoever read the agent's stderr is gone. Its own log lines then fail to write; it must still
/// finish the capture, the recorder with its totals.
#[test]
fn stderr_closed_mid_capture_still_finishes_it() {
    let env = Env::new("cap0=idle");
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
    let capture = started(a.cmd(&start_line(&["cap0"])));
    assert_eq!(server.terminate().code(), Some(0));
    assert!(finished(&env, &capture), "{:?}", env.files());
    assert_eq!(env.note(&capture).ports[0].failed, None);
}

#[test]
fn fetch_and_delete_are_confined() {
    let env = Env::new("cap0=idle");
    fs::create_dir_all(env.captures()).unwrap();
    let old = "20260101T000000Z-old-A.pcapng";
    fs::write(env.captures().join(old), b"old capture").unwrap();
    fs::write(env.home().join("x-A.pcapng"), b"outside").unwrap();
    let (_server, mut a) = env.client();
    for name in [
        "../x-A.pcapng",
        "../x",
        "/etc/passwd",
        "",
        "missing-A.pcapng",
    ] {
        for (cmd, line) in [("fetch", fetch_line(name)), ("delete", delete_line(name))] {
            error_msg(a.cmd(&line), cmd);
        }
    }
    assert!(env.home().join("x-A.pcapng").exists());

    let running = started(a.cmd(&start_line(&["cap0"])));
    let name = name_of(&running, "A", "");
    for (cmd, line) in [("fetch", fetch_line(&name)), ("delete", delete_line(&name))] {
        let msg = error_msg(a.cmd(&line), cmd);
        assert_eq!(msg, proto::no_such_file(&name), "{cmd}");
    }
    a.stop(&running);
    assert!(finished(&env, &running));

    assert_eq!(a.fetch(old), b"old capture");
}

/// Those of an older agent, the viewer's file and the classic pcaps, are none of this one's.
#[test]
fn names_outside_the_rule_are_refused() {
    let env = Env::new("cap0=idle");
    fs::create_dir_all(env.captures()).unwrap();
    let names = [
        "-A.pcapng",
        ".x-A.pcapng",
        "x-A.pcap",
        "x-A.pcapng.failed.failed",
        "x-C.pcapng",
        "x.pcapng",
        "x.scope.pcapng",
    ];
    for name in names {
        fs::write(env.captures().join(name), b"x").unwrap();
    }
    let (_server, mut a) = env.client();
    assert_eq!(
        a.cmd(r#"{"cmd":"files"}"#),
        Event::Files { files: Vec::new() }
    );
    for name in names.into_iter().chain(["../x-A.pcapng"]) {
        for (cmd, line) in [("fetch", fetch_line(name)), ("delete", delete_line(name))] {
            let msg = error_msg(a.cmd(&line), cmd);
            assert!(msg.contains("bad file name"), "{cmd} {name}: {msg}");
        }
    }
    assert_eq!(env.files(), names);
}
