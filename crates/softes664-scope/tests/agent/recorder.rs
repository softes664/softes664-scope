// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The recorder of each port: how it is started, refuses, gives up and ends, and its file.

use softes664_capture_agent::ends::{Abort, Refusal};

use super::*;

/// The hidden name of the recording of the capture `capture` on the network `net`.
pub(super) fn hidden(capture: &str, net: &str) -> String {
    format!(".{capture}-{net}.rec")
}

/// Ports `pa` and `pb`, whose cards negotiate their speed, with recorders in the modes `fake`.
fn negotiating(fake: &str) -> Env {
    let env = Env::new(fake);
    for port in ["pa", "pb"] {
        env.set_sys(port, "card", AUTO);
    }
    env
}

/// The refused start of `pa` and `pb` has left nothing: no recorder, no file, no card that is set.
#[track_caller]
fn assert_given_up(env: &Env, what: &str) {
    assert_eq!(env.recorders(), [], "{what}");
    assert_eq!(env.files(), [""; 0], "{what}");
    assert_eq!([env.card("pa"), env.card("pb")], [AUTO, AUTO], "{what}");
}

#[test]
fn it_is_started_with_every_argument() {
    let env = Env::new("pa=idle;pb=idle,net:B");
    let (_server, mut c) = env.client();
    let capture = started(c.cmd(&start_line(&["pa", "pb"])));
    let lines: Vec<String> = env.recorders().into_iter().map(|(_, line)| line).collect();
    assert_eq!(lines.len(), 4, "a guard and a recorder each: {lines:?}");
    for (port, net) in [("pa", "A"), ("pb", "B")] {
        let args = format!(
            "{} --interface {port} --config {} --output {} --mode adapter",
            env.recorder_path().display(),
            env.dir.path().join("recorder.conf").display(),
            env.captures().join(hidden(&capture, net)).display()
        );
        let with = lines.iter().filter(|l| l.ends_with(&args));
        assert_eq!(with.count(), 2, "{args}: {lines:?}");
    }
    c.stop(&capture);
    assert_eq!(env.files(), files_of(&capture, &["A", "B"]));
}

/// The cause word for word, also when the recorder had made its empty file, which the agent had
/// opened by then.
#[test]
fn a_refusal_gives_its_cause_word_for_word() {
    for mode in ["refuse", "refuse_late"] {
        let env = negotiating(&format!("pa={mode}:no such luck: 1;pb=idle,net:B"));
        let (mut server, mut c) = env.client();
        let msg = error_msg(c.cmd(&start_line(&["pa", "pb"])), "start");
        assert_eq!(msg, "port pa: the recorder refused: no such luck: 1");
        assert_given_up(&env, mode);
        let log = server.end_log();
        assert_in_order(&log, &["not started, port pa cannot record"]);
    }
}

/// An empty file is no start.
#[test]
fn an_empty_file_is_waited_for_and_given_up() {
    let env = negotiating("pa=idle;pb=empty_file");
    let server = env.serve_within(&[("SCOPE_TEST_START_MS", 1000)]);
    let t0 = Instant::now();
    let msg = error_msg(server.connect().cmd(&start_line(&["pa", "pb"])), "start");
    assert!(t0.elapsed() >= Duration::from_secs(1), "{:?}", t0.elapsed());
    assert!(
        msg.starts_with("port pb: the recorder did not begin to record within 1 s"),
        "{msg}"
    );
    assert_given_up(&env, "an empty file");
}

/// The second port is refused: the recorder of the first is ended wherever it is, has no error of
/// its own, and its file is not touched before its end.
#[test]
fn a_refused_port_ends_the_recorder_of_the_other() {
    for first in [
        "setup_ms:10000",
        "early_signal:10000",
        "nopace",
        "idle,stop_ms:500",
    ] {
        let env = negotiating(&format!("pa={first};pb=refuse_late:busy"));
        let (mut server, mut c) = env.client();
        let t0 = Instant::now();
        let msg = error_msg(c.cmd(&start_line(&["pa", "pb"])), "start");
        assert_eq!(msg, "port pb: the recorder refused: busy", "{first}");
        // none had to be killed
        assert!(t0.elapsed() < KILL, "{:?}", t0.elapsed());
        assert_given_up(&env, first);
        let log = server.end_log();
        assert!(log.iter().all(|l| !l.contains("aborted")), "{log:#?}");
    }
}

