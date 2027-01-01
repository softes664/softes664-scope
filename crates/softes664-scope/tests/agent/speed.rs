// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The speed of a capture: the refusals, the cards set and switched on before it, and put back and
//! off after it on every way out. The cards are the files of the fake sysfs.

use super::*;

/// Ports `pa` and `pb`, whose cards negotiate their speed, with recorders in the modes `fake`.
fn negotiating(fake: &str) -> Env {
    let env = Env::with_clocks(fake, "pa=0,0;pb=10,20");
    for port in ["pa", "pb"] {
        env.set_sys(port, "card", AUTO);
    }
    env
}

fn cards(env: &Env) -> [String; 2] {
    ["pa", "pb"].map(|port| env.card(port))
}

#[track_caller]
fn assert_put_back(env: &Env) {
    assert_eq!(cards(env), [AUTO, AUTO]);
}

#[test]
fn a_speed_that_no_card_gets_is_refused() {
    let env = negotiating("pa=idle;pb=idle");
    // 100 Mb/s only in half duplex
    env.set_sys("pb", "card", &AUTO.replace("supported=6f", "supported=47"));
    let before = cards(&env);
    let server = env.serve();
    let mut c = server.connect();
    for (mbps, parts) in [
        (1000, ["1000 Mb/s", "10 and 100 Mb/s"]),
        (0, ["0 Mb/s", "10 and 100 Mb/s"]),
        (100, ["port pb", "does not support 100 Mb/s"]),
    ] {
        let msg = error_msg(c.cmd(&start_at(&["pa", "pb"], mbps)), "start");
        assert!(parts.iter().all(|p| msg.contains(p)), "{mbps}: {msg}");
    }
    assert_eq!(cards(&env), before);
    assert!(env.files().is_empty(), "{:?}", env.files());
    let capture = started(c.cmd(&start_at(&["pa", "pb"], 10)));
    assert!(matches!(c.cmd(&stop_line(&capture)), Event::Stopped(_)));
}

#[test]
fn a_missing_right_to_set_the_card_is_named() {
    let env = negotiating("pa=idle;pb=idle");
    env.set_sys("pb", "card.error", &libc::EPERM.to_string());
    let server = env.serve();
    let msg = error_msg(server.connect().cmd(&start_line(&["pa", "pb"])), "start");
    assert!(
        msg.contains("port pb") && msg.contains("CAP_NET_ADMIN"),
        "{msg}"
    );
    assert_put_back(&env);
    assert!(env.files().is_empty(), "{:?}", env.files());
}

/// What a card supports is read once, when the agent starts; its setting at each start.
#[test]
fn what_the_cards_support_is_read_once() {
    let env = negotiating("pa=idle;pb=idle");
    let server = env.serve();
    let mut c = server.connect();
    env.set_sys("pa", "card", &AUTO.replace("supported=6f", "supported=0"));
    for _ in 0..2 {
        let capture = started(c.cmd(&start_line(&["pa"])));
        assert!(matches!(c.cmd(&stop_line(&capture)), Event::Stopped(_)));
    }
    let log = env.card_log("pa");
    let count = |what: &str| log.iter().filter(|l| *l == what).count();
    assert_eq!((count("supported"), count("current")), (1, 2), "{log:?}");
}

#[test]
fn a_card_that_appears_later_needs_a_restart_of_the_agent() {
    let env = negotiating("pa=idle;pb=idle");
    let sys = env.dir.path().join("sys/class/net");
    fs::rename(sys.join("pb"), sys.join("away")).unwrap();
    let mut server = env.serve();
    let mut c = server.connect();
    fs::rename(sys.join("away"), sys.join("pb")).unwrap();
    for _ in 0..2 {
        let msg = error_msg(c.cmd(&start_line(&["pa", "pb"])), "start");
        assert!(msg.contains("port pb") && msg.contains("restart"), "{msg}");
    }
    assert_put_back(&env);
    // the other port works
    let capture = started(c.cmd(&start_line(&["pa"])));
    assert!(matches!(c.cmd(&stop_line(&capture)), Event::Stopped(_)));
    server.terminate();
    drop(server);
    let server = env.serve();
    started(server.connect().cmd(&start_line(&["pa", "pb"])));
}

