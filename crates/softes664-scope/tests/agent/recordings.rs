// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The recorders' own files (`start` with `recording`): their bytes, their names by how the recorder
//! ended, what the result and `status` say of them, the configuration's sha256 and the steps.

use proto::{FileInfo, Outcome, Recorded};

use super::edge_cases::{unlimited_recorder, with_file_limit};
use super::raw::{start_pcap, tee, teed};
use super::recorder::hidden;
use super::*;

/// `line`, a `start`, with `recording`.
fn asking(line: &str) -> String {
    format!("{},\"recording\":true}}", line.strip_suffix('}').unwrap())
}

/// The name of the recorder's file of the capture `file` on the network `net`, ending in `end`.
fn name_of(file: &str, net: &str, end: &str) -> String {
    file.replace(".scope.pcapng", &format!("-{net}.pcapng{end}"))
}

fn sorted<const N: usize>(mut names: [String; N]) -> [String; N] {
    names.sort();
    names
}

/// The names `recorded` gives, in its order.
fn names(recorded: &Recorded) -> Vec<&str> {
    recorded.recording.iter().map(|f| f.name.as_str()).collect()
}

/// The names `files` gives, sorted.
fn listed(c: &mut Client) -> Vec<String> {
    let Event::Files { files } = c.cmd(r#"{"cmd":"files"}"#) else {
        panic!("no files")
    };
    let mut names: Vec<String> = files.into_iter().map(|f| f.name).collect();
    names.sort();
    names
}

/// What the last capture of the one End System says of its recordings.
fn last_recorded(c: &mut Client) -> Recorded {
    let last = c.status().1.remove(0);
    last.outcome.recorded().expect("recorded").clone()
}

/// The file of each recorder is byte for byte what it wrote, whether it ended well or gave up;
/// `status` says the same of it as `stopped`.
#[test]
fn the_files_are_the_bytes_of_the_recorders() {
    let env = teed(&[("pa", "nopace"), ("pb", "nopace,net:B,exit_after:100")]);
    let (_server, mut c) = env.client();
    let file = started_file(c.cmd(&asking(&start_line(&["pa", "pb"]))));
    c.frames_reach(&[("pa", 2240), ("pb", 100)]);
    // one recorder is gone, but the names come at the stop
    c.error();
    assert_eq!(listed(&mut c), [""; 0]);
    assert!(env.files().contains(&hidden(&file, "B")));
    let totals = c.stop(&file).totals;
    let recorded = *totals.recorded.clone().unwrap();
    let want = [name_of(&file, "A", ""), name_of(&file, "B", ".failed")];
    assert_eq!(names(&recorded), want);
    assert!(recorded.recording_missing.is_empty(), "{recorded:?}");
    for (FileInfo { name, size }, port) in recorded.recording.iter().zip(["pa", "pb"]) {
        let bytes = c.fetch(name);
        assert_eq!(bytes, fs::read(tee(&env, port)).unwrap(), "{name}");
        assert_eq!(bytes.len() as u64, *size, "{name}");
    }
    let last = c.status().1.remove(0);
    assert_eq!(last.outcome, Outcome::Done(totals));
    let [a, b] = want;
    let all = sorted([file, a.clone(), b.clone()]);
    assert_eq!(listed(&mut c), all);
    assert_eq!(env.files(), all);
    for name in [a, b] {
        assert!(matches!(c.cmd(&delete_line(&name)), Event::Deleted { .. }));
    }
}

/// Only exit status 0 makes a file whole, whatever the file looks like.
#[test]
fn the_exit_status_gives_the_name() {
    for (mode, end) in [
        ("idle,drops:3", ""),
        ("idle,cut_end", ""),
        ("idle,no_carrier", ".failed"),
        ("idle,take_back", ".failed"),
    ] {
        let env = Env::new(&format!("cap0={mode}"));
        let (_server, mut c) = env.client();
        let file = started_file(c.cmd(&asking(&start_line(&["cap0"]))));
        let recorded = c.stop(&file).totals.recorded.unwrap();
        assert_eq!(names(&recorded), [name_of(&file, "A", end)], "{mode}");
    }
}

