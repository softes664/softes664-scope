// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! `capture`: one capture through the agent at an address, from start to the verified local
//! file. Ctrl-C (or `--seconds`) stops the capture; the file is fetched, its sha256 checked, and
//! only then the agent's copy deleted. A second Ctrl-C aborts the fetch and keeps that copy.
//! SIGTERM and SIGHUP count as a Ctrl-C does, and a SIGTERM after a SIGINT is the same stop.
//! `--speed` captures without a configuration table.
//!
//! The End System is reserved for this capture from before the start until the capture has ended,
//! so that nobody else stops it; in a reservation (`SCOPE_RESERVATION`, as `reserve` sets it)
//! nothing is taken or released. The id goes with the `start` and the `stop`. When the reservation
//! ends first, the agent ends the capture, and its file is fetched all the same.
//!
//! `--pcap` fetches the pcap of each port as well, `--recording` the recorder's own file, and either
//! then ends with status 1 when a port failed or its drops are unknown. A stop that kept the file whole
//! but could not put back a card fetches the files as usual and then ends with status 1; so does one
//! that lost the file, with `--recording`, for the files it asked for.

// They panic when the output is gone; `say!` does not.
#![deny(clippy::print_stdout, clippy::print_stderr)]

use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use clap::builder::{PossibleValuesParser, TypedValueParser};
use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};
use signal_hook::iterator::Signals;

use crate::remote::address::Address;
use crate::remote::client::{
    self, CaptureTable, Error, Followed, Request, STATUS_EVERY, Session, TableSource, Timeouts,
};
use crate::remote::proto::{Beside, FileInfo, Network, Outcome, PortInfo, Running, Start};
use crate::signals;

mod beside;
mod ended;
mod held;

use ended::Ended;
use held::Held;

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
    /// Configuration table on this machine (sent to the agent).
    #[arg(long, value_name = "FILE", group = "tbl")]
    pub table: Option<PathBuf>,
    /// Configuration table on the host (under a table root).
    #[arg(long, value_name = "PATH", group = "tbl")]
    pub host_table: Option<String>,
    /// Use the newest table the agent lists (by modification time).
    #[arg(long, group = "tbl")]
    pub newest_host_table: bool,
    /// No configuration table: the link speed to capture at, in Mb/s.
    #[arg(long, value_name = "MBPS", group = "tbl", value_parser = speed())]
    pub speed: Option<u32>,
    /// Expected periods of the run (at least 1), written to the file.
    #[arg(long, value_name = "N", value_parser = clap::value_parser!(u32).range(1..))]
    pub periods: Option<u32>,
    /// Stop after N seconds (default: at Ctrl-C; a second Ctrl-C aborts the fetch). SIGTERM and
    /// SIGHUP count as a Ctrl-C; a SIGTERM after a Ctrl-C is the same stop.
    #[arg(long, value_name = "N")]
    pub seconds: Option<u64>,
    /// Output file (default: `~/Documents/softes664-scope/captures/<name>`).
    #[arg(short = 'o', value_name = "OUT")]
    pub out: Option<PathBuf>,
    /// Also fetch a pcap of each port, as `<stem>-A.pcap` and `<stem>-B.pcap`
    /// beside OUT (the stem: OUT without `.scope.pcapng`); then status 1 when a port failed or its
    /// drops are unknown, once every file is fetched.
    #[arg(long)]
    pub pcap: bool,
    /// Also fetch the recorder's own file of each port, unchanged, as `<stem>-A.pcapng` and
    /// `<stem>-B.pcapng` beside OUT, with `.failed` after it when its recorder did not end well; print
    /// the sha256 of the agent's configuration file and when each step was done; then status 1 as with
    /// `--pcap`.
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

/// How often the progress line is printed while capturing.
const PROGRESS_EVERY: Duration = Duration::from_secs(10);

/// Pause between two looks for a signal and the end of `--seconds`.
const STOP_CHECK: Duration = Duration::from_millis(100);

/// A SIGTERM or SIGHUP that comes again within this time is the same one: zsh sends SIGHUP twice
/// when its terminal closes, GNU `timeout` its signal.
const SAME_SIGNAL: Duration = Duration::from_secs(2);

pub fn run(a: &Args) -> ExitCode {
    match capture(a) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            elog!("softes664-scope capture: {e}");
            ExitCode::FAILURE
        }
    }
}