#[test]
fn the_cards_run_at_the_speed_of_the_start_until_the_stop() {
    let env = negotiating("pa=idle;pb=idle");
    let server = env.serve();
    let mut c = server.connect();
    for mbps in [10, 100] {
        let capture = started(c.cmd(&start_at(&["pa", "pb"], mbps)));
        assert_eq!(cards(&env), [fixed(mbps), fixed(mbps)]);
        assert!(matches!(c.cmd(&stop_line(&capture)), Event::Stopped(_)));
        assert_put_back(&env);
        assert_eq!(env.note(&capture).speed_mbps, mbps);
    }
}

#[test]
fn a_card_that_runs_so_already_is_not_touched() {
    let env = negotiating("pa=idle;pb=idle");
    env.set_sys("pb", "card", &fixed(100));
    let server = env.serve();
    let mut c = server.connect();
    let capture = started(c.cmd(&start_line(&["pa", "pb"])));
    assert!(matches!(c.cmd(&stop_line(&capture)), Event::Stopped(_)));
    assert_eq!(cards(&env), [AUTO.to_owned(), fixed(100)]);
    // read again at the stop, not set
    assert_eq!(env.card_log("pb"), ["supported", "current", "current"]);
}

#[test]
fn a_failed_start_puts_the_cards_back() {
    for fake in ["pa=refuse:busy;pb=idle", "pa=idle;pb=refuse:busy"] {
        let env = negotiating(fake);
        let server = env.serve();
        error_msg(server.connect().cmd(&start_line(&["pa", "pb"])), "start");
        assert_put_back(&env);
        assert_eq!(env.card_log("pa").len(), 4, "{fake}: it was set");
    }
}

#[test]
fn a_failed_port_puts_its_card_back_at_the_stop() {
    let env = negotiating("pa=idle;pb=net:B,exit_after:10");
    let server = env.serve();
    let mut c = server.connect();
    let capture = started(c.cmd(&start_line(&["pa", "pb"])));
    until("the failed port", || {
        (!c.running().errors.is_empty()).then_some(())
    });
    assert_eq!(cards(&env), [fixed(100), fixed(100)], "not while it runs");
    assert!(matches!(c.cmd(&stop_line(&capture)), Event::Stopped(_)));
    assert_put_back(&env);
}

#[test]
fn the_end_of_the_agent_puts_the_cards_back() {
    let env = negotiating("pa=idle;pb=idle");
    let mut server = env.serve();
    let capture = started(server.connect().cmd(&start_line(&["pa", "pb"])));
    assert_eq!(server.terminate().code(), Some(0));
    assert_put_back(&env);
    assert_eq!(env.files(), files_of(&capture, &["A", "B"]));
}

/// A card that cannot be put back is named by the result; the capture is whole, and the other cards are
/// put back.
#[test]
fn a_card_that_cannot_be_put_back_is_named_and_the_capture_kept() {
    let env = negotiating("pa=nopace,drops:2;pb=nopace,net:B,no_carrier");
    let mut server = env.serve();
    let mut c = server.connect();
    let capture = started(c.cmd(&start_line(&["pa", "pb"])));
    c.frames_reach(&[("pa", 2240), ("pb", 2240)]);
    env.set_sys("pa", "card.error", &libc::EIO.to_string());
    let finished = c.stop(&capture);
    let told = finished.cards.as_deref().unwrap();
    assert!(
        told.starts_with("port pa: its former setting is not back"),
        "{told}"
    );
    assert_eq!(cards(&env), [fixed(100), AUTO.to_owned()]);
    let names = [
        name_of(&capture, "A", ""),
        name_of(&capture, "B", ".failed"),
    ];
    let files = [&names[..], &[proto::note_name(&capture)]].concat();
    assert_eq!(env.files(), files);
    assert_eq!(c.status(), (Vec::new(), vec![finished.clone()]));
    // what it holds, and the port that failed too
    assert_eq!(
        (finished.frames["pa"], finished.frames["pb"]),
        (Some(2240), Some(2240))
    );
    assert_eq!(
        (finished.drops["pa"], finished.drops["pb"]),
        (Some(2), None)
    );
    assert_eq!(finished.failed_at_stop, ["pb"]);
    // the recordings can be fetched
    let sizes = names.map(|name| c.fetch(&name).len() as u64);
    assert_eq!(finished.size(), sizes.iter().sum::<u64>());
    let log = server.end_log();
    assert_in_order(&log, &["port pa: its former setting is not back"]);
}

