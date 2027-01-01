// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Two ports in one capture: a recording each, a port that fails or ends, and no recorder left behind a
//! killed agent.

use scope_core::model::Net;

use super::*;

/// The counts while it records and at the end are those of the recordings, which open as one run.
#[test]
fn two_ports_give_one_capture_with_two_recordings() {
    let env = Env::new("pb=net:B,shift_ns:5000");
    let (_server, mut a) = env.client();
    let capture = started(a.cmd(&start_line(&["pa", "pb"])));
    assert!(capture.ends_with("Z-es-2"), "{capture}");
    a.frames_reach(&[("pa", 2240), ("pb", 2240)]);
    let Finished { frames, drops, .. } = a.stop(&capture);
    assert_eq!((frames["pa"], frames["pb"]), (Some(2240), Some(2240)));
    assert_eq!((drops["pa"], drops["pb"]), (Some(0), Some(0)));
    assert_eq!(env.files(), files_of(&capture, &["A", "B"]));

    // pb's stamps are pa's shifted by 5 us, its source MAC ends in 0x40.
    let (stamps, frames) = tx_100_frames();
    assert_eq!(env.frames(&capture, "A"), (stamps.clone(), frames));
    let (shifted, frames) = env.frames(&capture, "B");
    let want: Vec<i64> = stamps.iter().map(|s| s + 5000).collect();
    assert_eq!(shifted, want);
    assert_eq!(frames[0][11], 0x40);

    let run = env.run(&capture, "A", &table());
    let chans: Vec<_> = run
        .channels
        .iter()
        .map(|c| (c.net, c.iface.as_str(), c.frames.len()))
        .collect();
    assert_eq!(
        chans,
        [(Some(Net::A), "pa", 2240), (Some(Net::B), "pb", 2240)]
    );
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
    let capture = started(a.cmd(&start_line(&["pa"])));
    let Finished { frames, drops, .. } = a.stop(&capture);
    assert_eq!(frames["pa"], Some(0));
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
    let capture = started(a.cmd(&start_line(&["pa", "pb"])));
    let msg = a.error();
    assert!(
        msg.contains("port pb:") && !msg.contains("port pa"),
        "{msg}"
    );
    a.frames_reach(&[("pa", 2240), ("pb", 100)]);
    let Finished { frames, drops, .. } = a.stop(&capture);
    assert_eq!((frames["pa"], frames["pb"]), (Some(2240), Some(100)));
    assert_eq!((drops["pa"], drops["pb"]), (Some(0), None));
    let counts = ["A", "B"].map(|net| env.frames(&capture, net).0.len());
    assert_eq!(counts, [2240, 100]);
}

/// A port that ends right after it began while the start still waits for another port: the start
/// succeeds and the ended port is reported afterwards.
#[test]
fn port_ending_during_the_start_does_not_fail_it() {
    let env = Env::new("pa=setup_ms:400;pb=net:B,exit_after:0");
    let (_server, mut a) = env.client();
    let capture = started(a.cmd(&start_line(&["pa", "pb"])));
    let msg = a.error();
    assert!(
        msg.contains("port pb:") && !msg.contains("port pa"),
        "{msg}"
    );
    let Finished { frames, drops, .. } = a.stop(&capture);
    assert_eq!(frames["pb"], Some(0));
    assert_eq!((drops["pa"], drops["pb"]), (Some(0), None));
    assert_eq!(env.run(&capture, "A", &table()).channels.len(), 2);
}

#[test]
fn two_ports_one_ignores_sigint_and_is_killed_at_stop() {
    let env = Env::new("pa=idle;pb=idle,ignore_int");
    let (_server, mut a) = env.client();
    let capture = started(a.cmd(&start_line(&["pa", "pb"])));
    let t0 = Instant::now();
    let Finished { frames, drops, .. } = a.stop(&capture);
    let took = t0.elapsed();
    assert!(took >= KILL, "pb killed: {took:?}");
    assert!(took < KILL + Duration::from_secs(3), "{took:?}");
    assert_eq!((frames["pa"], frames["pb"]), (Some(0), Some(0)));
    assert_eq!((drops["pa"], drops["pb"]), (Some(0), None));
    assert_eq!(env.run(&capture, "A", &table()).channels.len(), 2);
}

/// SIGKILL of the agent: the guard notices (Linux: parent death signal; every Unix: its parent
/// pid changes) and stops the recorder.
#[test]
fn killed_agent_leaves_no_recorder() {
    let env = Env::new("killp=idle");
    let (mut server, mut a) = env.client();
    started(a.cmd(&start_line(&["killp"])));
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
