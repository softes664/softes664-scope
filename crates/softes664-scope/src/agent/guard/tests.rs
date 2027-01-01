// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The guard with the stand-in recorder.

use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read as _};
use std::path::PathBuf;
use std::process::{ChildStderr, Stdio};

use super::*;
use crate::agent::test_bins::{self, Kid, lock_comes_free};
use crate::agent::test_group::{ENDING, start_with};
use crate::agent::{port_lock, recorder};
use crate::test_data::recorder_keys;

/// Deadline of a test child.
const LIMIT: Duration = Duration::from_secs(15);

/// A guard with the stand-in recorder on the port `p`, in a folder of its own.
struct Guarded {
    dir: tempfile::TempDir,
    kid: Kid,
    err: BufReader<ChildStderr>,
    /// What came on stderr before the guard's line with the pid: a recorder that ends at once may be
    /// the first to speak.
    before: String,
    /// The recorder's pid.
    pid: libc::pid_t,
}

impl Guarded {
    /// In the modes `fake`, with the further variables `env` and SIGHUP at its default, whatever the
    /// test itself has inherited; the guard holds the lock of the port.
    fn start(fake: &str, env: &[(&str, &str)]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let mut cmd = command(&dir, fake, port_lock::take(dir.path(), "p").unwrap());
        cmd.envs(env.iter().copied());
        start_with(&mut cmd, &ENDING, libc::SIG_DFL);
        let mut kid = Kid::spawn(cmd);
        let mut err = BufReader::new(kid.child.stderr.take().unwrap());
        let mut before = String::new();
        let pid = loop {
            let mut line = String::new();
            assert_ne!(
                err.read_line(&mut line).unwrap(),
                0,
                "no pid line: {before}"
            );
            if let Some(pid) = line.trim_end().strip_prefix(PID_LINE) {
                break pid.parse().unwrap();
            }
            before.push_str(&line);
        };
        assert!(pid > 1);
        Self {
            dir,
            kid,
            err,
            before,
            pid,
        }
    }

    /// The same, once it records.
    fn recording(fake: &str, env: &[(&str, &str)]) -> Self {
        let guarded = Self::start(fake, env);
        let file = guarded.file();
        until("a recording", || {
            fs::metadata(&file).is_ok_and(|m| m.len() > 0)
        });
        guarded
    }

    fn file(&self) -> PathBuf {
        self.dir.path().join("rec")
    }

    fn lock(&self) -> PathBuf {
        port_lock::path(self.dir.path(), "p")
    }

    fn signal(&self, sig: libc::c_int) {
        signal(libc::pid_t::try_from(self.kid.child.id()).unwrap(), sig);
    }

    /// Waits for the end of the guard; its status and what came on stderr but for the pid.
    fn end(&mut self) -> (ExitStatus, String) {
        let status = self.kid.wait_by(LIMIT);
        let mut said = std::mem::take(&mut self.before);
        self.err.read_to_string(&mut said).unwrap();
        (status, said)
    }
}

/// The command of a guard with the stand-in in `dir`, with the `lock` of the port.
fn command(dir: &tempfile::TempDir, fake: &str, lock: File) -> Command {
    let dir = dir.path();
    let program = test_bins::fake_recorder();
    recorder_keys(dir, &program);
    let run = recorder::Run {
        guard: &test_bins::guard(),
        program: &program,
        config: &dir.join("recorder.conf"),
        port: "p",
        output: &dir.join("rec"),
    };
    let mut cmd = run.command(lock);
    cmd.env("SCOPE_FAKE", format!("p={fake}"));
    cmd
}

#[expect(
    unsafe_code,
    reason = "libc FFI (kill), each block with its SAFETY comment"
)]
fn signal(pid: libc::pid_t, sig: libc::c_int) {
    // SAFETY: plain kill(2) on a child of this test, or on the child of one, that still runs.
    assert_eq!(unsafe { libc::kill(pid, sig) }, 0);
}