/// A start that fails after the cards were set, and a card that then cannot be put back: the
/// refusal of the start says so in a field of its own.
#[test]
fn a_failed_start_says_when_a_card_is_not_put_back() {
    let env = negotiating("pa=no_file;pb=idle");
    let server = env.serve();
    let mut c = server.connect();
    c.send(&start_line(&["pa", "pb"]));
    until("the card set", || {
        (env.card("pa") == fixed(100)).then_some(())
    });
    env.set_sys("pa", "card.error", &libc::EIO.to_string());
    let ev = c.ev();
    let Event::Error {
        msg, cards: told, ..
    } = &ev
    else {
        panic!("{ev:?}")
    };
    assert!(msg.contains("10 s") && !msg.contains("not back"), "{msg}");
    let told = told.as_deref().unwrap();
    assert!(
        told.starts_with("port pa: its former setting is not back"),
        "{told}"
    );
    assert_eq!(cards(&env), [fixed(100), AUTO.to_owned()]);
}

/// Interface flags as sysfs shows them: off, and on.
const OFF: &str = "0x1002";
const ON: &str = "0x1003";

/// [`negotiating`] with the card of `pa` switched off and that of `pb` on.
fn half_off(fake: &str) -> Env {
    let env = negotiating(fake);
    env.set_sys("pa", "flags", OFF);
    env.set_sys("pb", "flags", ON);
    env
}

#[track_caller]
fn assert_off_again(env: &Env, way: &str) {
    assert_eq!(cards(env), [AUTO, AUTO], "{way}");
    assert_eq!((env.flags("pa"), env.flags("pb")), (OFF.into(), ON.into()));
    let switched = |port| {
        let log = env.card_log(port);
        let switches = log.into_iter().filter(|l| l == "on" || l == "off");
        switches.collect::<Vec<_>>()
    };
    assert_eq!(switched("pa"), ["on", "off"], "{way}");
    assert!(switched("pb").is_empty(), "{way}: it was on before");
}

#[test]
fn a_card_that_was_off_is_on_for_the_capture_only() {
    // a stop, and one of a failed port
    for fake in ["pa=idle;pb=idle", "pa=exit_after:10;pb=idle"] {
        let env = half_off(fake);
        let server = env.serve();
        let mut c = server.connect();
        let capture = started(c.cmd(&start_line(&["pa", "pb"])));
        assert_eq!((env.flags("pa"), env.flags("pb")), (ON.into(), ON.into()));
        assert_eq!(cards(&env), [fixed(100), fixed(100)]);
        if fake != "pa=idle;pb=idle" {
            until("the failed port", || {
                (!c.running().errors.is_empty()).then_some(())
            });
            assert_eq!(env.flags("pa"), ON, "not while the capture runs");
        }
        assert!(matches!(c.cmd(&stop_line(&capture)), Event::Stopped(_)));
        assert_off_again(&env, fake);
    }

    let env = half_off("pa=idle;pb=refuse:busy");
    let server = env.serve();
    error_msg(server.connect().cmd(&start_line(&["pa", "pb"])), "start");
    assert_off_again(&env, "a failed start");

    for sig in ENDING {
        let env = half_off("pa=idle;pb=idle");
        let mut server = env.serve();
        started(server.connect().cmd(&start_line(&["pa", "pb"])));
        server.signal(sig);
        assert_eq!(server.wait_exit(WAIT).code(), Some(0), "signal {sig}");
        assert_off_again(&env, &format!("signal {sig}"));
    }
}

#[test]
fn a_card_that_is_only_off_is_only_switched() {
    let env = negotiating("pa=idle;pb=idle");
    env.set_sys("pa", "card", &fixed(100));
    env.set_sys("pa", "flags", OFF);
    let server = env.serve();
    let mut c = server.connect();
    let capture = started(c.cmd(&start_line(&["pa"])));
    assert_eq!(env.flags("pa"), ON);
    // a flag that someone else sets meanwhile stays
    env.set_sys("pa", "flags", "0x1103");
    assert!(matches!(c.cmd(&stop_line(&capture)), Event::Stopped(_)));
    assert_eq!(env.flags("pa"), "0x1102");
    assert_eq!(
        env.card_log("pa"),
        ["supported", "current", "on", "current", "off"]
    );
}

