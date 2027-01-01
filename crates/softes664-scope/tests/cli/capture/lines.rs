// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! `capture --run-before` and `--run-after`: the order of the two commands and the capture, and the status.
//! The commands run in the folder of the env.

use super::*;
use crate::reserve::{kill, until_file};

/// [`capture`] with the commands that are not empty.
fn with_lines(env: &CaptureEnv, before: &str, after: &str) -> std::process::Command {
    let mut cmd = capture(env, &env.unix());
    for (option, line) in [("--run-before", before), ("--run-after", after)] {
        if !line.is_empty() {
            cmd.args([option, line]);
        }
    }
    cmd.current_dir(env.path(""));
    cmd
}

/// The last line of stderr, without the name of the program.
#[track_caller]
fn last_words(r: &Ended) -> &str {
    let last = r.stderr.lines().last().expect("a line");
    let words = last.strip_prefix("softes664-scope capture: ");
    words.unwrap_or_else(|| panic!("{}", r.stderr))
}

/// Nothing is captured or reserved, and the agent has seen no capture.
#[track_caller]
fn assert_no_capture(env: &CaptureEnv) {
    let status = Client::connect(env).cmd(r#"{"cmd":"status"}"#);
    for list in ["captures", "last", "reservations"] {
        assert_eq!(status[list], json!([]), "{status}");
    }
    assert_eq!(env.outputs(), [""; 0]);
}

fn read(env: &CaptureEnv, file: &str) -> String {
    fs::read_to_string(env.path(file)).unwrap_or_default()
}

/// Lists the recordings: while a recorder writes one, its name is hidden and ends in `.rec`.
const LIST: &str = "ls -A home/captures";

/// The recorder takes 1 s to end. The second command starts after that, and one SIGTERM does not reach it.
#[test]
fn the_capture_runs_between_the_two_commands() {
    for by_size in [true, false] {
        let env = CaptureEnv::new();
        let fake = if by_size {
            "cap0=loop"
        } else {
            "cap0=nopace,stop_ms:1000"
        };
        let server = env.serve(fake);
        fs::create_dir_all(env.path("home/captures")).unwrap();
        let after = format!("{LIST} >after; sleep 1; echo off >>after");
        let mut cmd = with_lines(&env, &format!("{LIST} >before; sleep 1"), &after);
        if by_size {
            cmd.args(["--max-size", "1"]);
        }
        let mut job = Job::spawn(cmd);
        job.until("started");
        assert!(env.path("before").exists() && !env.path("after").exists());
        if !by_size {
            Client::connect(&env).recorded();
            kill("TERM", job.child.id());
        }
        let r = job.end();
        assert_eq!(r.code, Some(0), "{}", r.stderr);
        assert_eq!(read(&env, "before"), "");
        let after = read(&env, "after");
        assert!(
            after.ends_with("off\n") && !after.contains(".rec"),
            "{after}"
        );
        assert!(r.stdout.contains("/out-A.pcapng"), "{}", r.stdout);
        drop(server);
        env.assert_no_leftovers();
    }
}

/// The first command fails, or a SIGTERM to `capture` ends it: the second one runs behind it.
#[test]
fn without_a_good_first_command_there_is_no_capture() {
    for (before, words) in [
        (
            "exit 3",
            "the command before the capture ended with status 3; no capture was made",
        ),
        (
            "trap 'sleep 0.5; echo end >>seen; exit 1' TERM; touch ready; while :; do sleep 0.05; done",
            "the command before the capture ended with status 1; ",
        ),
    ] {
        let env = CaptureEnv::new();
        let server = env.serve(FAST);
        let job = Job::spawn(with_lines(&env, before, "echo off >>seen"));
        if before.starts_with("trap") {
            until_file(&env, "ready");
            kill("TERM", job.child.id());
        }
        let r = job.end();
        assert_eq!(r.code, Some(1), "{}", r.stderr);
        assert!(last_words(&r).starts_with(words), "{}", r.stderr);
        assert!(read(&env, "seen").ends_with("off\n"), "{}", r.stderr);
        assert_eq!(
            read(&env, "seen").starts_with("end\n"),
            before.starts_with("trap")
        );
        assert_no_capture(&env);
        drop(server);
        env.assert_no_leftovers();
    }
}

/// The recorder refuses after a good first command: the second one runs. Without a first one, none does.
#[test]
fn after_a_refused_start_the_second_command_runs_when_the_first_has() {
    for (before, seen) in [("echo on >>seen", "on\noff\n"), ("", "")] {
        let env = CaptureEnv::new();
        let server = env.serve("cap0=refuse:no card");
        let r = Job::spawn(with_lines(&env, before, "echo off >>seen")).end();
        assert_eq!(r.code, Some(1), "{}", r.stderr);
        assert!(last_words(&r).contains("cap0"), "{}", r.stderr);
        assert_eq!(read(&env, "seen"), seen);
        drop(server);
        env.assert_no_leftovers();
    }
}

/// In a reservation that does not hold the End System neither command runs.
#[test]
fn in_a_foreign_reservation_no_command_runs() {
    let env = CaptureEnv::new();
    let server = env.serve("");
    let mut cmd = with_lines(&env, "echo on >>seen", "echo off >>seen");
    cmd.env("SCOPE_RESERVATION", "b-7");
    let r = Job::spawn(cmd).end();
    assert_eq!(r.code, Some(1), "{}", r.stderr);
    assert!(last_words(&r).contains("b-7"), "{}", r.stderr);
    assert_eq!(read(&env, "seen"), "");
    assert_no_capture(&env);
    drop(server);
    env.assert_no_leftovers();
}

#[test]
fn a_second_command_that_fails_counts_and_the_capture_is_here() {
    let env = CaptureEnv::new();
    let server = env.serve(FAST);
    let mut cmd = with_lines(&env, "", "exit 4");
    cmd.args(["--seconds", "1"]);
    let r = Job::spawn(cmd).end();
    assert_eq!(r.code, Some(1), "{}", r.stderr);
    let words = "the command after the capture ended with status 4";
    assert_eq!(last_words(&r), words);
    assert!(r.stdout.contains("/out-A.pcapng"), "{}", r.stdout);
    drop(server);
    env.assert_no_leftovers();
}

/// The agent may still record then: the second command waits until it has surely ended the capture.
#[test]
fn after_a_lost_agent_the_second_command_waits() {
    let env = CaptureEnv::new();
    let server = env.serve("cap0=idle");
    let mut cmd = with_lines(&env, "", "touch off");
    cmd.env("SCOPE_TEST_AWAY_MS", "1000");
    let mut job = Job::spawn(cmd);
    job.until("started");
    drop(server);
    job.until("the command after the capture runs in 1 s");
    assert!(!env.path("off").exists());
    let r = job.end();
    assert_eq!(r.code, Some(1), "{}", r.stderr);
    assert!(env.path("off").exists());
    env.assert_no_leftovers();
}
