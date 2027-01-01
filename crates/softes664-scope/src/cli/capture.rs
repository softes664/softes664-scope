// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! `capture`: one capture through the agent at an address, from start to the verified files here: the
//! agent's note and the recording of each port, unchanged, and beside them the table and `--periods`,
//! which are written as soon as the capture has started. Ctrl-C (or `--seconds`) stops the capture; its
//! files are fetched, their sha256 checked, and only then the agent's copies deleted. A second Ctrl-C
//! aborts the fetch and keeps those copies. SIGTERM and SIGHUP count as a Ctrl-C does, and a SIGTERM
//! after a SIGINT is the same stop. `--speed` captures without a configuration table.
//!
//! The End System is reserved for this capture from before the start until the capture has ended,
//! so that nobody else stops it; in a reservation (`SCOPE_RESERVATION`, as `reserve` sets it)
//! nothing is taken or released. The id goes with the `start` and the `stop`. When the reservation
//! ends first, the agent ends the capture, and its files are fetched all the same.
//!
//! The agent stops the capture by itself at its maximum size, that of `--max-size` or else its own.
//!
//! `--pcap` makes a pcap from each recording that is here. Whatever went wrong, the recordings there are
//! are fetched; then the status is 1 when a port failed or its drops are unknown, when a card was not put
//! back or a file is missing, and when the capture ended at the maximum size of the agent, which nobody
//! asked for here.
//!
//! `--run-before` and `--run-after` run a command of the user's own before the capture and after it, in the
//! order of [`crate::order::Order`]; the status is 0 only when they went well too.

// They panic when the output is gone; `say!` does not.
#![deny(clippy::print_stdout, clippy::print_stderr)]

use std::io::{self, Write as _};
use std::num::NonZeroU32;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use clap::builder::{PossibleValuesParser, TypedValueParser};
use scope_file::capture::User;
use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};
use signal_hook::iterator::Signals;

use crate::remote::address::Address;
use crate::remote::client::{
    self, CaptureTable, Error, Fetched, Followed, Place, STATUS_EVERY, Session, Timeouts,
};
use crate::remote::proto::{Finished, NOTE, Network, PortInfo, Running, Start, fmt_counts};
use crate::signals;

mod ended;
mod held;
mod lines;

use ended::record;
use held::Held;
use lines::Lines;

/// Arguments of `capture`.
#[derive(Debug, clap::Args)]
#[command(group(clap::ArgGroup::new("tbl").required(true).multiple(false)))]
pub struct Args {
    /// Address of the agent: `unix:///path/agent.sock`, or
    /// `ssh://[user@]host[:port][/path/agent.sock]` through ssh.
    #[arg(long, value_name = "ADDR", value_parser = Address::parse)]
    pub host: Address,
    /// End System to capture, as the agent names it (default: the only one the agent has).
    #[arg(long, value_name = "NAME")]
    pub end_system: Option<String>,
    /// Channel of the End System, its network (repeat for both; default: every channel it has).
    #[arg(long = "channel", value_name = "A|B", value_parser = network())]
    pub channels: Vec<Network>,
    /// Configuration table: the capture runs at its speed, and a copy goes beside the recordings.
    #[arg(long, value_name = "FILE", group = "tbl")]
    pub table: Option<PathBuf>,
    /// No configuration table: the link speed to capture at, in Mb/s.
    #[arg(long, value_name = "MBPS", group = "tbl", value_parser = speed())]
    pub speed: Option<u32>,
    /// Expected periods of the run (at least 1), written to `NAME.user.json`.
    #[arg(long, value_name = "N", value_parser = clap::value_parser!(u32).range(1..))]
    pub periods: Option<u32>,
    /// Stop after N seconds (default: at Ctrl-C; a second Ctrl-C aborts the fetch). SIGTERM and
    /// SIGHUP count as a Ctrl-C; a SIGTERM after a Ctrl-C is the same stop.
    #[arg(long, value_name = "N")]
    pub seconds: Option<u64>,
    /// Run LINE with `sh` when the End System is reserved, and start the capture when LINE has ended with
    /// 0. When it fails, or a signal ends it, no capture is made.
    #[arg(long, value_name = "LINE", value_parser = command_line)]
    pub run_before: Option<String>,
    /// Run LINE with `sh` when the capture has ended, however it ended, beside the fetch of its files.
    /// Without a capture it runs only when the command of --run-before has.
    #[arg(long, value_name = "LINE", value_parser = command_line)]
    pub run_after: Option<String>,
    /// Maximum size of the capture in MB (10^6 bytes), at least 1, its recordings together: the agent
    /// stops the capture there (default: the maximum of the capture machine; an end at that one gives
    /// status 1).
    #[arg(long, value_name = "MB")]
    pub max_size: Option<NonZeroU32>,
    /// Folder and name of the capture: `DIR/NAME`, or `DIR/NAME.scope.pcapng` for the same. Its files are
    /// `NAME-A.pcapng` and `NAME-B.pcapng`, the recordings, with `.failed` after it when the recorder did
    /// not end well, `NAME.capture.json`, the agent's note, and `NAME.table.bin`, the table; none of them
    /// may exist, except for that very table (default: a new folder in
    /// `~/Documents/softes664-scope/captures`, with the agent's name of the capture).
    #[arg(short = 'o', value_name = "OUT")]
    pub out: Option<PathBuf>,
    /// Also make a pcap from each recording, `NAME-A.pcap` and `NAME-B.pcap`.
    #[arg(long)]
    pub pcap: bool,
    /// Changes nothing: the recordings always come. Accepted for scripts that give it.
    #[arg(long)]
    pub recording: bool,
}