#[test]
fn a_card_that_cannot_be_switched_on_refuses_the_start() {
    for (errno, why) in [(libc::EPERM, "CAP_NET_ADMIN"), (libc::EIO, "switching")] {
        let env = negotiating("pa=idle;pb=idle");
        for port in ["pa", "pb"] {
            env.set_sys(port, "flags", OFF);
        }
        env.set_sys("pb", "flags.error", &errno.to_string());
        let server = env.serve();
        let msg = error_msg(server.connect().cmd(&start_line(&["pa", "pb"])), "start");
        assert!(msg.contains("port pb") && msg.contains(why), "{msg}");
        assert_put_back(&env);
        assert_eq!((env.flags("pa"), env.flags("pb")), (OFF.into(), OFF.into()));
        assert!(env.files().is_empty(), "{:?}", env.files());
    }
}

#[test]
fn the_cards_enclose_the_capture() {
    let env = half_off("pb=net:B");
    let mut server = env.serve();
    let mut c = server.connect();
    let capture = started(c.cmd(&start_line(&["pa", "pb"])));
    until("the frames", || {
        let frames = c.running().frames;
        frames.values().all(|n| *n == Some(2240)).then_some(())
    });
    assert!(matches!(c.cmd(&stop_line(&capture)), Event::Stopped(_)));
    let log = server.end_log();
    for port in ["pa", "pb"] {
        assert_in_order(
            &log,
            &[
                "port pa: set to 100 Mb/s",
                "port pa: switched on",
                "port pb: set to 100 Mb/s",
                &format!("port {port}: records"),
                &format!("port {port}: the end of its recording"),
                "port clocks after the stop",
                "port pa: its former setting is back",
                "port pb: its former setting is back",
                "port pa: switched off again",
            ],
        );
    }
    assert!(env.note(&capture).clocks.is_some(), "both were read");
}

/// A `start` has a speed and no table: the card runs at that speed until the stop and is put back then, and the
/// note says which it was.
#[test]
fn a_start_without_a_table_captures_at_its_speed() {
    let env = Env::new("cap0=idle");
    env.set_sys("cap0", "card", AUTO);
    let server = env.serve();
    let mut c = server.connect();
    let line = r#"{"cmd":"start","ports":["cap0"],"speed_mbps":10}"#;
    let capture = started(c.cmd(line));
    assert_eq!(env.card("cap0"), fixed(10));
    assert!(matches!(c.cmd(&stop_line(&capture)), Event::Stopped(_)));
    assert_eq!(env.card("cap0"), AUTO);
    assert_eq!(env.note(&capture).speed_mbps, 10);
}

/// A `start` of an older client, that sends a table or says who stamps the frames, is refused by the name
/// of the key before any card is set.
#[test]
fn a_start_of_an_older_client_is_refused() {
    let env = negotiating("pa=idle;pb=idle,net:B");
    let server = env.serve();
    let mut c = server.connect();
    for (key, value) in [("stamps", "adapter"), ("table_b64", "AA==")] {
        let with = format!(r#"{{"cmd":"start","{key}":"{value}","#);
        let line = start_line(&["pa", "pb"]).replacen(r#"{"cmd":"start","#, &with, 1);
        let msg = error_msg(c.cmd(&line), "start");
        assert!(msg.contains(&format!("unknown field `{key}`")), "{msg}");
    }
    for port in ["pa", "pb"] {
        assert_eq!(env.card(port), AUTO, "{port}");
        assert!(env.card_log(port).iter().all(|l| !l.starts_with("set")));
    }
    assert!(env.files().is_empty(), "{:?}", env.files());
}

/// Waits until the frames of the only capture have grown past `n`; gives their count.
fn frames_past(c: &mut Client, port: &str, n: u64) -> u64 {
    until("more frames", || {
        let got = c.running().frames[port].unwrap();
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
        let capture = started(c.cmd(&start_line(&["pa"])));
        let n = frames_past(&mut c, "pa", 0);
        env.set_sys("pa", "card", &fixed(10));
        let n = frames_past(&mut c, "pa", n);
        if undone {
            env.set_sys("pa", "card", &fixed(100));
            frames_past(&mut c, "pa", n);
        }
        c.stop(&capture);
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
        let capture = started(c.cmd(&start_line(&["pa"])));
        if let Some(card) = &changed {
            env.set_sys("pa", "card", card);
        }
        c.stop(&capture);
        assert_eq!(env.card("pa"), fixed(100), "{changed:?}");
        let mut want = vec!["supported".to_owned(), "current".into(), "current".into()];
        if changed.is_some() {
            want.push(format!("set {}", fixed(100)));
        }
        assert_eq!(env.card_log("pa"), want, "{changed:?}");
    }
}