/// The exit status alone says how it ended; a line of another form is shown whole.
#[test]
fn every_end_has_its_words() {
    for (line, said) in [
        ("line:2:odd", "the recorder refused: odd"),
        ("line:1:odd", "the recorder stopped: odd"),
        (
            "line:101:odd",
            "the recorder ended with exit status 101: odd",
        ),
        ("line:143:odd", "the recorder ended with signal 15: odd"),
        ("line:0:odd", "the recorder ended with exit status 0: odd"),
    ] {
        // before it records
        let env = negotiating(&format!("pa={line}"));
        let (_server, mut c) = env.client();
        let msg = error_msg(c.cmd(&start_line(&["pa"])), "start");
        assert_eq!(msg, format!("port pa: {said}"));
        assert_given_up(&env, line);
        // while it does
        let env = Env::new(&format!("pa=nopace,exit_after:3,{line}"));
        let (_server, mut c) = env.client();
        let capture = started(c.cmd(&start_line(&["pa"])));
        assert_eq!(c.error(), format!("port pa: {said}"));
        let finished = c.stop(&capture);
        assert_eq!(finished.failed["pa"], said);
        assert_eq!(finished.failed_at_stop, [""; 0], "it ended before");
        assert_eq!(
            (finished.frames["pa"], finished.drops["pa"]),
            (Some(3), None)
        );
    }
}

/// Two End Systems at once. While they are recorded a finished capture is listed, fetched and
/// deleted; the recordings of the others stay under their hidden names until the recorders have ended, who
/// would end with an error otherwise.
#[test]
fn the_recorders_files_are_hidden_until_they_have_ended() {
    let env = Env::new("cap0=nopace,stop_ms:300;pa=nopace,stop_ms:300;pb=nopace,net:B");
    let (_server, mut c) = env.client();
    let old = started(c.cmd(&start_line(&["cap0"])));
    c.stop(&old);
    let one = started(c.cmd(&start_line(&["cap0"])));
    let two = started(c.cmd(&start_line(&["pa", "pb"])));
    let ended = files_of(&old, &["A"]);
    let mut all = vec![hidden(&one, "A"), hidden(&two, "A"), hidden(&two, "B")];
    all.sort();
    all.extend(ended.clone());
    assert_eq!(env.files(), all);
    let Event::Files { files } = c.cmd(r#"{"cmd":"files"}"#) else {
        panic!("no files")
    };
    let names: Vec<&str> = files.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, ended);
    for cmd in ["fetch", "delete"] {
        let line = format!(r#"{{"cmd":"{cmd}","file":"{}"}}"#, hidden(&one, "A"));
        let msg = error_msg(c.cmd(&line), cmd);
        assert!(msg.contains("bad file name"), "{cmd}: {msg}");
    }
    for file in ended {
        let bytes = fs::read(env.captures().join(&file)).unwrap();
        assert!(c.fetch(&file) == bytes, "not {file}");
        assert_eq!(c.cmd(&delete_line(&file)), Event::Deleted { file });
    }
    for capture in [&one, &two] {
        let finished = c.stop(capture);
        assert!(finished.failed.is_empty(), "{finished:?}");
        for port in finished.frames.keys() {
            assert_eq!(
                (finished.frames[port], finished.drops[port]),
                (Some(2240), Some(0))
            );
        }
    }
    let mut left = [files_of(&one, &["A"]), files_of(&two, &["A", "B"])].concat();
    left.sort();
    assert_eq!(env.files(), left);
}

/// The recorder's file cannot be read any more, the recorder goes on: said at once, and the stop
/// gives the recorder its time. The other port has its frames.
#[test]
fn a_file_that_cannot_be_read_is_an_error_at_once() {
    let env = Env::new("pa=speed:1,bad_block:5,stop_ms:700;pb=nopace,net:B,drops:2");
    let (_server, mut c) = env.client();
    let capture = started(c.cmd(&start_line(&["pa", "pb"])));
    let msg = c.error();
    assert!(
        msg.starts_with("port pa: the recorder's file cannot be read any more"),
        "{msg}"
    );
    assert_eq!(env.recorders().len(), 4, "all of them run");
    c.frames_reach(&[("pb", 2240)]);
    assert_eq!(c.running().frames["pa"], None, "not all are counted");
    let t0 = Instant::now();
    let finished = c.stop(&capture);
    let took = t0.elapsed();
    assert!(took >= Duration::from_millis(700), "{took:?}");
    assert_eq!(
        (finished.frames["pa"], finished.frames["pb"]),
        (None, Some(2240))
    );
    assert_eq!(
        (finished.drops["pa"], finished.drops["pb"]),
        (None, Some(2))
    );
    // the recorder ended well: only its numbers are not known
    assert_eq!(finished.failed, [].into());
    assert_eq!(env.files(), files_of(&capture, &["A", "B"]));
}

