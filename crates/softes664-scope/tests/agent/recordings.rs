// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The recordings: their bytes, their names by how the recorder ended, what the result and `status` say of
//! them.

use proto::{FileInfo, note_name};
use softes664_capture_agent::ends::Abort;

use super::recorder::hidden;
use super::*;

/// Where the stand-in recorder of `port` keeps a copy of its file.
fn tee(env: &Env, port: &str) -> PathBuf {
    env.dir.path().join(format!("{port}.out"))
}

/// An env whose stand-in recorder has the modes of each port of `modes` and keeps a copy of its file
/// ([`tee`]).
fn teed(modes: &[(&str, &str)]) -> Env {
    let mut env = Env::new("");
    let modes: Vec<String> = modes
        .iter()
        .map(|(port, m)| format!("{port}={m},tee:{}", tee(&env, port).display()))
        .collect();
    env.fake_modes = modes.join(";");
    env
}

/// The names `finished` gives its recordings, in its order.
fn names(finished: &Finished) -> Vec<&str> {
    finished
        .recordings
        .iter()
        .map(|f| f.name.as_str())
        .collect()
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

/// The file of each recorder is byte for byte what it wrote, whether it ended well or gave up;
/// `status` says the same of it as `stopped`.
#[test]
fn the_files_are_the_bytes_of_the_recorders() {
    let env = teed(&[("pa", "nopace"), ("pb", "nopace,net:B,exit_after:100")]);
    let (_server, mut c) = env.client();
    let capture = started(c.cmd(&start_line(&["pa", "pb"])));
    c.frames_reach(&[("pa", 2240), ("pb", 100)]);
    // one recorder is gone, but the names come at the stop
    c.error();
    assert_eq!(listed(&mut c), [""; 0]);
    assert!(env.files().contains(&hidden(&capture, "B")));
    let finished = c.stop(&capture);
    let want = [
        name_of(&capture, "A", ""),
        name_of(&capture, "B", ".failed"),
    ];
    assert_eq!(names(&finished), want);
    assert!(finished.missing.is_empty(), "{finished:?}");
    for (FileInfo { name, size }, port) in finished.recordings.iter().zip(["pa", "pb"]) {
        let bytes = c.fetch(name);
        assert_eq!(bytes, fs::read(tee(&env, port)).unwrap(), "{name}");
        assert_eq!(bytes.len() as u64, *size, "{name}");
    }
    assert_eq!(c.status().1, [finished]);
    let [a, b] = want;
    let all = [a.clone(), b.clone(), note_name(&capture)];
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
        let capture = started(c.cmd(&start_line(&["cap0"])));
        let finished = c.stop(&capture);
        assert_eq!(names(&finished), [name_of(&capture, "A", end)], "{mode}");
    }
}

/// A recorder that was killed leaves a file that is not whole.
#[test]
fn the_file_of_a_killed_recorder_is_failed() {
    let env = Env::new("cap0=nopace");
    let (_server, mut c) = env.client();
    let capture = started(c.cmd(&start_line(&["cap0"])));
    c.frames_reach(&[("cap0", 2240)]);
    kill(env.process("cap0", false));
    c.error();
    let finished = c.stop(&capture);
    assert_eq!(names(&finished), [name_of(&capture, "A", ".failed")]);
}

/// A name that somebody took during the capture is not replaced: the file stays hidden, and the
/// result says so. The next capture leaves that stem alone.
#[test]
fn a_name_taken_during_the_capture_is_not_replaced() {
    let env = Env::new("cap0=idle");
    let (_server, mut c) = env.client();
    let capture = started(c.cmd(&start_line(&["cap0"])));
    let taken = name_of(&capture, "A", "");
    fs::write(env.captures().join(&taken), b"old").unwrap();
    let finished = c.stop(&capture);
    assert_eq!(finished.recordings, []);
    let why = &finished.missing["cap0"];
    assert!(why.contains(&taken), "{why}");
    assert_eq!(fs::read(env.captures().join(&taken)).unwrap(), b"old");
    assert!(env.files().contains(&hidden(&capture, "A")));
}

/// Reading along gives only the counts: a file that cannot be read to its end keeps the name that its
/// recorder's exit status gives it.
#[test]
fn a_recording_that_was_not_read_to_its_end_has_its_name() {
    for (mode, cut) in [("nopace,bad_block:100", false), ("nopace,cut_end", true)] {
        let env = Env::new(&format!("pa={mode};pb=nopace,net:B"));
        let (_server, mut c) = env.client();
        let capture = started(c.cmd(&start_line(&["pa", "pb"])));
        if cut {
            c.frames_reach(&[("pa", 2240)]);
        } else {
            // the bad block is in the file
            let msg = c.error();
            assert!(msg.contains("cannot be read any more"), "{msg}");
        }
        let finished = c.stop(&capture);
        // a file without an end is the recorder's failure, one that cannot be read is not
        let failed = finished.failed.get("pa");
        assert_eq!(
            failed.is_some_and(|f| f.contains("has no end")),
            cut,
            "{finished:?}"
        );
        assert_eq!(failed.is_some(), cut, "{finished:?}");
        assert_eq!(finished.drops["pa"], None, "{mode}");
        assert_eq!(finished.frames["pa"], cut.then_some(2240), "{mode}");
        let want = [name_of(&capture, "A", ""), name_of(&capture, "B", "")];
        assert_eq!(names(&finished), want, "{mode}");
        assert_eq!(env.files(), files_of(&capture, &["A", "B"]), "{mode}");
    }
}

