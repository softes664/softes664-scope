// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! `softes664-scope agent-guard -- <tcpdump argv>`: runs one tcpdump and makes sure it ends.
//!
//! Linux clears `PR_SET_PDEATHSIG` when a binary with file capabilities (the host's tcpdump) is
//! executed, so the death signal is set on this unprivileged guard instead: when the agent dies,
//! the guard gets SIGTERM. On SIGTERM, SIGINT or SIGHUP the guard sends SIGINT to tcpdump (which
//! then prints its summary and exits), SIGKILL after 5 s, reaps it and exits with its status. A
//! SIGHUP that the agent ignores (`nohup`) is ignored here and by tcpdump too: they inherit that.
//! On every Unix (macOS has no parent death signal) the guard also polls its parent pid: when it
//! changes (the agent died and the guard was re-parented), tcpdump is stopped the same way.
//! stdin, stdout and stderr are inherited: the pcap stream and the summary reach the agent as
//! tcpdump writes them. Right after the spawn the guard writes [`PID_LINE`] and tcpdump's pid to
//! stderr: an agent that has to SIGKILL a stuck guard kills tcpdump by that pid first.
//!
//! Messages go out with `writeln!`, not `eprintln!`: stderr is a pipe to the agent, and once the
//! agent is gone a failed `eprintln!` panics, which would leave tcpdump running.

use std::ffi::OsString;
use std::os::unix::process::ExitStatusExt;
use std::process::{Command, ExitCode, ExitStatus};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use crate::signals;

/// How long tcpdump has to exit after SIGINT before it is killed.
pub const KILL_AFTER: Duration = Duration::from_secs(5);

/// Start of the stderr line with tcpdump's pid.
pub const PID_LINE: &str = "agent-guard: tcpdump pid ";

/// Exit code when the program cannot be started.
const EXIT_SPAWN: u8 = 127;

/// Exit code of a guard failure other than the spawn (signal handlers, wait).
const EXIT_GUARD: u8 = 126;

/// Poll step while waiting for the child.
const POLL: Duration = Duration::from_millis(20);

/// Runs `argv` (program and arguments) under the guard; returns its exit code (128 + signal when
/// it was killed by a signal).
#[expect(
    unsafe_code,
    reason = "libc FFI (getppid, kill), each block with its SAFETY comment"
)]
pub fn run(argv: &[OsString]) -> ExitCode {
    let Some((program, args)) = argv.split_first() else {
        elog!("agent-guard: no program given");
        return ExitCode::from(EXIT_GUARD);
    };
    // SAFETY: getppid(2) cannot fail.
    let parent = unsafe { libc::getppid() };
    if !die_with_parent() {
        return ExitCode::from(EXIT_GUARD);
    }
    // Handlers before the spawn, so a stop request that comes early is not lost.
    let stop = Arc::new(AtomicBool::new(false));
    for sig in signals::ending() {
        if let Err(e) = signal_hook::flag::register(sig, Arc::clone(&stop)) {
            elog!("agent-guard: signal handler: {e}");
            return ExitCode::from(EXIT_GUARD);
        }
    }
    let mut child = match Command::new(program).args(args).spawn() {
        Ok(c) => c,
        Err(e) => {
            elog!("agent-guard: cannot run {}: {e}", program.to_string_lossy());
            return ExitCode::from(EXIT_SPAWN);
        }
    };
    let Ok(pid) = libc::pid_t::try_from(child.id()) else {
        let _ = child.kill();
        let _ = child.wait();
        return ExitCode::from(EXIT_GUARD);
    };
    elog!("{PID_LINE}{pid}");
    // The child is only reaped by `try_wait` below, so `pid` is valid whenever it is signalled.
    let mut interrupted: Option<Instant> = None;
    let mut killed = false;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return ExitCode::from(exit_code(status)),
            Ok(None) => {}
            Err(e) => {
                elog!("agent-guard: wait: {e}");
                return ExitCode::from(EXIT_GUARD);
            }
        }
        // SAFETY: getppid(2) cannot fail.
        if !stop.load(Ordering::Relaxed) && unsafe { libc::getppid() } != parent {
            elog!("agent-guard: the agent is gone, stopping tcpdump");
            stop.store(true, Ordering::Relaxed);
        }
        if stop.load(Ordering::Relaxed) {
            match interrupted {
                None => {
                    // SAFETY: kill(2) on our own unreaped child.
                    unsafe { libc::kill(pid, libc::SIGINT) };
                    interrupted = Some(Instant::now());
                }
                Some(t) if !killed && t.elapsed() >= KILL_AFTER => {
                    let _ = child.kill();
                    killed = true;
                }
                Some(_) => {}
            }
        }
        thread::sleep(POLL);
    }
}