fn capture(a: &Args) -> Result<(), String> {
    let home = client::home();
    if let Some(out) = &a.out
        && out.symlink_metadata().is_ok()
    {
        return Err(format!("{}: exists", out.display()));
    }
    let table = table_arg(a)?;

    // Before the capture has started a signal ends the connection, with its ssh and the
    // reservation (but see `start_in`); from then on it stops the capture, and a second one aborts
    // the fetch. (ssh runs in its own process group, so the terminal's signals reach only this
    // process.)
    let stop = Arc::new(AtomicBool::new(false));
    let abort = Arc::new(AtomicBool::new(false));
    watch_signals(&stop, &abort)?;

    let mut s = Session::open(&a.host, Timeouts::default(), &stop).map_err(|e| e.to_string())?;
    elog!("agent {}: softes664-scope {}", a.host, s.version());
    let listed = s.list(Some(&stop)).map_err(|e| e.to_string())?;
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
    let nets: Vec<Network> = chosen.iter().map(|p| p.network).collect();
    let beside = files_beside(a, &nets);
    if let Some(taken) = a.out.as_ref().and_then(|out| client::taken(out, &beside)) {
        return Err(format!("{}: exists", taken.display()));
    }
    let ports = chosen.iter().map(|p| p.name.clone()).collect();
    let start = start_of(&mut s, a, table, request(a, ports), &stop)?;
    let held = Held::take(&mut s, &chosen[0].end_system, &stop).map_err(|e| e.to_string())?;
    let file = start_in(&mut s, start, &held, &stop, &abort)?;
    if let Some(n) = a.seconds {
        elog!("started {file}; stopping after {n} s (Ctrl-C stops earlier)");
    } else {
        elog!("started {file}; Ctrl-C stops");
    }
    let limit = a.seconds.map(Duration::from_secs);
    let (outcome, said) = run_to_end(&mut s, &file, limit, &stop, &held.id)
        .map_err(|e| format!("{e}; {}", held.after_loss(&file)))?;
    // Before the fetch: the End System is free while a long file is copied.
    let released = held.release(&mut s, &abort);
    let ended = Ended {
        file: &file,
        outcome: outcome.as_ref(),
        beside: &beside,
    };
    if let Some(error) = ended.without_file()
        && !a.recording
    {
        // The message says what became of the file (set aside, not fetchable).
        return Err(format!("the capture failed: {error}"));
    }
    ended.say(&said);
    for line in ended.record() {
        // before the fetch, which may take long or fail
        let _ = writeln!(io::stdout(), "{line}");
    }
    released.map_err(|e| format!("{e}; {file} stays on the agent"))?;
    let dest = match &a.out {
        Some(o) => o.clone(),
        None => client::free_set(
            &client::out_dir(home.as_deref()).map_err(|e| format!("{e}; give -o"))?,
            &file,
            &beside,
        ),
    };
    fetch_all(s, &ended, &dest, &abort)
}

/// The files asked for beside the capture file, for the ports on the networks `nets`.
fn files_beside(a: &Args, nets: &[Network]) -> Vec<(Beside, Network)> {
    [(a.pcap, Beside::Pcap), (a.recording, Beside::Recording)]
        .into_iter()
        .filter(|&(asked, _)| asked)
        .flat_map(|(_, kind)| nets.iter().map(move |&net| (kind, net)))
        .collect()
}

/// Sends `start` in the reservation `held`, unless `stop` is set; gives the capture's file name. A
/// refused start releases the reservation. A `stop` during the start ends the wait and so the
/// reservation, with a capture that starts all the same. In the reservation of `SCOPE_RESERVATION`
/// that capture would go on: there only `abort` ends the wait, and the caller stops the capture.
fn start_in(
    s: &mut Session,
    start: Start,
    held: &Held,
    stop: &AtomicBool,
    abort: &AtomicBool,
) -> Result<String, String> {
    if stop.load(Ordering::SeqCst) {
        return Err(Error::Aborted.to_string());
    }
    let start = Start {
        reservation: Some(held.id.clone()),
        ..start
    };
    let ends = if held.own { stop } else { abort };
    s.start(start, Some(ends)).map_err(|e| match e {
        Error::Agent { .. } => {
            // Without an answer it ends with the connection.
            let _ = held.release(s, stop);
            e.to_string()
        }
        e => format!("{e}; {}", held.after_lost_start()),
    })
}

