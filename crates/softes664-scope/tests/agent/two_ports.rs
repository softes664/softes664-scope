// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Two ports into one file: interfaces, port MACs, a port that fails or ends, and no recorder left
//! behind a killed agent.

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
    let env = Env::new("pa=idle;pb=refuse:busy");
    let (_server, mut a) = env.client();
    let msg = error_msg(a.cmd(&start_line(&["pa", "pb"])), "start");
    assert!(msg == "port pb: the recorder refused: busy", "{msg}");
    assert!(env.files().is_empty(), "{:?}", env.files());
    // pa's child was stopped before the refusal: no guard or recorder of this test is left.
    let left = env.recorders();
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
        "pa's totals came, it was stopped in order"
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

/// A port that ends right after it began while the start still waits for another port: the start
/// succeeds and the ended port is reported afterwards.
#[test]
fn port_ending_during_the_start_does_not_fail_it() {
    let env = Env::new("pa=setup_ms:400;pb=net:B,exit_after:0");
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
    assert!(took >= KILL, "pb killed: {took:?}");
    assert!(took < KILL + Duration::from_secs(3), "{took:?}");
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

/// SIGKILL of the agent: the guard notices (Linux: parent death signal; every Unix: its parent
/// pid changes) and stops the recorder.
#[test]
fn killed_agent_leaves_no_recorder() {
    let env = Env::new("killp=idle");
    let (mut server, mut a) = env.client();
    started_file(a.cmd(&start_line(&["killp"])));
    let fakes = || env.recorders();
    assert_eq!(
        fakes().len(),
        2,
        "one guard and one recorder run: {:?}",
        fakes()
    );
    let file = env.files().into_iter().find(|f| f.starts_with('.'));
    // Only the agent, not its group.
    server.child.kill().unwrap();
    until("the end of guard and recorder", || {
        fakes().is_empty().then_some(())
    });
    // it was asked to end, not killed
    assert!(has_totals(&env, &file.expect("the recorder's file")));
}
