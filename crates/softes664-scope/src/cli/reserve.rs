// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! `reserve`: runs COMMAND while End Systems of the agent are reserved for it, with the id in
//! `SCOPE_RESERVATION` (a `capture` in COMMAND sends it by itself), and ends with COMMAND's exit
//! status (128 + n after signal n). Its own failures end with 125 and one last line on stderr; a
//! COMMAND that cannot be run gives 126, one that is not there 127.
//!
//! One thread owns the session: it sends a sign of life (`status`) every 10 s, says once when the
//! reservation is lost (COMMAND goes on), and at the end sends `release` and waits for `released`.
//! The main thread waits for COMMAND and passes SIGTERM and SIGHUP on to it; a Ctrl-C of the
//! terminal reaches COMMAND by itself, and `reserve` survives it with a handler. Inside another
//! reservation (`SCOPE_RESERVATION` set) it takes nothing when that one is held and covers the End
//! Systems, and fails otherwise.

// They panic when the output is gone.
#![deny(clippy::print_stdout, clippy::print_stderr)]

use std::ffi::OsString;
use std::io;
use std::os::unix::process::ExitStatusExt as _;
use std::process::{Command, ExitCode, ExitStatus};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use signal_hook::consts::SIGINT;
use signal_hook::iterator::Signals;

use super::status::DEFAULT_HOST;
use crate::remote::address::Address;
use crate::remote::client::{self, Error, RESERVATION_ENV, Session, Timeouts};
use crate::signals;

/// Exit status of a failure of `reserve` itself: no reservation, no agent, a bad answer, a wrong
/// argument.
pub(crate) const OWN_FAILURE: u8 = 125;
/// Exit status when COMMAND is there but cannot be run.
const CANNOT_RUN: u8 = 126;
/// Exit status when COMMAND is not there.
const NOT_FOUND: u8 = 127;

/// How often the holder gives a sign of life; the agent ends a reservation after 60 s of silence.
const ALIVE_EVERY: Duration = Duration::from_secs(10);
/// Shortens [`ALIVE_EVERY`] to this many ms, for the tests.
const ALIVE_ENV: &str = "SCOPE_TEST_ALIVE_MS";

/// How often the main thread looks whether COMMAND has ended.
const WAIT_STEP: Duration = Duration::from_millis(50);

/// Arguments of `reserve`.
#[derive(Debug, clap::Args)]
#[command(group(clap::ArgGroup::new("which").required(true).multiple(false)))]
pub struct Args {
    /// Address of the agent: `unix:///path/agent.sock`, or
    /// `ssh://[user@]host[:port][/path/agent.sock]` through ssh.
    #[arg(long, value_name = "ADDR", value_parser = Address::parse, default_value = DEFAULT_HOST)]
    pub host: Address,
    /// End System to reserve, as the agent names it (repeat for more).
    #[arg(long = "end-system", value_name = "NAME", group = "which")]
    pub end_systems: Vec<String>,
    /// Every End System of the agent: for a power-off, a reboot, a new agent version.
    #[arg(long, group = "which")]
    pub all: bool,
    /// Why they are reserved, shown to whoever is refused.
    #[arg(long, value_name = "TEXT")]
    pub why: String,
    /// Who holds them (default: USER@HOST).
    #[arg(long, value_name = "NAME")]
    pub who: Option<String>,
    /// The command and its arguments, after `--`.
    #[arg(last = true, required = true, value_name = "COMMAND")]
    pub command: Vec<OsString>,
}

/// Where the run stands, as the signal handler needs it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// COMMAND has not started: a signal aborts.
    Before,
    /// COMMAND runs with this process id: SIGTERM and SIGHUP are passed on to it.
    Running(u32),
    /// COMMAND has ended: a signal other than the first Ctrl-C ends the wait for `released`.
    After,
}

/// What the threads share.
struct Shared {
    /// Changed under its lock while COMMAND is reaped, so no signal goes to a reused process id.
    phase: Mutex<Phase>,
    /// Ends a wait for the agent.
    abort: AtomicBool,
    /// COMMAND has ended (or never started): the holder releases.
    done: AtomicBool,
}

pub fn run(a: &Args) -> ExitCode {
    let shared = Arc::new(Shared {
        phase: Mutex::new(Phase::Before),
        abort: AtomicBool::new(false),
        done: AtomicBool::new(false),
    });
    match watch_signals(&shared).and_then(|()| reserve(a, &shared)) {
        Ok(code) => ExitCode::from(code),
        Err(e) => {
            elog!("softes664-scope reserve: {e}");
            ExitCode::from(OWN_FAILURE)
        }
    }
}