#[track_caller]
fn until(what: &str, mut done: impl FnMut() -> bool) {
    let t0 = Instant::now();
    while !done() {
        assert!(t0.elapsed() < LIMIT, "{what}: not within {LIMIT:?}");
        thread::sleep(Duration::from_millis(10));
    }
}

/// The file at `path` has its totals.
fn is_whole(path: &PathBuf) -> bool {
    let mut blocks = scope_file::pcapng::Growing::new();
    blocks.push(&fs::read(path).unwrap());
    while blocks.next().unwrap().is_some() {}
    blocks.is_whole()
}

#[test]
fn stop_signals_end_the_recorder_in_order() {
    for sig in ENDING {
        let mut g = Guarded::recording("nopace", &[]);
        g.signal(sig);
        let (status, said) = g.end();
        assert_eq!(
            (status.code(), said.as_str()),
            (Some(0), ""),
            "signal {sig}"
        );
        assert!(is_whole(&g.file()), "signal {sig}");
    }
}

/// A closed terminal signals the whole group: the recorder, which does not handle SIGHUP, ends its
/// file all the same.
#[test]
fn a_sighup_to_the_whole_group_stops_the_recorder_in_order() {
    let mut g = Guarded::recording("nopace,stop_ms:200", &[]);
    signal(g.pid, libc::SIGHUP);
    g.signal(libc::SIGHUP);
    let (status, said) = g.end();
    assert_eq!((status.code(), said.as_str()), (Some(0), ""));
    assert!(is_whole(&g.file()));
}

/// The processors that the process `pid` may use, as the kernel lists them.
#[cfg(target_os = "linux")]
fn processors_of(pid: impl std::fmt::Display) -> String {
    let status = fs::read_to_string(format!("/proc/{pid}/status")).unwrap();
    let mut lines = status.lines();
    let list = lines.find_map(|line| line.strip_prefix("Cpus_allowed_list:"));
    list.unwrap().trim().to_owned()
}

/// On a machine with one core it may use them all.
#[cfg(target_os = "linux")]
#[test]
fn the_recorder_runs_on_the_processors_that_do_not_send() {
    let mut g = Guarded::recording("idle", &[]);
    let own = processors_of("self");
    let wanted = match cores::of_this_machine().unwrap() {
        Some(shares) => shares.recording,
        None => Processors::from_list(&own).unwrap(),
    };
    let kept = processors_of(g.pid);
    assert_eq!(Processors::from_list(&kept), Some(wanted), "{own}: {kept}");
    assert_eq!(processors_of(g.kid.child.id()), own, "the guard is free");
    g.signal(libc::SIGTERM);
    let (status, said) = g.end();
    assert_eq!((status.code(), said.as_str()), (Some(0), ""));
}

/// None of the processors is there.
#[cfg(target_os = "linux")]
#[test]
fn a_program_that_is_not_kept_to_its_processors_runs_all_the_same() {
    let mut command = Command::new("/bin/cat");
    keep_to(&mut command, Processors::default());
    let output = command.arg("/proc/self/status").output().unwrap();
    assert!(output.status.success());
    assert_eq!(String::from_utf8(output.stderr).unwrap(), NOT_KEPT);
    let own = format!("Cpus_allowed_list:\t{}\n", processors_of("self"));
    assert!(String::from_utf8(output.stdout).unwrap().contains(&own));
}

#[test]
fn the_status_and_the_line_of_the_recorder_are_passed_on() {
    for (mode, code) in [
        ("refuse:busy", 2),
        ("nopace,exit_after:3", 1),
        ("line:101:gone", 101),
        ("line:143:gone", 143),
    ] {
        let (status, said) = Guarded::start(mode, &[]).end();
        assert_eq!(status.code(), Some(code), "{mode}: {said}");
        assert_eq!(said.lines().count(), 1, "{mode}: {said}");
    }
    assert_eq!(
        [0, 101, 128, 143].map(shown),
        [
            "exit status 0",
            "exit status 101",
            "exit status 128",
            "signal 15"
        ]
    );
}