/// Exit code for the child's status: its code, or 128 + the signal that killed it.
fn exit_code(status: ExitStatus) -> u8 {
    match (status.code(), status.signal()) {
        (Some(code), _) => u8::try_from(code & 0xFF).unwrap_or(EXIT_GUARD),
        (None, Some(sig)) => u8::try_from(128 + (sig & 0x7F)).unwrap_or(EXIT_GUARD),
        (None, None) => EXIT_GUARD,
    }
}

/// Asks for SIGTERM when the parent (the agent) dies; false (with a message) when the parent is
/// already gone.
#[cfg(target_os = "linux")]
#[expect(
    unsafe_code,
    reason = "libc FFI (getppid, prctl), each block with its SAFETY comment"
)]
fn die_with_parent() -> bool {
    // SAFETY: prctl(2) with integer arguments only.
    let rc = unsafe { libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM) };
    if rc != 0 {
        elog!(
            "agent-guard: PR_SET_PDEATHSIG: {}",
            std::io::Error::last_os_error()
        );
        return false;
    }
    // The parent may have died before the prctl; then we were re-parented to init.
    // SAFETY: getppid(2) cannot fail.
    if unsafe { libc::getppid() } == 1 {
        elog!("agent-guard: the agent is already gone");
        return false;
    }
    true
}

/// No parent death signal outside Linux; the poll of the parent pid in [`run`] covers it.
#[cfg(not(target_os = "linux"))]
fn die_with_parent() -> bool {
    true
}

#[cfg(test)]
mod tests {
    use std::process::{Command, Stdio};
    use std::time::Instant;

    use super::*;
    use crate::agent::tcpdump::test_bins::{self, Kid, read_by, read_exact_by};
    use crate::agent::test_group::{ENDING, start_with};

    /// Deadline of a test child.
    const LIMIT: Duration = Duration::from_secs(15);

    /// A guard with SIGHUP at its default, whatever the test itself has inherited.
    fn guarded(fake_mode: &str) -> Kid {
        let mut cmd = Command::new(test_bins::guard());
        cmd.args(["agent-guard", "--"])
            .arg(test_bins::fake())
            .args(["-i", "p", "-w", "-"])
            .env("SCOPE_FAKE", format!("p={fake_mode}"))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        start_with(&mut cmd, &ENDING, libc::SIG_DFL);
        Kid::spawn(cmd)
    }

    /// Reads the pcap header (stdout stays open for the rest of the test).
    fn read_header(kid: &mut Kid) -> std::process::ChildStdout {
        read_exact_by(kid.child.stdout.take().unwrap(), 24, LIMIT)
    }

