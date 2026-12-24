// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Two ports into one file: interfaces, port MACs, a port that fails or ends, a stream still
//! open after the stop, and no tcpdump left behind a killed agent.

use super::*;

/// Interface names and networks of a capture file, in interface id order.
fn ifaces(cap: &pcapng::Capture) -> Vec<(String, Option<Net>)> {
    cap.channels
        .iter()
        .map(|c| (c.iface.clone(), c.net))
        .collect()
}

#[test]
fn two_ports_give_one_file_with_two_interfaces() {
    let env = Env::new("pb=net:B,shift_ns:5000");
    let (_server, mut a) = env.client();
    let file = started_file(a.cmd(&start_line(&["pa", "pb"])));
    assert!(file.ends_with("Z-es-2.scope.pcapng"), "{file}");
    a.frames_reach(&[("pa", 2240), ("pb", 2240)]);
    let proto::Totals { frames, drops, .. } = a.stop(&file).totals;
    assert_eq!((frames["pa"], frames["pb"]), (2240, 2240));
    assert_eq!((drops["pa"], drops["pb"]), (Some(0), Some(0)));

    let path = env.captures().join(&file);
    let cap = pcapng::read(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(
        ifaces(&cap),
        [
            ("pa".to_string(), Some(Net::A)),
            ("pb".to_string(), Some(Net::B))
        ]
    );
    let stats = cap.stats.clone().unwrap();
    assert_eq!(stats.frames, [2240, 2240]);
    assert_eq!(stats.drops, [0, 0]);
    let meta = cap.meta.clone().unwrap();
    assert_eq!(
        (meta.board.as_deref(), meta.speed_mbps),
        (Some("es-2"), Some(100))
    );
    // pb's stamps are pa's shifted by 5 us, its source MAC ends in 0x40.
    let (stamps, _) = tx_100_frames();
    assert_eq!(cap.channels[0].stamps, stamps);
    let shifted: Vec<i64> = stamps.iter().map(|s| s + 5000).collect();
    assert_eq!(cap.channels[1].stamps, shifted);
    let b = &cap.channels[1];
    let first = &b.data[b.ranges[0].start as usize..b.ranges[0].end as usize];
    assert_eq!(first[11], 0x40);

    let run = scope_file::open(&path).unwrap();
    let chans: Vec<(Net, &str, usize)> = run
        .channels
        .iter()
        .map(|c| (c.net, c.iface.as_str(), c.frames.len()))
        .collect();
    assert_eq!(chans, [(Net::A, "pa", 2240), (Net::B, "pb", 2240)]);
}

#[test]
fn port_mac_from_sysfs_is_in_its_interface_block() {
    // pa's `address` (fake sysfs) is written to its IDB as if_MACaddr; pb's is malformed:
    // no MAC for pb, and no error.
    let env = Env::new("pb=net:B");
    let sys = env.dir.path().join("sys/class/net");
    fs::write(sys.join("pa/address"), "00:1b:21:3c:4d:5e\n").unwrap();
    fs::write(sys.join("pb/address"), "00:1b:21:3c\n").unwrap();
    let (_server, mut a) = env.client();
    let file = started_file(a.cmd(&start_line(&["pa", "pb"])));
    a.stop(&file);
    let cap = pcapng::read(&fs::read(env.captures().join(&file)).unwrap()).unwrap();
    assert_eq!(
        cap.channels[0].mac,
        Some([0x00, 0x1b, 0x21, 0x3c, 0x4d, 0x5e])
    );
    assert_eq!(cap.channels[1].mac, None);
}

#[test]
fn two_ports_one_fails_to_start_refuses_the_whole_start() {
    let env = Env::new("pa=idle;pb=fail_start");
    let (_server, mut a) = env.client();
    // A filter unique to this test marks its guards and fakes in the process list.
    let token = format!("port {}", env.dir.path().display());
    let msg = error_msg(a.cmd(&start_line_marked(&["pa", "pb"], &token)), "start");
    assert!(msg.contains("pb") && msg.contains("exited"), "{msg}");
    assert!(env.files().is_empty(), "{:?}", env.files());
    // pa's child was stopped before the refusal: no guard or fake with the token is left.
    let left = processes_with(&token);
    assert!(left.is_empty(), "{left:?}");
    // Nothing runs, a new capture of pa starts.
    let msg = error_msg(a.cmd(&stop_line(OTHER)), "stop");
    assert!(msg.contains("no capture"), "{msg}");
    let file = started_file(a.cmd(&start_line(&["pa"])));
    let proto::Totals { frames, drops, .. } = a.stop(&file).totals;
    assert_eq!(frames["pa"], 0);
    assert_eq!(
        drops["pa"],
        Some(0),
        "pa's summary came, it was stopped by SIGINT"
    );
}

#[test]
fn two_ports_one_exits_the_other_goes_on() {
    let env = Env::new("pb=net:B,exit_after:100");
    let (_server, mut a) = env.client();
    let file = started_file(a.cmd(&start_line(&["pa", "pb"])));
    let msg = a.error();
    assert!(
        msg.contains("port pb:") && !msg.contains("port pa"),
        "{msg}"
    );
    a.frames_reach(&[("pa", 2240), ("pb", 100)]);
    let proto::Totals { frames, drops, .. } = a.stop(&file).totals;
    assert_eq!((frames["pa"], frames["pb"]), (2240, 100));
    assert_eq!((drops["pa"], drops["pb"]), (Some(0), None));

    let path = env.captures().join(&file);
    let cap = pcapng::read(&fs::read(&path).unwrap()).unwrap();
    let stats = cap.stats.unwrap();
    assert_eq!(stats.frames, [2240, 100]);
    assert!(stats.drops.is_empty(), "pb's drops unknown → no drops tag");
    let run = scope_file::open(&path).unwrap();
    let counts: Vec<usize> = run.channels.iter().map(|c| c.frames.len()).collect();
    assert_eq!(counts, [2240, 100]);
}

/// A port that ends right after its header while the start still waits for another port: the
/// start succeeds and the ended port is reported afterwards (was a race in the test above: under
/// load `pb` ended before `pa`'s header came, and the start failed).
#[test]
fn port_ending_during_the_start_does_not_fail_it() {
    let env = Env::new("pa=header_delay:400;pb=net:B,exit_after:0");
    let (_server, mut a) = env.client();
    let file = started_file(a.cmd(&start_line(&["pa", "pb"])));
    let msg = a.error();
    assert!(
        msg.contains("port pb:") && !msg.contains("port pa"),
        "{msg}"
    );
    let proto::Totals { frames, drops, .. } = a.stop(&file).totals;
    assert_eq!(frames["pb"], 0);
    assert_eq!((drops["pa"], drops["pb"]), (Some(0), None));
    let path = env.captures().join(&file);
    let run = scope_file::open(&path).unwrap();
    assert_eq!(run.channels.len(), 2);
}

#[test]
fn two_ports_one_ignores_sigint_and_is_killed_at_stop() {
    let env = Env::new("pa=idle;pb=idle,ignore_int");
    let (_server, mut a) = env.client();
    let file = started_file(a.cmd(&start_line(&["pa", "pb"])));
    let t0 = Instant::now();
    let proto::Totals { frames, drops, .. } = a.stop(&file).totals;
    let took = t0.elapsed();
    assert!(
        took >= Duration::from_secs(5),
        "pb killed after 5 s: {took:?}"
    );
    assert!(took < Duration::from_secs(14), "{took:?}");
    assert_eq!((frames["pa"], frames["pb"]), (0, 0));
    assert_eq!((drops["pa"], drops["pb"]), (Some(0), None));

    let path = env.captures().join(&file);
    let cap = pcapng::read(&fs::read(&path).unwrap()).unwrap();
    let stats = cap.stats.unwrap();
    assert_eq!(stats.frames, [0, 0]);
    assert!(stats.drops.is_empty(), "no drops tag");
    let run = scope_file::open(&path).unwrap();
    assert_eq!(run.channels.len(), 2);
}

/// A stream that stays open after the stop (here a process holding tcpdump's pipe; a stalled
/// disk holding the reader does the same) could still bring frames: the stop does not finish the
/// file without them, it fails and sets the file aside.
#[test]
fn a_stream_still_open_after_the_stop_fails_it() {
    let env = Env::new("pa=idle;pb=idle,hold_stdout:40");
    env.set_sys("pa", "card", AUTO);
    let (_server, mut a) = env.client();
    let file = started_file(a.cmd(&start_line(&["pa", "pb"])));
    let msg = error_msg(a.cmd(&stop_line(&file)), "stop");
    assert!(
        msg.contains("port pb did not end") && msg.contains(&format!("{file}.failed")),
        "{msg}"
    );
    assert_eq!(env.card("pa"), AUTO, "put back all the same");
    assert!(env.captures().join(format!("{file}.failed")).exists());
    assert!(!env.captures().join(&file).exists());
    let failed = proto::Finished {
        file: file.clone(),
        end_system: "es-2".into(),
        outcome: proto::Outcome::Failed {
            error: msg,
            kept: false,
        },
    };
    assert_eq!(
        a.cmd(r#"{"cmd":"status"}"#),
        Event::Status {
            captures: Vec::new(),
            last: vec![failed],
            reservations: Vec::new(),
        }
    );
    assert_eq!(env.files(), [format!("{file}.failed")]);
    // Not offered for a fetch, and the agent goes on.
    assert_eq!(
        a.cmd(r#"{"cmd":"files"}"#),
        Event::Files { files: Vec::new() }
    );
}

/// A start that fails (no header on `pa` within 3 s) while `pb`'s stream stays open after the
/// stop of its tcpdump: the refusal still comes within the stop limit (the writer is given up,
/// not waited for), the partial file is removed and the agent ends at a signal.
#[test]
fn a_failed_start_with_a_stream_still_open_is_answered() {
    let env = Env::new("pa=no_header;pb=idle,hold_stdout:40");
    let (mut server, mut a) = env.client();
    let t0 = Instant::now();
    let msg = error_msg(a.cmd(&start_line(&["pa", "pb"])), "start");
    let took = t0.elapsed();
    assert!(msg.contains("port pa") && msg.contains("3 s"), "{msg}");
    // 3 s to the refusal, 8 s for the streams to end.
    assert!(took < Duration::from_secs(14), "{took:?}");
    assert!(env.files().is_empty(), "{:?}", env.files());
    let t0 = Instant::now();
    assert_eq!(server.terminate().code(), Some(0));
    assert!(t0.elapsed() < Duration::from_secs(5), "{:?}", t0.elapsed());
}

/// Command lines of the running processes that contain `token`.
fn processes_with(token: &str) -> Vec<String> {
    let ps = Command::new("ps")
        .args(["-axww", "-o", "pid=,command="])
        .output()
        .expect("ps");
    String::from_utf8_lossy(&ps.stdout)
        .lines()
        .filter(|l| l.contains(token))
        .map(str::to_string)
        .collect()
}

/// A `start` of `ports` whose filter is `token`, so its guards and fakes can be found by `ps`.
fn start_line_marked(ports: &[&str], token: &str) -> String {
    start_line(ports).replacen(
        r#""cmd":"start","#,
        &format!(r#""cmd":"start","filter":"{token}","#),
        1,
    )
}

/// SIGKILL of the agent: the guard notices (Linux: parent death signal; every Unix: its parent
/// pid changes) and stops the fake tcpdump.
#[test]
fn killed_agent_leaves_no_tcpdump() {
    let env = Env::new("killp=idle");
    let token = format!("port {}", env.dir.path().display());
    let (mut server, mut a) = env.client();
    started_file(a.cmd(&start_line_marked(&["killp"], &token)));
    let fakes = || -> Vec<String> {
        processes_with(&token)
            .into_iter()
            .filter(|l| l.contains("fake_tcpdump -i killp"))
            .collect()
    };
    assert_eq!(
        fakes().len(),
        2,
        "one guard and one fake run: {:?}",
        fakes()
    );
    // Only the agent, not its group.
    server.child.kill().unwrap();
    let t0 = Instant::now();
    while !fakes().is_empty() {
        assert!(t0.elapsed() < Duration::from_secs(6), "left: {:?}", fakes());
        thread::sleep(Duration::from_millis(50));
    }
}