/// Reads `A` or `B`.
fn network() -> impl TypedValueParser<Value = Network> {
    PossibleValuesParser::new(["A", "B"]).map(|net| match net.as_str() {
        "A" => Network::A,
        _ => Network::B,
    })
}

/// Reads `10` or `100`, the speeds of [`crate::remote::proto::SPEEDS`].
fn speed() -> impl TypedValueParser<Value = u32> {
    PossibleValuesParser::new(["10", "100"]).map(|mbps| if mbps == "10" { 10 } else { 100 })
}

/// Reads the line of a command: a blank one, as from a variable that is not set, is a mistake.
fn command_line(line: &str) -> Result<String, String> {
    if line.trim().is_empty() {
        return Err("no command".into());
    }
    Ok(line.to_owned())
}

/// How often the progress line is printed while capturing.
const PROGRESS_EVERY: Duration = Duration::from_secs(10);

/// Pause between two looks for a signal and the end of `--seconds`.
const STOP_CHECK: Duration = Duration::from_millis(100);

/// A SIGTERM or SIGHUP that comes again within this time is the same one: zsh sends SIGHUP twice
/// when its terminal closes, GNU `timeout` its signal.
const SAME_SIGNAL: Duration = Duration::from_secs(2);

/// What the signals so far ask for.
#[derive(Default)]
struct Signalled {
    /// The first one: the end of the capture.
    stop: AtomicBool,
    /// The second one: the end of the fetch.
    abort: AtomicBool,
    /// One was a SIGTERM, which reaches this process alone.
    term: AtomicBool,
}

pub fn run(a: &Args) -> ExitCode {
    let signalled = Arc::default();
    let mut lines = Lines::new(a.run_before.as_deref(), a.run_after.as_deref());
    let captured = capture(a, &signalled, &mut lines);
    let mut why = lines.finish(&signalled);
    why.extend(captured.err());
    if !why.is_empty() {
        elog!("softes664-scope capture: {}", why.join("; "));
    }
    ExitCode::from(u8::from(!why.is_empty()))
}