    #[expect(
        unsafe_code,
        reason = "libc FFI (kill), each block with its SAFETY comment"
    )]
    fn signal(kid: &Kid, sig: libc::c_int) {
        let pid = libc::pid_t::try_from(kid.child.id()).unwrap();
        // SAFETY: plain kill(2) on our own unreaped child.
        assert_eq!(unsafe { libc::kill(pid, sig) }, 0);
    }

    fn stderr_of(kid: &mut Kid) -> String {
        String::from_utf8_lossy(&read_by(kid.child.stderr.take().unwrap(), LIMIT)).into_owned()
    }

    #[test]
    fn stop_signals_send_sigint_and_exit_with_its_status() {
        for sig in ENDING {
            let mut kid = guarded("idle");
            let _out = read_header(&mut kid);
            signal(&kid, sig);
            let err = stderr_of(&mut kid);
            let status = kid.wait_by(LIMIT);
            assert_eq!(status.code(), Some(0), "signal {sig}: {err}");
            assert!(err.contains("0 packets captured"), "signal {sig}: {err}");
        }
    }

    #[test]
    fn tcpdump_pid_is_reported() {
        let mut kid = guarded("idle");
        let _out = read_header(&mut kid);
        signal(&kid, libc::SIGTERM);
        let err = stderr_of(&mut kid);
        kid.wait_by(LIMIT);
        let pid = err
            .lines()
            .find_map(|l| l.strip_prefix(PID_LINE))
            .unwrap_or_else(|| panic!("no pid line: {err}"));
        assert!(pid.parse::<u32>().is_ok_and(|p| p > 1), "{err}");
    }

    #[test]
    fn ignored_sigint_is_killed_after_five_seconds() {
        let mut kid = guarded("idle,ignore_int");
        let _out = read_header(&mut kid);
        let t0 = Instant::now();
        signal(&kid, libc::SIGTERM);
        let err = stderr_of(&mut kid);
        let status = kid.wait_by(LIMIT);
        let took = t0.elapsed();
        assert!(took >= KILL_AFTER, "{took:?}");
        assert_eq!(status.code(), Some(128 + 9), "{err}");
        assert!(!err.contains("packets captured"), "{err}");
    }

    #[test]
    fn stdout_bytes_pass_unchanged() {
        let mut direct = Command::new(test_bins::fake());
        direct
            .args(["-i", "p", "-w", "-"])
            .env("SCOPE_FAKE", "p=exit_after:50")
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut direct = Kid::spawn(direct);
        let want = read_by(direct.child.stdout.take().unwrap(), LIMIT);
        let want_status = direct.wait_by(LIMIT);
        let mut kid = guarded("exit_after:50");
        let out = read_by(kid.child.stdout.take().unwrap(), LIMIT);
        let status = kid.wait_by(LIMIT);
        assert!(want.len() > 24 + 50 * 16);
        assert_eq!(out, want);
        assert_eq!(status.code(), want_status.code());
    }

    /// The guard's parent (a shell that became `sleep`) is killed: the guard sees the new parent
    /// pid, stops the fake with SIGINT and exits, so both close the shared stdout.
    #[track_caller]
    fn parent_death_stops_tcpdump_with(sighup: libc::sighandler_t) {
        let mut cmd = Command::new("/bin/sh");
        cmd.arg("-c")
            .arg(r#""$0" agent-guard -- "$1" -i p -w - & exec sleep 60"#)
            .arg(test_bins::guard())
            .arg(test_bins::fake())
            .env("SCOPE_FAKE", "p=idle")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        start_with(&mut cmd, &[libc::SIGHUP], sighup);
        let mut parent = Kid::spawn(cmd);
        let out = read_exact_by(parent.child.stdout.take().unwrap(), 24, LIMIT);
        let err = parent.child.stderr.take().unwrap();
        // Only the shell, not its group.
        signal(&parent, libc::SIGKILL);
        let t0 = Instant::now();
        let (tx, rx) = std::sync::mpsc::channel();
        thread::spawn(move || {
            let _ = read_by(out, LIMIT);
            let _ = tx.send(String::from_utf8_lossy(&read_by(err, LIMIT)).into_owned());
        });
        let log = rx
            .recv_timeout(Duration::from_secs(6))
            .expect("guard and fake still hold stdout 6 s after the parent died");
        assert!(t0.elapsed() < Duration::from_secs(6));
        assert!(
            log.contains("0 packets captured"),
            "SIGINT, not SIGKILL: {log}"
        );
    }

    #[test]
    fn parent_death_stops_tcpdump() {
        parent_death_stops_tcpdump_with(libc::SIG_DFL);
    }

    /// `nohup`: the agent was killed, its guards end all the same.
    #[test]
    fn parent_death_stops_tcpdump_when_sighup_is_ignored() {
        parent_death_stops_tcpdump_with(libc::SIG_IGN);
    }

    #[test]
    fn missing_program_exits_127() {
        let out = Command::new(test_bins::guard())
            .args(["agent-guard", "--", "/nonexistent/tcpdump", "-i", "p"])
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(127));
        assert!(String::from_utf8_lossy(&out.stderr).contains("/nonexistent/tcpdump"));
    }

    #[test]
    fn guard_needs_a_program() {
        let out = Command::new(test_bins::guard())
            .args(["agent-guard"])
            .output()
            .unwrap();
        assert!(!out.status.success());
    }
}