/// A recorder that was killed leaves a file that is not whole.
#[test]
fn the_file_of_a_killed_recorder_is_failed() {
    let env = Env::new("cap0=nopace");
    let (_server, mut c) = env.client();
    let file = started_file(c.cmd(&asking(&start_line(&["cap0"]))));
    c.frames_reach(&[("cap0", 2240)]);
    kill(env.process("cap0", false));
    c.error();
    let recorded = c.stop(&file).totals.recorded.unwrap();
    assert_eq!(names(&recorded), [name_of(&file, "A", ".failed")]);
}

/// A name that somebody took during the capture is not replaced: the file stays hidden, and the
/// result says so. The next capture leaves that stem alone.
#[test]
fn a_name_taken_during_the_capture_is_not_replaced() {
    let env = Env::new("cap0=idle");
    let (_server, mut c) = env.client();
    let file = started_file(c.cmd(&asking(&start_line(&["cap0"]))));
    let taken = name_of(&file, "A", "");
    fs::write(env.captures().join(&taken), b"old").unwrap();
    let recorded = c.stop(&file).totals.recorded.unwrap();
    assert_eq!(recorded.recording, []);
    let why = &recorded.recording_missing["cap0"];
    assert!(why.contains(&taken), "{why}");
    assert_eq!(fs::read(env.captures().join(&taken)).unwrap(), b"old");
    assert!(env.files().contains(&hidden(&file, "A")));
}

/// Nothing of the recorders is left, and nothing said of them, when nobody asked for it.
#[test]
fn without_recording_nothing_is_left_or_said() {
    let env = Env::new("pa=idle;pb=idle,net:B,no_carrier");
    let (_server, mut c) = env.client();
    let file = started_file(c.cmd(&start_line(&["pa", "pb"])));
    assert_eq!(c.stop(&file).totals.recorded, None);
    assert!(c.status().1[0].outcome.recorded().is_none());
    assert_eq!(env.files(), [file]);
}

/// A capture file that fails would take the frames with it: the recorders' files are kept, though nobody
/// asked for them, and the error names them, with what went wrong at the ports. They can be listed,
/// fetched and deleted, and the next capture runs.
#[test]
fn a_capture_file_that_fails_leaves_the_recordings() {
    let mut env = Env::new("");
    let gate = env.dir.path().join("gate");
    let from = gate.display();
    env.fake_modes = format!("pa=nopace,from:{from};pb=idle,net:B,no_carrier");
    unlimited_recorder(&env);
    let socket = env.socket();
    let mut cmd = env.server_command(&socket);
    with_file_limit(&mut cmd, 256 << 10);
    let mut server = Server::spawn(cmd, &socket);
    server.serves().unwrap();
    let mut c = server.connect();
    let file = started_file(c.cmd(&start_line(&["pa", "pb"])));
    fs::write(&gate, "").unwrap();
    c.error();
    // the recorder goes on for itself, and a stop would cut what it still has to write
    let recorder = env.captures().join(hidden(&file, "A"));
    until("every frame in the recorder's file", || {
        let read = pcapng::read(&fs::read(&recorder).unwrap()).ok()?;
        (read.channels.first()?.ranges.len() == 2240).then_some(())
    });
    let error = error_msg(c.cmd(&stop_line(&file)), "stop");
    let [a, b] = [name_of(&file, "A", ""), name_of(&file, "B", ".failed")];
    for part in [
        format!("captures/{file}.failed"),
        format!("captures/{a}"),
        format!("captures/{b}"),
        "port pb: the recorder stopped: ".to_owned(),
    ] {
        assert!(error.contains(&part), "{part}: {error}");
    }
    assert_eq!(
        env.files(),
        sorted([format!("{file}.failed"), a.clone(), b.clone()])
    );
    let last = c.status().1.remove(0).outcome;
    let failed = Outcome::Failed {
        error,
        kept: None,
        recorded: None,
    };
    assert_eq!(last, failed);
    let bytes = c.fetch(&a);
    assert_eq!(pcapng::read(&bytes).unwrap().channels[0].ranges.len(), 2240);
    assert_eq!(listed(&mut c), [a.clone(), b.clone()]);
    for name in [a, b] {
        assert!(matches!(c.cmd(&delete_line(&name)), Event::Deleted { .. }));
    }
}