/// The capture from its start to its files, with its commands `lines`, of which one may still run at the end.
fn capture(a: &Args, signalled: &Arc<Signalled>, lines: &mut Lines<'_>) -> Result<(), String> {
    let (speed_mbps, table) = speed_of(a)?;
    let table = table.as_ref().map(CaptureTable::bytes);
    let mut place = place_of(a, table)?;

    // Before the capture has started a signal ends the connection, with its ssh and the
    // reservation (but see `start_in`); from then on it stops the capture, and a second one aborts
    // the fetch. (ssh runs in its own process group, so the terminal's signals reach only this
    // process.)
    watch_signals(signalled)?;
    let Signalled { stop, abort, .. } = &**signalled;

    let mut s = Session::open(&a.host, Timeouts::default(), stop).map_err(|e| e.to_string())?;
    elog!("agent {}: softes664-scope {}", a.host, s.version());
    let listed = s.list(Some(stop)).map_err(|e| e.to_string())?;
    let chosen = choose(&listed, a.end_system.as_deref(), &a.channels)?;
    let channels: Vec<String> = chosen
        .iter()
        .map(|p| format!("channel {} ({})", p.network, p.name))
        .collect();
    elog!(
        "End System {}, {}",
        chosen[0].end_system,
        channels.join(", ")
    );
    let user = User {
        periods: a.periods,
        ..User::default()
    };
    place.hold(table, &user);
    let held = Held::take(&mut s, &chosen[0].end_system, stop).map_err(|e| e.to_string())?;
    if a.run_before.is_some() && !held.own {
        // else only the start would tell, when the command has run
        let wanted = [chosen[0].end_system.clone()];
        super::reserve::inside(&mut s, &held.id, &wanted, stop)?;
    }
    if let Err(why) = lines.prepare(&mut s, signalled) {
        // Without an answer it ends with the connection.
        let _ = held.release(&mut s, stop);
        return Err(why);
    }
    let start = Start {
        ports: chosen.iter().map(|p| p.name.clone()).collect(),
        speed_mbps,
        reservation: Some(held.id.clone()),
        max_mb: a.max_size,
    };
    let capture = start_in(&mut s, start, &held, signalled, lines)?;
    let ends = match a.seconds {
        Some(n) => format!("stopping after {n} s (Ctrl-C stops earlier)"),
        None => "Ctrl-C stops".to_owned(),
    };
    elog!("started {capture}; {ends}");
    if let Err(e) = place.ready(&capture) {
        elog!("softes664-scope capture: warning: {e}; the next try is before the fetch");
    }
    let limit = a.seconds.map(Duration::from_secs);
    let ended = run_to_end(&mut s, &capture, limit, stop, &held.id);
    let (finished, mut said) = ended.map_err(|e| format!("{e}; {}", held.after_loss(&capture)))?;
    let waits = finished.as_ref().is_some_and(|f| f.waits.is_some());
    if !waits {
        lines.capture_over(signalled);
    }
    // Before the fetch: the End System is free while a long file is copied.
    let released = held.release(&mut s, abort);
    ended::say(finished.as_ref(), &mut said);
    released.map_err(|e| stays(&capture, &e))?;
    if waits {
        elog!("waiting for a recorder of {capture} to end");
    }
    let settled = s.settled(finished, abort);
    let finished = settled.map_err(|e| stays(&capture, &e))?;
    if waits {
        ended::say(finished.as_ref(), &mut said);
        lines.capture_over(signalled);
    }
    bring_home(s, &capture, finished.as_ref(), place, a, abort)
}

/// Why the capture `capture` did not come home although it has ended.
fn stays(capture: &str, e: &Error) -> String {
    format!("{e}; the files of {capture} stay on the agent")
}

/// Where the files go; an error when one that is there already is in the way, or could be taken for one
/// of this capture. `table`: the bytes of `--table`, which may be there.
fn place_of(a: &Args, table: Option<&[u8]>) -> Result<Place, String> {
    let Some(out) = &a.out else {
        let captures = client::out_dir(client::home().as_deref());
        return Ok(Place::under(captures.map_err(|e| format!("{e}; give -o"))?));
    };
    let place = Place::at(out);
    let channels = if a.channels.is_empty() {
        &Network::ALL[..]
    } else {
        &a.channels
    };
    let pcaps = if a.pcap { channels } else { &[] };
    let out = out.symlink_metadata().is_ok().then(|| out.clone());
    match out.or_else(|| place.taken(pcaps, table)) {
        Some(taken) => Err(format!("{}: exists", taken.display())),
        None => Ok(place),
    }
}