/// What the recorder itself says at its end is not lost behind the failure to read its file, which is no
/// failure of the port.
#[test]
fn a_recorder_that_fails_after_its_reader_is_a_failed_port() {
    let env = Env::new("cap0=nopace,bad_block:100,no_carrier");
    let (_server, mut c) = env.client();
    let capture = started(c.cmd(&start_line(&["cap0"])));
    let msg = c.error();
    assert!(msg.contains("cannot be read any more"), "{msg}");
    let finished = c.stop(&capture);
    let why = format!("the recorder stopped: {}", Abort::NoCarrierAtEnd);
    assert_eq!(finished.failed["cap0"], why);
    assert_eq!(finished.failed_at_stop, ["cap0"]);
    assert_eq!(
        (finished.frames["cap0"], finished.drops["cap0"]),
        (None, None)
    );
}

/// Nobody could say that a port records whose file cannot be read before its first two blocks are there:
/// the start fails at once, with the reader's cause.
#[test]
fn a_file_that_cannot_be_read_from_the_start_refuses_it() {
    let env = Env::new("pa=idle,bad_start;pb=idle,net:B");
    let (_server, mut c) = env.client();
    let msg = error_msg(c.cmd(&start_line(&["pa", "pb"])), "start");
    assert!(
        msg.starts_with("port pa: the recorder's file cannot be read any more"),
        "{msg}"
    );
    assert_eq!(env.recorders(), []);
    assert_eq!(env.files(), [""; 0]);
}

#[test]
fn a_refused_start_leaves_no_recording() {
    let env = Env::new("pa=nopace;pb=refuse:busy");
    let (_server, mut c) = env.client();
    error_msg(c.cmd(&start_line(&["pa", "pb"])), "start");
    assert_eq!(env.files(), [""; 0]);
}

/// What an agent that was killed left hidden is named by the next one, also for a port that no agent has now.
#[test]
fn the_files_of_a_killed_agent_are_named_at_the_next_start() {
    let env = Env::new("cap0=nopace");
    let (mut server, mut c) = env.client();
    let capture = started(c.cmd(&start_line(&["cap0"])));
    c.frames_reach(&[("cap0", 2240)]);
    server.signal(libc::SIGKILL);
    server.wait_exit(WAIT);
    env.recorders_end();
    assert!(env.files().contains(&hidden(&capture, "A")));
    let gone = "20261225T101500Z-old";
    fs::write(env.captures().join(hidden(gone, "B")), b"abc").unwrap();
    let (_next, mut c) = env.client();
    let names = listed(&mut c);
    for name in [
        name_of(&capture, "A", ".failed"),
        name_of(gone, "B", ".failed"),
    ] {
        assert!(names.contains(&name), "{name}: {names:?}");
    }
    assert!(env.files().iter().all(|f| !f.starts_with('.')));
    assert_eq!(env.frames(&capture, "A"), tx_100_frames());
}

/// What a former agent left whose name is taken stays hidden, and the log says so.
#[test]
fn a_file_of_a_killed_agent_whose_name_is_taken_stays_hidden() {
    let env = Env::new("");
    fs::create_dir_all(env.captures()).unwrap();
    let (left, taken) = (hidden("s-es", "A"), name_of("s-es", "A", ".failed"));
    fs::write(env.captures().join(&left), b"new").unwrap();
    fs::write(env.captures().join(&taken), b"old").unwrap();
    let mut server = env.spawn_within(&[]);
    server.says(&format!(
        "{left} of a former agent keeps its name, not {taken}: "
    ));
    server.serves().unwrap();
    assert_eq!(listed(&mut server.connect()), [taken.as_str()]);
    assert_eq!(env.files(), [left.as_str(), &taken]);
    assert_eq!(fs::read(env.captures().join(&taken)).unwrap(), b"old");
}

/// A recorder that no signal ends: its file is left alone, and named once the recorder is gone. Nobody
/// saw how it ended.
#[test]
fn a_recorder_that_goes_on_has_its_file_named_after_its_end() {
    let env = Env::new("cap0=idle,stuck");
    let server = env.serve_within(&[("SCOPE_TEST_KILL_MS", 300)]);
    let mut c = server.connect();
    let capture = started(c.cmd(&start_line(&["cap0"])));
    kill(env.process("cap0", true));
    let waiting = c.stop(&capture);
    assert!(waiting.waits.is_some() && waiting.recordings.is_empty());
    assert!(env.files().contains(&hidden(&capture, "A")));
    kill(env.holder("cap0"));
    env.recorders_end();
    let finished = c.status().1.remove(0);
    let name = name_of(&capture, "A", ".failed");
    assert_eq!(names(&finished), [name.as_str()]);
    assert_eq!(finished.missing, [].into());
    assert_eq!((finished.waits, finished.cards), (None, None));
    assert_eq!(listed(&mut c), [name, note_name(&capture)]);
}

/// A card that cannot be put back does not touch the recording.
#[test]
fn a_card_that_is_not_put_back_leaves_the_recording() {
    let env = Env::new("cap0=nopace");
    env.set_sys("cap0", "card", AUTO);
    let (_server, mut c) = env.client();
    let capture = started(c.cmd(&start_line(&["cap0"])));
    c.frames_reach(&[("cap0", 2240)]);
    env.set_sys("cap0", "card.error", &libc::EIO.to_string());
    let finished = c.stop(&capture);
    assert!(finished.cards.is_some());
    assert_eq!(c.status().1, std::slice::from_ref(&finished));
    assert_eq!(finished.frames["cap0"], Some(2240));
    let name = name_of(&capture, "A", "");
    assert_eq!(names(&finished), [name.as_str()]);
    assert_eq!(c.fetch(&name).len() as u64, finished.size());
    assert_eq!(env.frames(&capture, "A"), tx_100_frames());
}