/// Reserves (or checks the reservation it runs in), runs COMMAND, releases; COMMAND's status.
fn reserve(a: &Args, shared: &Arc<Shared>) -> Result<u8, String> {
    let text = |e: Error| e.to_string();
    let abort = &shared.abort;
    let mut s = Session::open(&a.host, Timeouts::default(), abort).map_err(text)?;
    let wanted = wanted(a, &mut s, abort)?;
    if let Some(id) = client::reservation() {
        inside(&mut s, &id, &wanted, abort)?;
        drop(s);
        return Ok(run_command(a, None, shared));
    }
    let who = a.who.clone().unwrap_or_else(client::default_who);
    let id = s
        .reserve(&wanted, &who, &a.why, false, Some(abort))
        .map_err(text)?;
    let alive = crate::remote::test_ms(ALIVE_ENV, ALIVE_EVERY);
    let holder = {
        let (shared, id) = (Arc::clone(shared), id.clone());
        thread::spawn(move || hold(s, &id, alive, &shared))
    };
    let code = run_command(a, Some(&id), shared);
    let _ = holder.join();
    Ok(code)
}

/// The End Systems asked for: those named, or with `--all` every one the agent has.
fn wanted(a: &Args, s: &mut Session, abort: &AtomicBool) -> Result<Vec<String>, String> {
    if !a.all {
        return Ok(a.end_systems.clone());
    }
    let ports = s.list(Some(abort)).map_err(|e| e.to_string())?;
    let all: Vec<String> = client::end_systems(&ports)
        .into_iter()
        .map(str::to_owned)
        .collect();
    if all.is_empty() {
        return Err("the agent has no End System".into());
    }
    Ok(all)
}

/// Refuses to run in the reservation `id` unless it is held and holds every one of `wanted`.
fn inside(s: &mut Session, id: &str, wanted: &[String], abort: &AtomicBool) -> Result<(), String> {
    let status = s.status(Some(abort)).map_err(|e| e.to_string())?;
    let Some(held) = status.reservations.iter().find(|r| r.id == id) else {
        return Err(format!(
            "the reservation {id} of {RESERVATION_ENV} is not held (it has ended)"
        ));
    };
    let missing: Vec<&str> = wanted
        .iter()
        .filter(|es| !held.end_systems.contains(es))
        .map(String::as_str)
        .collect();
    if missing.is_empty() {
        return Ok(());
    }
    Err(format!(
        "the reservation {id} of {RESERVATION_ENV} holds {}, not {}",
        held.end_systems.join(", "),
        missing.join(", ")
    ))
}

/// Runs COMMAND, with `id` in its environment when given, and gives its exit status; marks the
/// run as done.
fn run_command(a: &Args, id: Option<&str>, shared: &Shared) -> u8 {
    let code = spawn_and_wait(a, id, shared);
    *lock(&shared.phase) = Phase::After;
    shared.done.store(true, Ordering::SeqCst);
    code
}

fn spawn_and_wait(a: &Args, id: Option<&str>, shared: &Shared) -> u8 {
    let Some((program, args)) = a.command.split_first() else {
        return OWN_FAILURE;
    };
    let mut cmd = Command::new(program);
    cmd.args(args);
    if let Some(id) = id {
        cmd.env(RESERVATION_ENV, id);
    }
    let mut phase = lock(&shared.phase);
    if shared.abort.load(Ordering::SeqCst) {
        elog!("softes664-scope reserve: aborted before COMMAND started");
        return OWN_FAILURE;
    }
    let mut child = match cmd.spawn() {
        Ok(child) => child,
        Err(e) => {
            elog!(
                "softes664-scope reserve: {}: {e}",
                program.to_string_lossy()
            );
            return spawn_failure(&e);
        }
    };
    *phase = Phase::Running(child.id());
    drop(phase);
    loop {
        thread::sleep(WAIT_STEP);
        // Reaped under the lock: the signal handler never sees the id of a reaped COMMAND.
        let mut phase = lock(&shared.phase);
        match child.try_wait() {
            Ok(None) => {}
            Ok(Some(status)) => {
                *phase = Phase::After;
                return exit_code(status);
            }
            Err(e) => {
                elog!("softes664-scope reserve: waiting for COMMAND: {e}");
                return OWN_FAILURE;
            }
        }
    }
}

/// The exit status for a COMMAND that could not be started, as a shell gives it.
fn spawn_failure(e: &io::Error) -> u8 {
    if e.kind() == io::ErrorKind::NotFound {
        NOT_FOUND
    } else {
        CANNOT_RUN
    }
}

/// COMMAND's exit status as `reserve`'s: its code, or 128 + n after signal n.
fn exit_code(status: ExitStatus) -> u8 {
    let code = status
        .code()
        .or_else(|| status.signal().and_then(|n| n.checked_add(128)));
    code.and_then(|c| u8::try_from(c).ok()).unwrap_or(u8::MAX)
}