/// Sends `start` in the reservation `held`, unless a signal has come; gives the capture's name. A
/// refused start releases the reservation. A signal during the start ends the wait and so the
/// reservation, with a capture that starts all the same. In the reservation of `SCOPE_RESERVATION`
/// that capture would go on: there only a second signal ends the wait, and the caller stops the capture.
fn start_in(
    s: &mut Session,
    start: Start,
    held: &Held,
    signalled: &Signalled,
    lines: &mut Lines<'_>,
) -> Result<String, String> {
    let Signalled { stop, abort, .. } = signalled;
    if stop.load(Ordering::SeqCst) {
        lines.no_capture();
        return Err(Error::Aborted.to_string());
    }
    let ends = if held.own { stop } else { abort };
    s.start(start, Some(ends)).map_err(|e| match e {
        Error::Agent { .. } => {
            lines.no_capture();
            // Without an answer it ends with the connection.
            let _ = held.release(s, stop);
            e.to_string()
        }
        e => format!("{e}; {}", held.after_lost_start()),
    })
}

/// Brings the files of the capture `capture`, which has ended as `finished` says, to `place`, makes the
/// pcaps when `--pcap` is among the arguments `a`, and prints the lines for the record of a run and what
/// was written, the recordings last.
///
/// # Errors
/// Why the capture is not good, or not here.
fn bring_home(
    mut s: Session,
    capture: &str,
    finished: Option<&Finished>,
    mut place: Place,
    a: &Args,
    abort: &AtomicBool,
) -> Result<(), String> {
    let mut why = ended::verdict(finished, a.max_size.is_some());
    elog!("fetching {capture} (Ctrl-C aborts and keeps it on the agent)");
    let brought = s.bring(capture, finished, &mut place, &mut |_, _| (), abort);
    let brought = match brought {
        Ok(brought) => brought,
        Err(gone @ Error::Gone(_)) => {
            why.push(gone.to_string());
            return Err(why.join("; "));
        }
        Err(e) => return Err(stays(capture, &e)),
    };
    drop(s);
    let note = brought.read_note();
    for line in note.iter().flat_map(record) {
        let _ = writeln!(io::stdout(), "{line}");
    }
    for (name, e) in &brought.left {
        elog!("softes664-scope capture: warning: deleting {name} on the agent: {e}");
    }
    let is_whole = note.as_ref().is_some_and(|n| brought.lacks(n).is_empty());
    if !brought.recordings.is_empty() && !is_whole {
        let missing = if note.is_some() {
            "not every channel has a recording".to_owned()
        } else {
            let why = finished.and_then(|f| f.missing.get(NOTE));
            let why = why.map_or_else(String::new, |why| format!(" ({why})"));
            format!(
                "the agent's note of {capture} is missing: the viewer cannot line up A and B{why}"
            )
        };
        elog!("softes664-scope capture: warning: {missing}");
    }
    for f in place.written().iter().chain(&brought.note) {
        wrote(f, None);
    }
    let mut frames = Vec::new();
    for (net, recording) in &brought.recordings {
        let mut in_pcap = None;
        if a.pcap {
            match client::make_pcap(&recording.path, &place.pcap(*net), abort) {
                Ok((made, n, cut)) => {
                    wrote(&made, Some(n));
                    let path = made.path.display();
                    why.extend(cut.map(|cut| format!("{path} ends early: {cut}")));
                    in_pcap = Some(n);
                }
                Err(e) => why.push(format!("no pcap of channel {net}: {e}")),
            }
        }
        frames.push(in_pcap.or_else(|| client::count_frames(&recording.path, abort)));
    }
    for ((_, recording), frames) in brought.recordings.iter().zip(frames) {
        wrote(recording, frames);
    }
    let told = finished.is_some_and(|f| f.without_recording().next().is_some());
    if brought.recordings.is_empty() && !told {
        why.push(format!("no recording of {capture} is on the agent"));
    }
    let missing = brought.missing.iter();
    why.extend(missing.map(|net| format!("no recording of channel {net} is on the agent")));
    if why.is_empty() {
        Ok(())
    } else {
        Err(why.join("; "))
    }
}