/// Fetches the capture's file to `dest`, if it has one, and the files asked for beside it, each
/// verified, deletes the agent's copies unless `abort` is set, and prints what was written.
fn fetch_all(mut s: Session, e: &Ended, dest: &Path, abort: &AtomicBool) -> Result<(), String> {
    let file = e.file;
    // Known before the fetch: a file the agent named wrongly fetches nothing.
    let places = beside::places(e, &stored(&mut s, e)?, dest)?;
    let unfound = beside::unfound(e, &places);
    // Taken by somebody else meanwhile: the others are fetched all the same.
    let mut gone = Vec::new();
    let mut fetched = None;
    if e.without_file().is_none() {
        elog!("fetching {file} (Ctrl-C aborts and keeps it on the agent)");
        match s.fetch(file, dest, abort) {
            Ok(f) => fetched = Some(f),
            Err(Error::Gone(_)) => gone.push(file.to_owned()),
            Err(e) => return Err(format!("{e}; {file} stays on the agent")),
        }
    }
    let (others, others_gone) = beside::fetch(&mut s, places, abort)
        .map_err(|e| format!("{e}; {file} and the files beside it stay on the agent"))?;
    gone.extend(others_gone);
    if abort.load(Ordering::SeqCst) {
        elog!("softes664-scope capture: aborted after the fetch: {file} stays on the agent");
    } else {
        let main = fetched.is_some().then_some(file);
        for name in main
            .into_iter()
            .chain(others.iter().map(|g| g.name.as_str()))
        {
            if let Err(e) = s.discard(name) {
                elog!("softes664-scope capture: warning: deleting {name} on the agent: {e}");
            }
        }
    }
    drop(s);
    let frames = e.totals().map_or(String::new(), |t| {
        format!("{} frames, ", t.frames.values().sum::<u64>())
    });
    let mut out = io::stdout();
    let main = fetched.as_ref().map(|f| (f, frames.as_str()));
    for (f, frames) in main
        .into_iter()
        .chain(others.iter().map(|g| (&g.fetched, "")))
    {
        let path = f.path.display();
        let _ = writeln!(
            out,
            "wrote {path}: {frames}{} bytes, sha256 {}",
            f.size, f.sha256
        );
    }
    let mut why = e.verdict();
    why.extend(unfound);
    why.extend(gone.into_iter().map(|name| Error::Gone(name).to_string()));
    if why.is_empty() {
        Ok(())
    } else {
        Err(why.join("; "))
    }
}

/// The files on the agent when they are needed: for the recordings of a capture whose end is not known.
fn stored(s: &mut Session, e: &Ended) -> Result<Vec<FileInfo>, String> {
    if e.outcome.is_some() || !e.asked(Beside::Recording) {
        return Ok(Vec::new());
    }
    let files = s.files();
    files.map_err(|err| format!("{err}; the files of {} stay on the agent", e.file))
}

/// The table asked for (reads and checks `--table`); `None` for `--newest-host-table`, chosen from
/// the agent's `tables` after connecting, and for `--speed`. (clap's group allows exactly one of
/// the four.)
fn table_arg(a: &Args) -> Result<Option<TableSource>, String> {
    match (&a.table, &a.host_table) {
        (Some(f), _) => CaptureTable::read(f)
            .map(|t| Some(TableSource::Local(Box::new(t))))
            .map_err(|e| e.to_string()),
        (None, Some(p)) => Ok(Some(TableSource::Host(p.into()))),
        (None, None) => Ok(None),
    }
}

