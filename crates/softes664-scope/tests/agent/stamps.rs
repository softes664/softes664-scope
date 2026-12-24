// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The cards stamp the frames, never anything else. And a card whose setting is changed from
//! outside during a capture: the capture goes on, and the stop gives every card the setting of the
//! start.

use super::*;

/// The arguments the fake tcpdump of `port` was run with, from the agent's log `log`: one capture.
#[track_caller]
fn argv(log: &[String], port: &str) -> String {
    let lines: Vec<&String> = log
        .iter()
        .filter(|l| l.starts_with(&format!("{port}: fake_tcpdump argv: ")))
        .collect();
    assert_eq!(lines.len(), 1, "{port}: {log:#?}");
    lines[0].clone()
}

#[test]
fn tcpdump_is_asked_for_the_cards_stamps() {
    let env = Env::new("cap0=idle");
    let mut server = env.serve();
    let mut c = server.connect();
    let file = started_file(c.cmd(&start_line(&["cap0"])));
    c.stop(&file);
    let argv = argv(&server.end_log(), "cap0");
    assert!(argv.contains(r#""-j", "adapter_unsynced""#), "{argv}");
}

/// A `start` that says who stamps the frames, even that the cards do, is refused before any card is
/// set.
#[test]
fn a_start_with_stamps_is_refused() {
    let env = negotiating("pa=idle;pb=idle,net:B");
    let server = env.serve();
    let mut c = server.connect();
    let with = r#"{"cmd":"start","stamps":"adapter","#;
    let line = start_line(&["pa", "pb"]).replacen(r#"{"cmd":"start","#, with, 1);
    let msg = error_msg(c.cmd(&line), "start");
    assert!(msg.contains("unknown field `stamps`"), "{msg}");
    for port in ["pa", "pb"] {
        assert_eq!(env.card(port), AUTO, "{port}");
        assert!(env.card_log(port).iter().all(|l| !l.starts_with("set")));
    }
    assert!(env.files().is_empty(), "{:?}", env.files());
}

/// Ports `pa` and `pb`, whose cards negotiate their speed, with tcpdumps in the modes `fake`.
fn negotiating(fake: &str) -> Env {
    let env = Env::new(fake);
    for port in ["pa", "pb"] {
        env.set_sys(port, "card", AUTO);
    }
    env
}

/// A port whose `tcpdump -J` lists nothing, fails, or lists no `adapter_unsynced`, fails the start
/// before any card is set, by itself and beside a port that has the stamps; one whose tcpdump
/// refuses `-j` fails it with the cards put back.
#[test]
fn the_cards_stamps_are_never_replaced() {
    for (mode, ports) in [
        ("list_empty", &["pa", "pb"][..]),
        ("list_fail", &["pa", "pb"]),
        ("nohw", &["pa", "pb"]),
        ("nohw", &["pb", "pa"]),
        ("nohw", &["pa"]),
    ] {
        let env = negotiating(&format!("pa={mode};pb=net:B"));
        let server = env.serve();
        let msg = error_msg(server.connect().cmd(&start_line(ports)), "start");
        assert_eq!(
            msg, "port pa has no hardware time stamps (tcpdump -J lists no adapter_unsynced)",
            "{mode}: {ports:?}"
        );
        assert_eq!([env.card("pa"), env.card("pb")], [AUTO, AUTO], "{mode}");
        assert!(env.card_log("pa").iter().all(|l| !l.starts_with("set")));
        assert!(env.files().is_empty(), "{mode}: {:?}", env.files());
    }
    let env = negotiating("pa=refuse_j;pb=net:B");
    let server = env.serve();
    let msg = error_msg(server.connect().cmd(&start_line(&["pa", "pb"])), "start");
    assert!(
        msg.contains("port pa") && msg.contains("time stamp type"),
        "{msg}"
    );
    assert_eq!([env.card("pa"), env.card("pb")], [AUTO, AUTO]);
    let sets = env
        .card_log("pa")
        .into_iter()
        .filter(|l| l.starts_with("set"));
    assert_eq!(sets.count(), 2, "set, and put back");
    assert!(env.files().is_empty(), "{:?}", env.files());
}

/// Waits until the frames of the only capture have grown past `n`; gives their count.
fn frames_past(c: &mut Client, port: &str, n: u64) -> u64 {
    until("more frames", || {
        let got = c.running().frames.get(port).copied().unwrap_or(0);
        (got > n).then_some(got)
    })
}

/// The link of `pa` changed from outside during a capture (as `sabre-link` does): the frames go
/// on, and the stop gives the card its setting of the start, whether the change was undone or not.
#[test]
fn a_card_changed_from_outside_gets_the_setting_of_the_start_back() {
    for undone in [true, false] {
        let env = negotiating("pa=loop");
        let server = env.serve();
        let mut c = server.connect();
        let file = started_file(c.cmd(&start_line(&["pa"])));
        let n = frames_past(&mut c, "pa", 0);
        env.set_sys("pa", "card", &fixed(10));
        let n = frames_past(&mut c, "pa", n);
        if undone {
            env.set_sys("pa", "card", &fixed(100));
            frames_past(&mut c, "pa", n);
        }
        c.stop(&file);
        assert_eq!(env.card("pa"), AUTO, "undone: {undone}");
    }
}

/// A card that ran fixed at the speed of the start: the start leaves it, the stop reads it and sets
/// it back only when it was changed meanwhile.
#[test]
fn a_card_that_ran_so_already_gets_its_setting_back_only_when_changed() {
    for changed in [Some(AUTO.to_owned()), Some(fixed(10)), None] {
        let env = negotiating("pa=idle");
        env.set_sys("pa", "card", &fixed(100));
        let server = env.serve();
        let mut c = server.connect();
        let file = started_file(c.cmd(&start_line(&["pa"])));
        if let Some(card) = &changed {
            env.set_sys("pa", "card", card);
        }
        c.stop(&file);
        assert_eq!(env.card("pa"), fixed(100), "{changed:?}");
        let mut want = vec!["supported".to_owned(), "current".into(), "current".into()];
        if changed.is_some() {
            want.push(format!("set {}", fixed(100)));
        }
        assert_eq!(env.card_log("pa"), want, "{changed:?}");
    }
}