/// Prints that the file `f` was written, with the number of its `frames` when it is known.
fn wrote(f: &Fetched, frames: Option<u64>) {
    let frames = frames.map_or(String::new(), |n| format!("{n} frames, "));
    let _ = writeln!(
        io::stdout(),
        "wrote {}: {frames}{} bytes, sha256 {}",
        f.path.display(),
        f.size,
        f.sha256
    );
}

/// The speed of the capture: `--speed`, or that of the table of `--table`, which is read, checked and given
/// too. (clap's group allows exactly one of the two.)
fn speed_of(a: &Args) -> Result<(u32, Option<CaptureTable>), String> {
    match (a.speed, &a.table) {
        (Some(mbps), _) => Ok((mbps, None)),
        (None, Some(file)) => {
            let table = CaptureTable::read(file).map_err(|e| e.to_string())?;
            Ok((table.speed_mbps(), Some(table)))
        }
        (None, None) => Err("one of --table and --speed is needed".into()),
    }
}

/// The ports to capture on, network A first: the `channels` of the End System `name`, all it has
/// when none is given. Without `name` the agent must have a single End System.
fn choose<'a>(
    ports: &'a [PortInfo],
    name: Option<&str>,
    channels: &[Network],
) -> Result<Vec<&'a PortInfo>, String> {
    let names = client::end_systems(ports);
    let name = match (name, &names[..]) {
        (Some(name), _) if names.contains(&name) => name,
        (_, []) => return Err("the agent has no port".into()),
        (Some(name), _) => {
            return Err(format!(
                "the agent has no End System {name}; it has {}",
                names.join(", ")
            ));
        }
        (None, [only]) => only,
        (None, _) => {
            return Err(format!(
                "the agent has several End Systems; choose one with --end-system: {}",
                names.join(", ")
            ));
        }
    };
    let has = client::ports_of(ports, name);
    let lacks = |net: &&Network| has.iter().all(|p| p.network != **net);
    if let Some(missing) = channels.iter().find(lacks) {
        let has: Vec<String> = has.iter().map(|p| p.network.to_string()).collect();
        return Err(format!(
            "End System {name} has no channel {missing}; it has {}",
            has.join(" and ")
        ));
    }
    Ok(has
        .into_iter()
        .filter(|p| channels.is_empty() || channels.contains(&p.network))
        .collect())
}

/// Counts the signals of [`signals::ending`] together: the first sets `stop`, the second `abort`
/// (but see [`SAME_SIGNAL`]). A SIGTERM after a SIGINT is no second one: a script that stops the
/// capture with SIGINT may send SIGTERM after it, to be sure.
fn watch_signals(signalled: &Arc<Signalled>) -> Result<(), String> {
    let mut signals =
        Signals::new(signals::ending()).map_err(|e| format!("signal handler: {e}"))?;
    let signalled = Arc::clone(signalled);
    thread::spawn(move || {
        let mut first = None;
        for signal in signals.forever() {
            let name = match signal {
                SIGTERM => "SIGTERM",
                SIGHUP => "SIGHUP",
                _ => "Ctrl-C",
            };
            if signal == SIGTERM {
                signalled.term.store(true, Ordering::SeqCst);
            }
            // The flag first: a terminal that takes no output must not hold it up.
            match first {
                None => {
                    first = Some((signal, Instant::now()));
                    signalled.stop.store(true, Ordering::SeqCst);
                    elog!("\n{name}: stopping (again to abort the fetch)");
                }
                Some((same, at))
                    if signal == same && signal != SIGINT && at.elapsed() < SAME_SIGNAL => {}
                Some((SIGINT, _)) if signal == SIGTERM => {}
                Some(_) => {
                    signalled.abort.store(true, Ordering::SeqCst);
                    elog!("\n{name}: aborting");
                }
            }
        }
    });
    Ok(())
}