/// A port whose frames did not all come into the capture file, though its recorder ended well: its own
/// file is kept, and what is said of the port names it. That of the other port goes.
#[test]
fn a_recording_that_was_not_read_to_its_end_is_kept() {
    for (mode, why) in [
        ("nopace,bad_block:100", "cannot be read any more"),
        ("nopace,cut_end", "has no end"),
    ] {
        let env = Env::new(&format!("pa={mode};pb=nopace,net:B"));
        let (_server, mut c) = env.client();
        let file = started_file(c.cmd(&start_line(&["pa", "pb"])));
        if mode == "nopace,cut_end" {
            c.frames_reach(&[("pa", 2240)]);
        } else {
            // the bad block is in the file
            c.error();
        }
        let totals = c.stop(&file).totals;
        assert_eq!(totals.recorded, None, "{mode}");
        let kept = name_of(&file, "A", "");
        let said = &totals.failed["pa"];
        assert!(said.contains(why), "{said}");
        assert!(said.contains(&format!("captures/{kept}")), "{said}");
        assert_eq!(env.files(), sorted([file, kept]), "{mode}");
    }
}

/// What the recorder itself says at its end is not lost behind the failure to read its file.
#[test]
fn both_failures_of_a_port_are_said() {
    let env = Env::new("cap0=nopace,bad_block:100,no_carrier");
    let (_server, mut c) = env.client();
    let file = started_file(c.cmd(&start_line(&["cap0"])));
    c.error();
    let totals = c.stop(&file).totals;
    let why = &totals.failed["cap0"];
    for part in ["cannot be read any more", "the recorder stopped: "] {
        assert!(why.contains(part), "{part}: {why}");
    }
    assert_eq!(totals.failed_at_stop, [""; 0]);
}

/// A start that is refused leaves nothing, also when it asked for the recordings.
#[test]
fn a_refused_start_leaves_no_recording() {
    let env = Env::new("pa=nopace;pb=refuse:busy");
    let (_server, mut c) = env.client();
    error_msg(c.cmd(&asking(&start_line(&["pa", "pb"]))), "start");
    assert_eq!(env.files(), [""; 0]);
}

/// What an agent that was killed left hidden is named by the next one, whether the capture asked for
/// it or not, and also for a port that no agent has now.
#[test]
fn the_files_of_a_killed_agent_are_named_at_the_next_start() {
    let env = Env::new("cap0=nopace");
    let (mut server, mut c) = env.client();
    let file = started_file(c.cmd(&start_line(&["cap0"])));
    c.frames_reach(&[("cap0", 2240)]);
    server.signal(libc::SIGKILL);
    server.wait_exit(WAIT);
    env.recorders_end();
    assert!(env.files().contains(&hidden(&file, "A")));
    let gone = "20261225T101500Z-old.scope.pcapng";
    fs::write(env.captures().join(hidden(gone, "B")), b"abc").unwrap();
    let (_next, mut c) = env.client();
    let names = listed(&mut c);
    for name in [
        name_of(&file, "A", ".failed"),
        name_of(gone, "B", ".failed"),
    ] {
        assert!(names.contains(&name), "{name}: {names:?}");
    }
    assert!(env.files().iter().all(|f| !f.starts_with('.')));
}

/// The capture that an agent was killed in is cut, and no file of it passes for a whole one: the next
/// agent sets its own file and its pcaps aside, and says so of the last capture of the End System. A
/// capture that had ended is not touched, nor is one of which nothing says that it was cut.
#[test]
fn a_capture_cut_by_the_end_of_its_agent_is_set_aside_at_the_next_start() {
    let env = Env::new("pa=nopace;pb=nopace,net:B");
    let (mut server, mut c) = env.client();
    let whole = started_file(c.cmd(&start_pcap(&["pa", "pb"])));
    c.stop(&whole);
    let cut = started_file(c.cmd(&start_pcap(&["pa", "pb"])));
    c.frames_reach(&[("pa", 2240), ("pb", 2240)]);
    server.signal(libc::SIGKILL);
    server.wait_exit(WAIT);
    env.recorders_end();
    // as the first one, but without its end
    let old = "20261211T101500Z-old.scope.pcapng";
    let bytes = fs::read(env.captures().join(&cut)).unwrap();
    fs::write(env.captures().join(old), &bytes).unwrap();

    let (_next, mut c) = env.client();
    let pcap = |file: &str, net: &str| file.replace(".scope.pcapng", &format!("-{net}.pcap"));
    let mut fetched = vec![old.to_owned(), whole.clone()];
    fetched.extend(["A", "B"].map(|net| pcap(&whole, net)));
    fetched.extend(["A", "B"].map(|net| name_of(&cut, net, ".failed")));
    fetched.sort();
    assert_eq!(listed(&mut c), fetched);
    let aside = [cut.clone(), pcap(&cut, "A"), pcap(&cut, "B")];
    let aside = aside.map(|name| format!("{name}.failed"));
    for name in &aside {
        assert!(env.files().contains(name), "{name}: {:?}", env.files());
    }
    assert_eq!(fs::read(env.captures().join(&aside[0])).unwrap(), bytes);
    let last = c.status().1;
    let [last] = &last[..] else {
        panic!("{last:?}")
    };
    assert_eq!((&last.file, last.end_system.as_str()), (&cut, "es-2"));
    let proto::Outcome::Failed { error, kept, .. } = &last.outcome else {
        panic!("{last:?}")
    };
    assert_eq!(*kept, None);
    for name in aside.iter().chain([&name_of(&cut, "A", ".failed")]) {
        assert!(error.contains(&format!("captures/{name}")), "{error}");
    }
}