/// The `start` of `request`: at `--speed` without a table, else with `table`, from the agent when
/// it is there; `None` is the newest table the agent lists. `stop` aborts the table's transfer.
fn start_of(
    s: &mut Session,
    a: &Args,
    table: Option<TableSource>,
    request: Request,
    stop: &AtomicBool,
) -> Result<Start, String> {
    if let Some(mbps) = a.speed {
        return Ok(request.at_speed(mbps));
    }
    let table = if let Some(t) = table {
        t
    } else {
        let tables = s.tables(Some(stop)).map_err(|e| e.to_string())?;
        let t = tables.first().ok_or("the agent lists no tables")?;
        elog!("table {} ({} bytes)", t.path, t.size);
        TableSource::Host(t.path.clone().into())
    };
    let table = s.table(table, stop).map_err(|e| e.to_string())?;
    Ok(request.with(&table))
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

/// What the arguments ask for on `ports`, in no reservation yet ([`start_in`] adds it).
fn request(a: &Args, ports: Vec<String>) -> Request {
    Request {
        ports,
        note: None,
        periods: a.periods,
        pcap: a.pcap,
        recording: a.recording,
    }
}

/// Counts the signals of [`signals::ending`] together: the first sets `stop`, the second `abort`
/// (but see [`SAME_SIGNAL`]). A SIGTERM after a SIGINT is no second one: a script that stops the
/// capture with SIGINT may send SIGTERM after it, to be sure.
fn watch_signals(stop: &Arc<AtomicBool>, abort: &Arc<AtomicBool>) -> Result<(), String> {
    let mut signals =
        Signals::new(signals::ending()).map_err(|e| format!("signal handler: {e}"))?;
    let (stop, abort) = (Arc::clone(stop), Arc::clone(abort));
    thread::spawn(move || {
        let mut first = None;
        for signal in signals.forever() {
            let name = match signal {
                SIGTERM => "SIGTERM",
                SIGHUP => "SIGHUP",
                _ => "Ctrl-C",
            };
            // The flag first: a terminal that takes no output must not hold it up.
            match first {
                None => {
                    first = Some((signal, Instant::now()));
                    stop.store(true, Ordering::SeqCst);
                    elog!("\n{name}: stopping (again to abort the fetch)");
                }
                Some((same, at))
                    if signal == same && signal != SIGINT && at.elapsed() < SAME_SIGNAL => {}
                Some((SIGINT, _)) if signal == SIGTERM => {}
                Some(_) => {
                    abort.store(true, Ordering::SeqCst);
                    elog!("\n{name}: aborting");
                }
            }
        }
    });
    Ok(())
}

/// Follows the capture `file` until it was stopped elsewhere, or stops it (in the reservation
/// `reservation`) once `limit` has passed or `stop` is set; prints progress and, once each, what
/// fails meanwhile. Gives how it ended, as [`Session::finish`] does, and the failures it printed.
fn run_to_end(
    s: &mut Session,
    file: &str,
    limit: Option<Duration>,
    stop: &AtomicBool,
    reservation: &str,
) -> Result<(Option<Outcome>, Vec<String>), Error> {
    let t0 = Instant::now();
    let is_over = || stop.load(Ordering::SeqCst) || limit.is_some_and(|l| t0.elapsed() >= l);
    let mut progress = Progress::new();
    let mut said = Vec::new();
    loop {
        // Asked before the status, so that one more status follows the end of the wait: it has
        // what failed until then.
        let over = is_over();
        let running = match s.follow(file)? {
            Followed::Running(running) => running,
            Followed::Ended(outcome) => {
                elog!(
                    "{file} was stopped elsewhere (its reservation has ended, or a client that has \
                     the reservation's id stopped it)"
                );
                return Ok((outcome, said));
            }
        };
        for failure in running.errors.iter().skip(said.len()) {
            elog!("agent: {failure}");
            said.push(failure.clone());
        }
        if over {
            elog!("stopping");
            return Ok((s.finish(file, reservation)?, said));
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
        let frames = running.frames.iter();
        let per: Vec<String> = frames.map(|(port, n)| format!("{port} {n}")).collect();
        Some(format!(
            "{} s: frames {}, {} bytes",
            running.elapsed_ms / 1000,
            per.join(", "),
            running.bytes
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
            host_table: Some("/t/x.bin".into()),
            newest_host_table: false,
            speed: None,
            periods: None,
            seconds: None,
            out: None,
            pcap: false,
            recording: false,
        }
    }

    #[test]
    fn start_from_arguments() {
        let a = args();
        let table = table_arg(&a).unwrap().unwrap();
        assert_eq!(table, TableSource::Host("/t/x.bin".into()));
        let s = request(&a, vec!["cap0".into(), "cap1".into()]);
        assert_eq!(s.ports, ["cap0", "cap1"]);
        assert_eq!(s.periods, None);
        let a = Args {
            periods: Some(40),
            ..args()
        };
        let s = request(&a, Vec::new());
        assert_eq!(s.periods, Some(40));
    }

    #[test]
    fn a_progress_line_comes_every_ten_seconds() {
        let running = Running {
            file: "x.scope.pcapng".into(),
            end_system: "es-1".into(),
            ports: vec!["cap0".into(), "cap1".into()],
            elapsed_ms: 10_400,
            frames: [("cap0".into(), 500), ("cap1".into(), 499)].into(),
            bytes: 90_000,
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
            assert_eq!(
                (a.speed, &a.table, &a.host_table),
                (Some(mbps), &None, &None)
            );
            assert!(!a.newest_host_table);
            assert_eq!(table_arg(&a).unwrap(), None);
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
            host_table: None,
            ..args()
        };
        let e = table_arg(&a).unwrap_err();
        assert!(e.contains("/no/such.table.bin"), "{e}");
    }

    #[test]
    fn newest_host_table_leaves_the_table_open() {
        let a = Args {
            host_table: None,
            newest_host_table: true,
            ..args()
        };
        assert_eq!(table_arg(&a).unwrap(), None);
    }
}