/// The ends that come at the stop, with every frame before them kept. The drops count only when the
/// recorder has ended well.
#[test]
fn what_comes_at_the_stop_is_kept_and_judged() {
    for (modes, frames, ends_well) in [
        ("nopace,no_carrier", 2240, false),
        ("nopace,take_back", 2240, false),
        ("nopace,cut_end", 2240, false),
        ("nopace,burst:5000", 7240, true),
        ("nopace,cut_writes,burst:500,stop_ms:1200", 2740, true),
        ("idle,stop_ms:1200", 0, true),
    ] {
        let env = Env::new(&format!("cap0={modes},drops:3,ifdrops:1"));
        let (_server, mut c) = env.client();
        let capture = started(c.cmd(&start_line(&["cap0"])));
        if frames > 0 {
            c.frames_reach(&[("cap0", 2240)]);
        }
        let finished = c.stop(&capture);
        assert_eq!(finished.frames["cap0"], Some(frames), "{modes}");
        assert_eq!(finished.drops["cap0"], ends_well.then_some(4), "{modes}");
        let failed: Vec<&str> = finished.failed.keys().map(String::as_str).collect();
        let at_stop: &[&str] = if ends_well { &[] } else { &["cap0"] };
        assert_eq!(failed, at_stop, "{modes}: {finished:?}");
        assert_eq!(finished.failed_at_stop, at_stop, "{modes}: {finished:?}");
        assert_eq!(env.frames(&capture, "A").0.len() as u64, frames, "{modes}");
        // the exit status gives the name, not the end of the file
        let well = ends_well || modes == "nopace,cut_end";
        let name = name_of(&capture, "A", if well { "" } else { ".failed" });
        assert_eq!(env.files(), [name, proto::note_name(&capture)], "{modes}");
    }
}

/// A recorder that ends well, its file without an end: the frames before are there and counted, and the
/// port has failed at the stop.
#[test]
fn a_recording_without_its_end_names_the_port() {
    let env = Env::new("cap0=nopace,cut_end");
    let (_server, mut c) = env.client();
    let capture = started(c.cmd(&start_line(&["cap0"])));
    c.frames_reach(&[("cap0", 2240)]);
    let finished = c.stop(&capture);
    assert_eq!(
        (finished.frames["cap0"], finished.drops["cap0"]),
        (Some(2240), None)
    );
    assert!(
        finished.failed["cap0"].contains("has no end"),
        "{finished:?}"
    );
    assert_eq!(finished.failed_at_stop, ["cap0"]);
    assert_eq!(env.frames(&capture, "A"), tx_100_frames());
    assert_eq!(
        env.run(&capture, "A", &table()).channels[0].frames.len(),
        2240
    );
}

/// Recorders that end badly at the stop: the stop says so, with their causes and without drops.
#[test]
fn a_recorder_that_ends_badly_at_the_stop_is_a_failed_port() {
    let env = Env::new("pa=idle,no_carrier;pb=idle,net:B,drops:2");
    let (_server, mut c) = env.client();
    let capture = started(c.cmd(&start_line(&["pa", "pb"])));
    let finished = c.stop(&capture);
    assert_eq!(
        (finished.drops["pa"], finished.drops["pb"]),
        (None, Some(2))
    );
    let failed: Vec<&String> = finished.failed.keys().collect();
    assert_eq!(failed, ["pa"]);
    let why = format!("the recorder stopped: {}", Abort::NoCarrierAtEnd);
    assert_eq!(finished.failed["pa"], why);
}

/// One port ends during the capture, the other fails at the stop: both have failed, and only the
/// second is said to have done so at the stop, in the answer and in `last`.
#[test]
fn a_port_that_failed_only_at_the_stop_is_marked() {
    let env = Env::new("pa=nopace,exit_after:5;pb=idle,net:B,no_carrier");
    let (_server, mut c) = env.client();
    let capture = started(c.cmd(&start_line(&["pa", "pb"])));
    c.error();
    let finished = c.stop(&capture);
    let failed: Vec<&String> = finished.failed.keys().collect();
    assert_eq!(failed, ["pa", "pb"]);
    assert_eq!(finished.failed_at_stop, ["pb"]);
    assert_eq!(c.status().1, [finished]);
}

/// The recorder itself, not its stand-in: it refuses the interface, which is none of this computer
/// (and records on Linux alone), with the same cause as without the agent.
#[test]
fn the_real_recorder_answers_a_start_with_its_line() {
    let env = negotiating("");
    let bin = Path::new(env!("CARGO_BIN_EXE_softes664-scope"));
    let program = bin.with_file_name("softes664-capture-agent");
    assert!(
        program.exists(),
        "{} not built: run tools/test-agent.sh",
        program.display()
    );
    std::os::unix::fs::symlink(&program, env.recorder_path()).unwrap();
    let (_server, mut c) = env.client();
    let msg = error_msg(c.cmd(&start_line(&["pa"])), "start");
    assert_given_up(&env, "the real recorder");

    let alone = Command::new(&program)
        .args(["--interface", "pa", "--mode", "adapter", "--config"])
        .arg(env.dir.path().join("recorder.conf"))
        .arg("--output")
        .arg(env.dir.path().join("rec"))
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert_eq!(alone.status.code(), Some(2));
    let line = String::from_utf8(alone.stderr).unwrap();
    let (_, cause) = line.trim_end().split_once(": refused: ").unwrap();
    assert_eq!(msg, format!("port pa: the recorder refused: {cause}"));
    if cfg!(not(target_os = "linux")) {
        assert_eq!(cause, Refusal::NoRecorder.to_string());
    }
}