/// A cut capture that cannot be set aside, here since a name is taken, still passes for nothing: no file
/// of it is listed, fetched or deleted, the last capture of the End System says why, and the next start
/// tries again.
#[test]
fn a_cut_capture_that_cannot_be_set_aside_is_not_offered() {
    let env = Env::new("pa=nopace;pb=nopace,net:B");
    let (mut server, mut c) = env.client();
    let file = started_file(c.cmd(&start_pcap(&["pa", "pb"])));
    c.frames_reach(&[("pa", 2240), ("pb", 2240)]);
    server.signal(libc::SIGKILL);
    server.wait_exit(WAIT);
    env.recorders_end();
    let taken = env.captures().join(format!("{file}.failed"));
    fs::write(&taken, "of somebody").unwrap();
    let left = env.files();
    let other = "20261211T101500Z-old.scope.pcapng";
    fs::write(env.captures().join(other), "x").unwrap();

    let (mut next, mut c) = env.client();
    assert_eq!(listed(&mut c), [other]);
    let pcap = file.replace(".scope.pcapng", "-A.pcap");
    for name in [&file, &pcap] {
        for (cmd, line) in [("fetch", fetch_line(name)), ("delete", delete_line(name))] {
            let why = error_msg(c.cmd(&line), cmd);
            assert!(why.contains("could not be set aside"), "{why}");
        }
    }
    let last = c.status().1.remove(0);
    let proto::Outcome::Failed { error, kept, .. } = &last.outcome else {
        panic!("{last:?}")
    };
    assert_eq!((&last.file, kept), (&file, &None));
    assert!(error.contains("could not be set aside"), "{error}");
    fs::remove_file(env.captures().join(other)).unwrap();
    assert_eq!(env.files(), left);

    fs::remove_file(taken).unwrap();
    assert_eq!(next.terminate().code(), Some(0));
    let (_third, mut c) = env.client();
    assert_eq!(
        listed(&mut c),
        ["A", "B"].map(|net| name_of(&file, net, ".failed"))
    );
    assert!(env.files().contains(&format!("{pcap}.failed")));
}

/// A recorder that no signal ends: its file is left alone, and named once the recorder is gone. Nobody
/// saw how it ended.
#[test]
fn a_recorder_that_goes_on_has_its_file_named_after_its_end() {
    let env = Env::new("cap0=idle,stuck");
    let server = env.serve_within(&[("SCOPE_TEST_KILL_MS", 300)]);
    let mut c = server.connect();
    let file = started_file(c.cmd(&asking(&start_line(&["cap0"]))));
    kill(env.process("cap0", true));
    error_msg(c.cmd(&stop_line(&file)), "stop");
    assert_eq!(last_recorded(&mut c).recording, []);
    assert!(env.files().contains(&hidden(&file, "A")));
    kill(env.holder("cap0"));
    env.recorders_end();
    let recorded = last_recorded(&mut c);
    let name = name_of(&file, "A", ".failed");
    assert_eq!(names(&recorded), [name.as_str()]);
    assert_eq!(recorded.recording_missing, [].into());
    assert!(recorded.steps.cards_back.is_some(), "{recorded:?}");
    assert_eq!(listed(&mut c), [name]);
}