/// A recorder gets 15 s to end; here less, so that the test does not wait for them.
#[test]
fn a_recorder_that_does_not_end_is_killed() {
    assert_eq!(KILL_AFTER, Duration::from_secs(15));
    let mut g = Guarded::recording("idle,ignore_int", &[(KILL_AFTER_ENV, "400")]);
    let t0 = Instant::now();
    g.signal(libc::SIGTERM);
    let (status, said) = g.end();
    let took = t0.elapsed();
    assert!(took >= Duration::from_millis(400), "{took:?}");
    assert_eq!((status.code(), said.as_str()), (Some(128 + 9), ""));
}

/// The lock of the port is free only when guard and recorder are both gone.
#[test]
fn the_lock_is_held_by_the_recorder_too() {
    let mut g = Guarded::recording("idle", &[]);
    assert!(!port_lock::is_free(&g.lock()));
    g.signal(libc::SIGKILL);
    until("the end of the guard", || {
        g.kid.child.try_wait().unwrap().is_some()
    });
    // the recorder knows nothing of it and goes on
    assert!(!port_lock::is_free(&g.lock()));
    assert!(port_lock::take(g.dir.path(), "p").is_err());
    signal(g.pid, libc::SIGINT);
    lock_comes_free(g.dir.path(), "p");
    assert!(is_whole(&g.file()));
}

/// The guard's parent (a shell that became `sleep`) is killed: the guard sees the new parent pid,
/// stops the recorder and exits, so the lock is free.
#[track_caller]
fn parent_death_stops_the_recorder_with(sighup: libc::sighandler_t) {
    let dir = tempfile::tempdir().unwrap();
    // Taken once: given back, it is held for a moment more by a child that another test starts just then.
    let lock = port_lock::take(dir.path(), "p").unwrap();
    let guarded = command(&dir, "idle", lock.try_clone().unwrap());
    let mut cmd = Command::new("/bin/sh");
    // a job in the background has no stdin of its own, so the lock is handed over
    cmd.args([
        "-c",
        r#"exec 3<&0; "$0" "$@" <&3 & exec sleep 60 3<&- </dev/null"#,
    ])
    .arg(guarded.get_program())
    .args(guarded.get_args())
    .env("SCOPE_FAKE", "p=idle")
    .stdout(Stdio::null())
    .stderr(Stdio::null());
    let path = port_lock::path(dir.path(), "p");
    drop(guarded);
    cmd.stdin(lock);
    start_with(&mut cmd, &[libc::SIGHUP], sighup);
    let mut parent = Kid::spawn(cmd);
    // the shell's copy of the lock goes with this one's
    let file = dir.path().join("rec");
    until("a recording", || {
        fs::metadata(&file).is_ok_and(|m| m.len() > 0)
    });
    assert!(!port_lock::is_free(&path));
    // Only the shell, not its group.
    parent.child.kill().unwrap();
    parent.child.wait().unwrap();
    until("the end of guard and recorder", || {
        port_lock::is_free(&path)
    });
    assert!(is_whole(&file), "stopped, not killed");
}

#[test]
fn parent_death_stops_the_recorder() {
    parent_death_stops_the_recorder_with(libc::SIG_DFL);
}

/// `nohup`: the agent was killed, its guards end all the same.
#[test]
fn parent_death_stops_the_recorder_when_sighup_is_ignored() {
    parent_death_stops_the_recorder_with(libc::SIG_IGN);
}

#[test]
fn a_missing_program_exits_127() {
    let out = Command::new(test_bins::guard())
        .args([
            SUBCOMMAND,
            "--",
            "/nonexistent/recorder",
            "--interface",
            "p",
        ])
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(127));
    assert!(String::from_utf8_lossy(&out.stderr).contains("/nonexistent/recorder"));
}

#[test]
fn guard_needs_a_program() {
    let out = Command::new(test_bins::guard())
        .args([SUBCOMMAND])
        .output()
        .unwrap();
    assert!(!out.status.success());
}