/// Follows the capture `capture` until the agent or somebody else has stopped it, or stops it (in the
/// reservation `reservation`) once `limit` has passed or `stop` is set; prints progress and, once each,
/// what fails meanwhile. Gives how the capture ended, as [`Session::finish`] does, and the failures it
/// printed.
fn run_to_end(
    s: &mut Session,
    capture: &str,
    limit: Option<Duration>,
    stop: &AtomicBool,
    reservation: &str,
) -> Result<(Option<Finished>, Vec<String>), Error> {
    let t0 = Instant::now();
    let is_over = || stop.load(Ordering::SeqCst) || limit.is_some_and(|l| t0.elapsed() >= l);
    let mut progress = Progress::new();
    let mut said = Vec::new();
    loop {
        // Asked before the status, so that one more status follows the end of the wait: it has
        // what failed until then.
        let over = is_over();
        let running = match s.follow(capture)? {
            Followed::Running(running) => running,
            Followed::Ended(finished) => {
                let is_full = finished
                    .as_ref()
                    .is_some_and(|f| f.reached_max_mb.is_some());
                if !is_full {
                    elog!(
                        "{capture} was stopped elsewhere (its reservation has ended, or a client that \
                         has the reservation's id stopped it)"
                    );
                }
                return Ok((finished, said));
            }
        };
        for failure in running.errors.iter().skip(said.len()) {
            elog!("agent: {failure}");
            said.push(failure.clone());
        }
        if over {
            elog!("stopping");
            return Ok((s.finish(capture, reservation)?, said));
        }
        if let Some(line) = progress.line(t0.elapsed(), &running) {
            elog!("{line}");
        }
        let next = Instant::now() + STATUS_EVERY;
        while Instant::now() < next && !is_over() {
            thread::sleep(STOP_CHECK);
        }
    }
}

/// When the next progress line is due, as time since the capture was first followed.
struct Progress(Duration);

impl Progress {
    fn new() -> Self {
        Self(PROGRESS_EVERY)
    }