/// The recordings are kept and said whatever else failed: the capture's own file, a card, both.
#[test]
fn what_else_fails_does_not_touch_the_recordings() {
    for (disk, card) in [(true, false), (false, true), (true, true)] {
        let what = format!("disk {disk}, card {card}");
        let mut env = Env::new("");
        let gate = env.dir.path().join("gate");
        env.fake_modes = format!("cap0=nopace,from:{}", gate.display());
        env.set_sys("cap0", "card", AUTO);
        unlimited_recorder(&env);
        let socket = env.socket();
        let mut cmd = env.server_command(&socket);
        if disk {
            with_file_limit(&mut cmd, 256 << 10);
        }
        let mut server = Server::spawn(cmd, &socket);
        server.serves().unwrap();
        let mut c = server.connect();
        let file = started_file(c.cmd(&asking(&start_pcap(&["cap0"]))));
        fs::write(&gate, "").unwrap();
        if disk {
            c.error();
        } else {
            c.frames_reach(&[("cap0", 2240)]);
        }
        if card {
            env.set_sys("cap0", "card.error", &libc::EIO.to_string());
        }
        let error = error_msg(c.cmd(&stop_line(&file)), "stop");
        let last = c.status().1.remove(0);
        let Outcome::Failed { error: said, .. } = &last.outcome else {
            panic!("{what}: {last:?}")
        };
        assert_eq!(*said, error, "{what}");
        assert_eq!(last.outcome.totals().is_some(), !disk, "{what}");
        let recorded = last.outcome.recorded().expect(&what);
        let name = name_of(&file, "A", "");
        assert_eq!(names(recorded), [name.as_str()], "{what}");
        assert_eq!(recorded.steps.cards_back.is_none(), card, "{what}");
        let size = fs::metadata(env.captures().join(&name)).unwrap().len();
        assert_eq!(recorded.recording[0].size, size, "{what}");
        assert_eq!(c.fetch(&name).len() as u64, size, "{what}");
    }
}

/// The sha256 is that of the bytes the agent read at its start.
#[test]
fn the_configurations_sha256_is_that_of_the_start_of_the_agent() {
    let env = Env::new("cap0=idle");
    let (_server, mut c) = env.client();
    let config = env.dir.path().join("agent.toml");
    let read = fs::read(&config).unwrap();
    fs::write(&config, "changed").unwrap();
    let file = started_file(c.cmd(&asking(&start_line(&["cap0"]))));
    let recorded = c.stop(&file).totals.recorded.unwrap();
    assert_eq!(recorded.agent_toml_sha256, sha256_hex(&read));
}

/// The steps are there for each port and in their order; the one form of the times sorts by itself.
#[test]
fn the_steps_have_their_times() {
    let env = Env::new("pa=idle;pb=nopace,net:B,exit_after:10");
    for port in ["pa", "pb"] {
        env.set_sys(port, "card", AUTO);
    }
    let (_server, mut c) = env.client();
    let file = started_file(c.cmd(&asking(&start_line(&["pa", "pb"]))));
    c.error();
    // the recorder of pb is gone well before the stop
    std::thread::sleep(Duration::from_millis(50));
    let steps = c.stop(&file).totals.recorded.unwrap().steps;
    let ports = |m: &std::collections::BTreeMap<String, String>| -> Vec<String> {
        m.keys().cloned().collect()
    };
    assert_eq!(ports(&steps.started), ["pa", "pb"]);
    assert_eq!(ports(&steps.ended), ["pa", "pb"]);
    let back = steps.cards_back.as_ref().unwrap();
    for port in ["pa", "pb"] {
        let order = [
            &steps.cards_set,
            &steps.started[port],
            &steps.ended[port],
            back,
        ];
        assert!(order.is_sorted(), "{port}: {steps:?}");
    }
    assert!(steps.ended["pb"] < steps.ended["pa"], "{steps:?}");
    assert_eq!(last_recorded(&mut c).steps, steps);
    // one port alone
    let file = started_file(c.cmd(&asking(&start_line(&["cap0"]))));
    let steps = c.stop(&file).totals.recorded.unwrap().steps;
    assert_eq!(ports(&steps.started), ["cap0"]);
    assert_eq!(ports(&steps.ended), ["cap0"]);
}