/// Gives signs of life for the reservation `id` until COMMAND is done, then releases it. Says once
/// on stderr when the reservation is lost or the release is not answered.
fn hold(mut s: Session, id: &str, alive: Duration, shared: &Shared) {
    let done = || shared.done.load(Ordering::SeqCst);
    loop {
        if let Err(e) = s.idle(Instant::now() + alive, &shared.done) {
            return lost(id, &e.to_string());
        }
        if done() {
            break;
        }
        match s.status(Some(&shared.abort)) {
            Ok(status) if status.reservations.iter().any(|r| r.id == id) => {}
            Ok(_) => return lost(id, "the agent no longer lists it"),
            Err(e) if done() => return not_released(id, &e),
            Err(e) => return lost(id, &e.to_string()),
        }
    }
    if let Err(e) = s.release(id, Some(&shared.abort)) {
        not_released(id, &e);
    }
}

fn lost(id: &str, why: &str) {
    elog!(
        "softes664-scope reserve: the reservation {id} is lost ({why}); COMMAND goes on, a capture \
         it starts now is refused"
    );
}

fn not_released(id: &str, e: &Error) {
    elog!(
        "softes664-scope reserve: no `released` for {id}: {e}; the agent ends it with this \
         connection"
    );
}

/// Handles the signals of [`signals::ending`] that are not ignored (an ignored one stays ignored
/// for COMMAND too): before COMMAND they abort, while it runs SIGTERM and SIGHUP go on to it, after
/// it a signal ends the wait for `released`, Ctrl-C only the second time.
fn watch_signals(shared: &Arc<Shared>) -> Result<(), String> {
    let handled = signals::ending()
        .into_iter()
        .filter(|&s| !signals::ignored(s));
    let mut signals = Signals::new(handled).map_err(|e| format!("signal handler: {e}"))?;
    let shared = Arc::clone(shared);
    thread::spawn(move || {
        let mut ctrl_c = 0u32;
        for sig in signals.forever() {
            if sig == SIGINT {
                ctrl_c = ctrl_c.saturating_add(1);
            }
            match *lock(&shared.phase) {
                Phase::Running(pid) if sig != SIGINT => pass_on(pid, sig),
                Phase::Running(_) => {}
                Phase::After if sig == SIGINT && ctrl_c < 2 => {}
                Phase::Before | Phase::After => shared.abort.store(true, Ordering::SeqCst),
            }
        }
    });
    Ok(())
}

/// Sends `sig` to the process `pid`.
#[expect(unsafe_code, reason = "libc FFI (kill), with its SAFETY comment")]
fn pass_on(pid: u32, sig: libc::c_int) {
    if let Ok(pid) = libc::pid_t::try_from(pid) {
        // SAFETY: kill(2) takes any process id and signal number; a bad one only fails.
        unsafe { libc::kill(pid, sig) };
    }
}

fn lock(phase: &Mutex<Phase>) -> MutexGuard<'_, Phase> {
    phase.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `reserve` with `args` after the subcommand, as clap parses it.
    fn parse(args: &[&str]) -> Result<Args, clap::Error> {
        #[derive(clap::Parser)]
        struct Cli {
            #[command(flatten)]
            a: Args,
        }
        <Cli as clap::Parser>::try_parse_from(["reserve"].iter().chain(args)).map(|c| c.a)
    }

    #[test]
    fn the_arguments() {
        let a = parse(&[
            "--end-system",
            "a",
            "--end-system",
            "b",
            "--why",
            "w",
            "--",
            "x",
            "-c",
        ])
        .unwrap();
        assert_eq!(a.end_systems, ["a", "b"]);
        assert_eq!(a.host, Address::parse(DEFAULT_HOST).unwrap());
        assert_eq!((a.who, a.why.as_str()), (None, "w"));
        assert_eq!(a.command, ["x", "-c"]);
        assert!(parse(&["--all", "--why", "w", "--", "x"]).unwrap().all);
        for bad in [
            &["--why", "w", "--", "x"][..],
            &["--all", "--end-system", "a", "--why", "w", "--", "x"],
            &["--all", "--", "x"],
            &["--all", "--why", "w"],
        ] {
            assert!(parse(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn exit_codes_as_a_shell_gives_them() {
        assert_eq!(exit_code(ExitStatus::from_raw(7 << 8)), 7);
        assert_eq!(exit_code(ExitStatus::from_raw(libc::SIGTERM)), 143);
        let not_found = io::Error::from(io::ErrorKind::NotFound);
        assert_eq!(spawn_failure(&not_found), NOT_FOUND);
        let denied = io::Error::from(io::ErrorKind::PermissionDenied);
        assert_eq!(spawn_failure(&denied), CANNOT_RUN);
    }
}