    /// The line about `running` at `now`, when one is due: `10 s: frames cap0 500, cap1 500, 90000
    /// bytes`, its time by the agent's clock.
    fn line(&mut self, now: Duration, running: &Running) -> Option<String> {
        if now < self.0 {
            return None;
        }
        self.0 = now + PROGRESS_EVERY;
        Some(format!(
            "{} s: frames {}, {} bytes",
            running.elapsed_ms / 1000,
            fmt_counts(&running.frames),
            running.size
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args() -> Args {
        Args {
            host: Address::Unix("/run/agent.sock".into()),
            end_system: Some("es-1".into()),
            channels: Vec::new(),
            table: None,
            speed: None,
            periods: None,
            seconds: None,
            run_before: None,
            run_after: None,
            max_size: None,
            out: None,
            pcap: false,
            recording: false,
        }
    }

    #[test]
    fn a_progress_line_comes_every_ten_seconds() {
        let running = Running {
            capture: "x".into(),
            end_system: "es-1".into(),
            ports: vec!["cap0".into(), "cap1".into()],
            elapsed_ms: 10_400,
            frames: [("cap0".into(), Some(500)), ("cap1".into(), Some(499))].into(),
            size: 90_000,
            max_mb: 2000,
            errors: Vec::new(),
        };
        let mut progress = Progress::new();
        let at = [0, 9_900, 10_100, 11_000, 20_000, 20_100, 29_000, 30_200];
        let due = at.map(|ms| progress.line(Duration::from_millis(ms), &running));
        let line = || Some("10 s: frames cap0 500, cap1 499, 90000 bytes".to_owned());
        assert_eq!(due, [None, None, line(), None, None, line(), None, line()]);
    }

    /// `capture` with `args` after the mandatory ones, as clap parses it.
    fn parse(args: &[&str]) -> Result<Args, clap::Error> {
        parse_all(&[&["--table", "t.bin"], args].concat())
    }

    /// `capture --host ssh://bench` with `args`, as clap parses it.
    fn parse_all(args: &[&str]) -> Result<Args, clap::Error> {
        #[derive(clap::Parser)]
        struct Cli {
            #[command(flatten)]
            a: Args,
        }
        let base = ["capture", "--host", "ssh://bench"];
        <Cli as clap::Parser>::try_parse_from(base.iter().chain(args)).map(|c| c.a)
    }

    #[test]
    fn speed_stands_in_for_the_table() {
        for mbps in crate::remote::proto::SPEEDS {
            let a = parse_all(&["--speed", &mbps.to_string()]).unwrap();
            assert_eq!(speed_of(&a), Ok((mbps, None)));
        }
        let e = parse(&["--speed", "100"]).unwrap_err();
        assert_eq!(e.kind(), clap::error::ErrorKind::ArgumentConflict, "{e}");
    }

    #[test]
    fn periods_is_at_least_one() {
        assert_eq!(parse(&[]).unwrap().periods, None);
        assert_eq!(parse(&["--periods", "1"]).unwrap().periods, Some(1));
        assert_eq!(
            parse(&["--periods", "4294967295"]).unwrap().periods,
            Some(u32::MAX)
        );
        for bad in ["0", "-3", "4294967296", "x"] {
            let e = parse(&[&format!("--periods={bad}")]).unwrap_err();
            assert_eq!(
                e.kind(),
                clap::error::ErrorKind::ValueValidation,
                "{bad}: {e}"
            );
        }
    }

    #[test]
    fn max_size_is_a_whole_number_of_mb_from_one_on() {
        assert_eq!(parse(&[]).unwrap().max_size, None);
        let given = parse(&["--max-size", "500"]).unwrap().max_size;
        assert_eq!(given.map(NonZeroU32::get), Some(500));
        for bad in ["0", "-1", "2GB"] {
            let e = parse(&[&format!("--max-size={bad}")]).unwrap_err();
            let kind = clap::error::ErrorKind::ValueValidation;
            assert_eq!(e.kind(), kind, "{bad}: {e}");
        }
    }

    /// Ports as `name`, End System and network; the rest does not matter for the choice.
    fn ports(of: &[(&str, &str, Network)]) -> Vec<PortInfo> {
        of.iter()
            .map(|&(name, end_system, network)| PortInfo {
                name: name.into(),
                end_system: end_system.into(),
                network,
                link: false,
            })
            .collect()
    }

    #[test]
    fn channels_of_the_chosen_end_system() {
        use Network::{A, B};
        let one = ports(&[("cap1", "es-1", B), ("cap0", "es-1", A)]);
        let two = ports(&[("s", "es-2", B), ("cap1", "es-1", B), ("cap0", "es-1", A)]);
        let choose = |ports: &[PortInfo], name: Option<&str>, channels: &[Network]| {
            let chosen = choose(ports, name, channels)?;
            let names: Vec<&str> = chosen.iter().map(|p| p.name.as_str()).collect();
            Ok(names.join(" "))
        };
        let ok = |names: &str| Ok::<_, String>(names.to_owned());
        assert_eq!(choose(&one, None, &[]), ok("cap0 cap1"), "A first");
        assert_eq!(choose(&one, None, &[B]), ok("cap1"));
        assert_eq!(choose(&one, None, &[B, A, B]), ok("cap0 cap1"));
        assert_eq!(choose(&two, Some("es-1"), &[]), ok("cap0 cap1"));
        assert_eq!(choose(&two, Some("es-2"), &[]), ok("s"));
        for (ports, name, channels, why) in [
            (
                &two,
                None,
                &[][..],
                "the agent has several End Systems; choose one with --end-system: es-2, es-1",
            ),
            (
                &two,
                Some("es-3"),
                &[],
                "the agent has no End System es-3; it has es-2, es-1",
            ),
            (
                &two,
                Some("es-2"),
                &[B, A],
                "End System es-2 has no channel A; it has B",
            ),
        ] {
            assert_eq!(choose(ports, name, channels), Err(why.to_owned()));
        }
        assert!(choose(&[], None, &[]).is_err());
    }

    #[test]
    fn missing_table_file_is_named() {
        let a = Args {
            table: Some(PathBuf::from("/no/such.table.bin")),
            ..args()
        };
        let e = speed_of(&a).unwrap_err();
        assert!(e.contains("/no/such.table.bin"), "{e}");
    }
}
