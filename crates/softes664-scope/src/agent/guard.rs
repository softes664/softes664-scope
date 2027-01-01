// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! `softes664-scope agent-guard -- <recorder argv>`: runs one capture recorder and makes sure it
//! ends.
//!
//! Linux clears `PR_SET_PDEATHSIG` when a program with file capabilities is executed, so the death
//! signal is set on this guard instead: when the agent dies, the guard gets SIGTERM. On SIGTERM,
//! SIGINT or SIGHUP the guard sends SIGINT to the recorder (which then ends its file and exits),
//! SIGKILL after 15 s, reaps it and exits with its status. The recorder is started with SIGHUP
//! ignored, as it handles the other two only: a closed terminal reaches it as that SIGINT. A SIGHUP
//! that the agent ignores (`nohup`) is ignored here too.
//! On every Unix (macOS has no parent death signal) the guard also polls its parent pid: when it
//! changes (the agent died and the guard was re-parented), the recorder is stopped the same way.
//! stdin, stdout and stderr are inherited: stdin is the lock of the port (`port_lock`), which is
//! therefore held until both are gone, and the recorder's line reaches the agent as it is. Right
//! after the spawn the guard writes [`PID_LINE`] and the recorder's pid to stderr: an agent that has
//! to SIGKILL a stuck guard kills the recorder by that pid first.
//!
//! The recorder runs on the processors that are not for sending ([`mod@cores`]); the guard itself, as the
//! agent, on any.
//!
//! Messages go out with `writeln!`, not `eprintln!`: stderr is a pipe to the agent, and once the
//! agent is gone a failed `eprintln!` panics, which would leave the recorder running.

use std::ffi::OsString;
use std::io;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::process::{Child, Command, ExitCode, ExitStatus};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use softes664_traffic_sender::cores::{self, Processors};

use crate::signals;

/// Hidden subcommand that runs a recorder under the guard.
pub const SUBCOMMAND: &str = "agent-guard";

/// How long a recorder has to exit after SIGINT before it is killed: it goes on for at least 1 s and
/// syncs its file. `SCOPE_TEST_KILL_MS` shortens it.
pub const KILL_AFTER: Duration = Duration::from_secs(15);

/// The variable that shortens [`KILL_AFTER`] in tests, for the agent and its guards alike.
const KILL_AFTER_ENV: &str = "SCOPE_TEST_KILL_MS";

/// Start of the stderr line with the recorder's pid.
pub const PID_LINE: &str = "agent-guard: recorder pid ";

/// The stderr line of a recorder that could not be kept to its processors.
const NOT_KEPT: &str =
    "agent-guard: the recorder runs on any processor: sched_setaffinity failed\n";

/// Exit code when the program cannot be started.
const EXIT_SPAWN: u8 = 127;

/// Exit code of a guard failure other than the spawn (signal handlers, wait).
const EXIT_GUARD: u8 = 126;

/// Exit code of a program that a signal ended, less the signal.
const SIGNAL: i32 = 128;

/// Poll step while waiting for the child.
const POLL: Duration = Duration::from_millis(20);

/// [`KILL_AFTER`], or the shorter time of a test.
pub fn kill_after() -> Duration {
    crate::remote::test_ms(KILL_AFTER_ENV, KILL_AFTER)
}

/// The exit code `code` of a guard as the status of what it ran.
pub fn shown(code: i32) -> String {
    match code.checked_sub(SIGNAL) {
        Some(signal) if signal > 0 => format!("signal {signal}"),
        _ => format!("exit status {code}"),
    }
}

/// Asks the guard `child` to stop its recorder: SIGTERM, on which the guard sends SIGINT to the
/// recorder and SIGKILL after [`kill_after`]. Nothing when the guard has already exited.
///
/// # Errors
/// The `kill` or wait error.
#[expect(
    unsafe_code,
    reason = "libc FFI (kill), each block with its SAFETY comment"
)]
pub fn stop(child: &mut Child) -> io::Result<()> {
    // Not after the guard was reaped: its pid may belong to another process by then.
    if child.try_wait()?.is_some() {
        return Ok(());
    }
    let pid = libc::pid_t::try_from(child.id()).map_err(io::Error::other)?;
    // SAFETY: kill(2) on our own unreaped child.
    if unsafe { libc::kill(pid, libc::SIGTERM) } == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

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
    let kill_after = kill_after();
    let mut command = Command::new(program);
    command.args(args);
    ignore_sighup(&mut command);
    match cores::of_this_machine() {
        Ok(Some(shares)) => keep_to(&mut command, shares.recording),
        Ok(None) => {}
        Err(e) => elog!("agent-guard: the recorder runs on any processor: {e}"),
    }
    let mut child = match command.spawn() {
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
            elog!("agent-guard: the agent is gone, stopping the recorder");
            stop.store(true, Ordering::Relaxed);
        }
        if stop.load(Ordering::Relaxed) {
            match interrupted {
                None => {
                    // SAFETY: kill(2) on our own unreaped child.
                    unsafe { libc::kill(pid, libc::SIGINT) };
                    interrupted = Some(Instant::now());
                }
                Some(t) if !killed && t.elapsed() >= kill_after => {
                    let _ = child.kill();
                    killed = true;
                }
                Some(_) => {}
            }
        }
        thread::sleep(POLL);
    }
}

/// Has `command` start its program with SIGHUP ignored.
#[expect(
    unsafe_code,
    reason = "pre_exec and libc FFI (signal), each block with its SAFETY comment"
)]
fn ignore_sighup(command: &mut Command) {
    let ignore = || {
        // SAFETY: signal(2) with SIG_IGN, which installs no handler.
        if unsafe { libc::signal(libc::SIGHUP, libc::SIG_IGN) } == libc::SIG_ERR {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    };
    // SAFETY: between fork and exec `ignore` only calls signal(2), which is async-signal-safe.
    unsafe { command.pre_exec(ignore) };
}

/// Has `command` start its program on `processors` alone. When the system does not do it, the program is
/// started all the same and [`NOT_KEPT`] stands on its stderr.
#[expect(
    unsafe_code,
    reason = "pre_exec and libc FFI (write), each block with its SAFETY comment"
)]
fn keep_to(command: &mut Command, processors: Processors) {
    let keep = move || {
        if processors.keep_this_thread().is_err() {
            // SAFETY: write(2) of a constant.
            unsafe {
                libc::write(
                    libc::STDERR_FILENO,
                    NOT_KEPT.as_ptr().cast(),
                    NOT_KEPT.len(),
                )
            };
        }
        Ok(())
    };
    // SAFETY: between fork and exec `keep` only makes the system calls sched_setaffinity(2) and write(2), and
    // allocates nothing.
    unsafe { command.pre_exec(keep) };
}

/// Exit code for the child's status: its code, or 128 + the signal that killed it.
fn exit_code(status: ExitStatus) -> u8 {
    match (status.code(), status.signal()) {
        (Some(code), _) => u8::try_from(code & 0xFF).unwrap_or(EXIT_GUARD),
        (None, Some(sig)) => u8::try_from(SIGNAL + (sig & 0x7F)).unwrap_or(EXIT_GUARD),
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
mod tests;
