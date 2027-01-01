// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Stand-in for the capture recorder in the agent tests.
//!
//! Takes the request of the real one (`softes664-capture-agent --interface NAME --config FILE
//! --output FILE [--mode adapter|host]`), and reads it, the configuration file and writes the
//! recording with the recorder's own code, so neither the command line nor the form of the file can
//! differ. The frames are those of `tests/data/tx_100.pcap`, at 10 times their speed, then none
//! until it is stopped. In mode adapter there are readings of the clock of its card among them, one
//! at the begin, one after every 100 frames, one at the end. SIGINT and SIGTERM stop it: it ends the
//! file with its totals and exits 0. Its
//! card is that of the first line of the configuration file with the mode asked for (`adapter`
//! without `--mode`); no such line is refused, exit status 2.
//!
//! Behaviour per interface from `SCOPE_FAKE` = `<interface>=<mode>[,<mode>];...` (so no TEXT has a
//! comma or a semicolon). Before the recording:
//!
//! - `refuse:TEXT`: refuses with TEXT as the cause, exit status 2;
//! - `refuse_late:TEXT`: the same after its empty file was there for 300 ms; the file is gone then;
//! - `stuck`: from the very beginning a child of it, `fake_recorder held NAME`, holds the lock of the
//!   port (its standard input) until it is killed, whatever ends the stand-in: to the agent a
//!   recorder that no signal ends;
//! - `setup_ms:N`: takes N ms before it makes its file; a stop meanwhile is a refusal;
//! - `early_signal:N`: in its first N ms a stop ends it by the signal, without a line;
//! - `no_file`, `empty_file`: makes no file, or leaves it empty, until a stop, a refusal then;
//! - `abort_first:TEXT`: gives up with TEXT as the cause, exit status 1, its file empty;
//! - `line:STATUS:TEXT`: ends with STATUS and TEXT as its whole line, by the signal S when STATUS is
//!   128 + S; at once, or in place of the end that `exit_after` gives.
//!
//! While it records:
//!
//! - `exit_after:N`: gives up after N frames, exit status 1, without totals in the file;
//! - `net:B`: the last source MAC byte becomes `0x40`;
//! - `shift_ns:N`: stamps shifted by N ns;
//! - `idle`: no frames;
//! - `from:PATH`: no frame before the file PATH exists;
//! - `ignore_int`: SIGINT, SIGTERM and SIGHUP are ignored, only SIGKILL ends it;
//! - `speed:N`: N times the speed of the frames (1: they last 5 s) instead of 10;
//! - `loop`: the frames again and again, their stamps and sequence numbers going on;
//! - `nopace`: the frames as fast as it can;
//! - `live:T`: the frames again and again as an End System sends them that began at T, ns since the
//!   Unix epoch: stamped so, and only those sent while it records;
//! - `miss_ms:N`: with `live`, the first frame sent N ms after its first one or later that is no
//!   fragment is not in the file;
//! - `cut_writes`: every block is written in two pieces, now and then 60 ms apart;
//! - `bad_block:N`: after N frames comes a block that nobody can read, and the frames go on;
//! - `bad_start`: its file begins with that block;
//! - `tee:PATH`: writes all that it writes to its file to the file PATH too.
//!
//! From the stop on:
//!
//! - `burst:N`: N more frames at once;
//! - `go_on_ms:N`: records for N ms more;
//! - `stop_ms:N`: takes N ms to end;
//! - `drops:K`, `ifdrops:I`: the totals say K frames dropped by the socket, I by the card;
//! - `no_carrier`: gives up as without a link, exit status 1, without totals;
//! - `take_back`: writes the totals, takes them back 200 ms later and gives up, exit status 1;
//! - `cut_end`: the block of the totals is cut in the middle, exit status 0.
//!
//! Where it leaves a file it gives up, exit status 1, when the output path does not name that file
//! any more at its end.

use std::collections::HashMap;
use std::fs::File;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::str::FromStr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use scope_core::model::RawChannel;
use scope_core::table::PERIOD_NS;
use scope_file::pcap;
use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};
use softes664_capture_agent::clock::Reading;
use softes664_capture_agent::config::Config;
use softes664_capture_agent::ends::{Abort, End, OsError, PROGRAM, Refusal, VERSION};
use softes664_capture_agent::environment::BootId;
use softes664_capture_agent::output::{self, Output, OutputFile};
use softes664_capture_agent::pcapng::{
    ClockBlock, Packet, Section, Totals, clock_block, enhanced_packet, first_blocks, statistics,
};
use softes664_capture_agent::request::{self, Mode, Request};
use softes664_capture_agent::setup_line;

/// The frames.
const TX_100: &[u8] = include_bytes!("../../../tests/data/tx_100.pcap");

/// Schedule periods in them.
const PERIODS: i64 = 40;

/// Their speed-up without `speed:N`.
const SPEED: i64 = 10;

/// Poll step while pacing or idle.
const STEP: Duration = Duration::from_millis(5);

/// How long the empty file of `refuse_late` is there.
const EMPTY_FOR: Duration = Duration::from_millis(300);

/// How long the totals of `take_back` are in the file.
const TOTALS_FOR: Duration = Duration::from_millis(200);

/// With `cut_writes`, the time between the two pieces of every so manyth block.
const CUT_FOR: Duration = Duration::from_millis(60);
const CUT_EVERY: u64 = 200;

/// The frames between two readings of the clock of the card, and the boot of its host.
const CLOCK_EVERY: u64 = 100;
const BOOT_ID: &str = "0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0";

/// The card when no line of the configuration file has the mode.
const CARD: &str = "8086:1521";

/// The one argument before the name with which the child of `stuck` runs, and how long it runs at most.
const HELD: &str = "held";
const HELD_FOR: Duration = Duration::from_secs(60);

/// The block of `bad_block`: its two lengths differ.
const BAD_BLOCK: [u8; 16] = [6, 0, 0, 0, 16, 0, 0, 0, 0, 0, 0, 0, 20, 0, 0, 0];

#[derive(Debug, Default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent switches of the stand-in"
)]
struct Modes {
    refuse: Option<String>,
    refuse_late: Option<String>,
    stuck: bool,
    setup: Duration,
    early_signal: Duration,
    no_file: bool,
    empty_file: bool,
    abort_first: Option<String>,
    line: Option<Ended>,
    exit_after: Option<u64>,
    net_b: bool,
    shift_ns: i64,
    idle: bool,
    from: Option<PathBuf>,
    ignore_int: bool,
    speed: Option<i64>,
    looped: bool,
    nopace: bool,
    live: Option<i64>,
    miss_ms: Option<i64>,
    cut_writes: bool,
    bad_block: Option<u64>,
    bad_start: bool,
    tee: Option<PathBuf>,
    burst: u64,
    go_on: Duration,
    stop: Duration,
    drops: u64,
    ifdrops: u64,
    no_carrier: bool,
    take_back: bool,
    cut_end: bool,
}

/// How the program ends: its exit status and its line on standard error.
#[derive(Debug, Clone)]
struct Ended {
    status: u8,
    line: Option<String>,
}

impl Ended {
    fn refused(cause: &str) -> Self {
        Self::with(2, format!("{PROGRAM}: refused: {cause}"))
    }

    fn aborted(cause: &str) -> Self {
        Self::with(1, format!("{PROGRAM}: aborted: {cause}"))
    }

    fn with(status: u8, line: String) -> Self {
        let line = Some(line);
        Self { status, line }
    }
}

impl From<End> for Ended {
    fn from(end: End) -> Self {
        Self {
            status: end.status(),
            line: end.line(),
        }
    }
}

impl From<Refusal> for Ended {
    fn from(refusal: Refusal) -> Self {
        End::Refused(refusal).into()
    }
}

impl From<Abort> for Ended {
    fn from(abort: Abort) -> Self {
        End::Aborted(abort).into()
    }
}

fn main() -> ExitCode {
    if std::env::args_os().nth(1).is_some_and(|arg| arg == HELD) {
        thread::sleep(HELD_FOR);
        return ExitCode::SUCCESS;
    }
    let ended = match request::parse(std::env::args_os().skip(1)) {
        Ok(request) => {
            let spec = std::env::var("SCOPE_FAKE").unwrap_or_default();
            match Modes::of(&spec, &request.interface) {
                Ok(modes) => run(&request, &modes).unwrap_or_else(|ended| ended),
                Err(e) => {
                    eprintln!("fake_recorder: SCOPE_FAKE: {e}");
                    return ExitCode::from(3);
                }
            }
        }
        Err(e) => Refusal::Request(e).into(),
    };
    if let Some(line) = ended.line {
        // in one write, as the recorder does: the guard writes to the same pipe
        let _ = std::io::stderr().write_all(format!("{line}\n").as_bytes());
    }
    if let Some(signal) = ended.status.checked_sub(128) {
        let _ = signal_hook::low_level::emulate_default_handler(signal.into());
    }
    ExitCode::from(ended.status)
}

impl Modes {
    /// The modes `spec` gives the interface `name`.
    fn of(spec: &str, name: &str) -> Result<Self, String> {
        let mut modes = Self::default();
        for entry in spec.split(';').filter(|e| !e.is_empty()) {
            let (interface, list) = entry
                .split_once('=')
                .ok_or_else(|| format!("entry without '=': {entry}"))?;
            if interface == name {
                for mode in list.split(',').filter(|m| !m.is_empty()) {
                    modes.set(mode)?;
                }
            }
        }
        Ok(modes)
    }

    fn set(&mut self, mode: &str) -> Result<(), String> {
        fn number<T: FromStr>(mode: &str, value: &str) -> Result<T, String> {
            value.parse().map_err(|_| format!("bad number: {mode}"))
        }
        let ms = |value: &str| number(mode, value).map(Duration::from_millis);
        match mode.split_once(':').unwrap_or((mode, "")) {
            ("refuse", text) => self.refuse = Some(text.into()),
            ("refuse_late", text) => self.refuse_late = Some(text.into()),
            ("stuck", "") => self.stuck = true,
            ("setup_ms", n) => self.setup = ms(n)?,
            ("early_signal", n) => self.early_signal = ms(n)?,
            ("no_file", "") => self.no_file = true,
            ("empty_file", "") => self.empty_file = true,
            ("abort_first", text) => self.abort_first = Some(text.into()),
            ("line", rest) => {
                let (status, line) = rest.split_once(':').ok_or("line without a text")?;
                self.line = Some(Ended::with(number(mode, status)?, line.into()));
            }
            ("exit_after", n) => self.exit_after = Some(number(mode, n)?),
            ("net", "A") => self.net_b = false,
            ("net", "B") => self.net_b = true,
            ("shift_ns", n) => self.shift_ns = number(mode, n)?,
            ("idle", "") => self.idle = true,
            ("from", path) => self.from = Some(path.into()),
            ("ignore_int", "") => self.ignore_int = true,
            ("speed", n) => self.speed = Some(number::<i64>(mode, n)?.max(1)),
            ("loop", "") => self.looped = true,
            ("nopace", "") => self.nopace = true,
            ("live", t) => self.live = Some(number(mode, t)?),
            ("miss_ms", n) => self.miss_ms = Some(number(mode, n)?),
            ("cut_writes", "") => self.cut_writes = true,
            ("bad_block", n) => self.bad_block = Some(number(mode, n)?),
            ("bad_start", "") => self.bad_start = true,
            ("tee", path) => self.tee = Some(path.into()),
            ("burst", n) => self.burst = number(mode, n)?,
            ("go_on_ms", n) => self.go_on = ms(n)?,
            ("stop_ms", n) => self.stop = ms(n)?,
            ("drops", n) => self.drops = number(mode, n)?,
            ("ifdrops", n) => self.ifdrops = number(mode, n)?,
            ("no_carrier", "") => self.no_carrier = true,
            ("take_back", "") => self.take_back = true,
            ("cut_end", "") => self.cut_end = true,
            _ => return Err(format!("unknown mode {mode}")),
        }
        Ok(())
    }
}

/// The stop request.
struct Stop(Arc<AtomicBool>);

impl Stop {
    /// Takes the signals that stop a recording.
    fn watch(modes: &Modes) -> io::Result<Self> {
        let stop = Arc::new(AtomicBool::new(false));
        if modes.ignore_int {
            // The handler sets a flag nobody reads.
            for sig in [SIGINT, SIGTERM, SIGHUP] {
                signal_hook::flag::register(sig, Arc::new(AtomicBool::new(false)))?;
            }
        } else {
            for sig in [SIGINT, SIGTERM] {
                signal_hook::flag::register(sig, Arc::clone(&stop))?;
            }
        }
        Ok(Self(stop))
    }

    fn is_set(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }

    /// Waits until `done` or a stop.
    fn wait_until(&self, done: impl Fn() -> bool) {
        while !done() && !self.is_set() {
            thread::sleep(STEP);
        }
    }
}

/// One run, by the recorder's order: its request, the configuration file, the output file, frames.
fn run(request: &Request, modes: &Modes) -> Result<Ended, Ended> {
    if modes.stuck {
        hold(&request.interface).map_err(|e| Refusal::SetUp(failed("held", &e)))?;
    }
    thread::sleep(modes.early_signal);
    let stop = Stop::watch(modes).map_err(|e| Refusal::SetUp(failed("signal handler", &e)))?;
    if let (Some(ended), None) = (&modes.line, modes.exit_after) {
        return Err(ended.clone());
    }
    let first = blocks_of(request)?;
    if let Some(cause) = &modes.refuse {
        return Err(Ended::refused(cause));
    }
    let begun = Instant::now();
    stop.wait_until(|| begun.elapsed() >= modes.setup && !modes.no_file);
    if stop.is_set() {
        return Err(Refusal::Stopped.into());
    }
    let mut file = Recorded::create(request, modes)?;
    if let Some(cause) = &modes.refuse_late {
        thread::sleep(EMPTY_FOR);
        file.remove()?;
        return Err(Ended::refused(cause));
    }
    if modes.empty_file {
        stop.wait_until(|| false);
        file.remove()?;
        return Err(Refusal::Stopped.into());
    }
    if let Some(cause) = &modes.abort_first {
        return Err(Ended::aborted(cause));
    }
    if modes.bad_start {
        file.write(&BAD_BLOCK).map_err(|e| written(&e))?;
    }
    file.write(&first).map_err(|e| written(&e))?;
    file.clock()?;
    record(&mut file, modes, &stop)?;
    file.finish(modes)?;
    Ok(End::Recorded.into())
}

/// Starts the child of `stuck`, by the name this program was called by. Nobody waits for it.
fn hold(interface: &str) -> io::Result<()> {
    let program = std::env::args_os().next().unwrap_or_default();
    let mut child = Command::new(program);
    child.args([HELD, interface]);
    child.stdout(Stdio::null()).stderr(Stdio::null());
    child.spawn().map(drop)
}

/// The first blocks of the recording that `request` asks for, by the line of its configuration file.
fn blocks_of(request: &Request) -> Result<Vec<u8>, Refusal> {
    let config = Config::read(&request.config)?;
    let mode = request.mode.unwrap_or(Mode::Adapter);
    let line = config.lines.iter().find(|line| line.mode == mode);
    let line = line.ok_or_else(|| Refusal::NoConfigLine {
        card: CARD.into(),
        mode,
        no_adapter: None,
    })?;
    first_blocks(&Section {
        interface: &request.interface,
        card: &line.card,
        system: "stand-in for the tests",
        set_up: &setup_line::text(line, VERSION, &config.sha256),
    })
}

fn failed(what: &str, error: &io::Error) -> OsError {
    OsError {
        what: what.into(),
        why: error.to_string(),
    }
}

/// A write of the output file failed.
fn written(error: &io::Error) -> Abort {
    Abort::Output(failed("write", error))
}

/// When a frame is recorded, by its time in the schedule.
struct Pace {
    /// When the recording began.
    start: Instant,
    /// The same, ns since the Unix epoch.
    begun_ns: i64,
}

impl Pace {
    fn new() -> Self {
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        let begun_ns = now.map_or(0, |d| i64::try_from(d.as_nanos()).unwrap_or(0));
        let start = Instant::now();
        Self { start, begun_ns }
    }

    /// The frame that comes `since` ns after the first one, stamped `stamp_ns` in the sample: how
    /// long after the start of the recording it comes and its stamp. `None` when it is not recorded.
    fn place(&self, modes: &Modes, since: i64, stamp_ns: i64) -> Option<(Duration, i64)> {
        let ns = |ns: i64| Duration::from_nanos(u64::try_from(ns).unwrap_or(0));
        let Some(t0) = modes.live else {
            let due = if modes.nopace {
                Duration::ZERO
            } else {
                ns(since / modes.speed.unwrap_or(SPEED))
            };
            return Some((due, stamp_ns + modes.shift_ns));
        };
        let sent = t0 + since;
        (sent >= self.begun_ns).then(|| (ns(sent - self.begun_ns), sent + modes.shift_ns))
    }
}

/// The frame `data` has a part of an IPv4 datagram: more fragments follow, or some came before.
fn is_fragment(data: &[u8]) -> bool {
    data.get(20..22)
        .is_some_and(|flags| flags[0] & 0x3f != 0 || flags[1] != 0)
}

/// Writes the frames until a stop; the error is the end of `exit_after` or that of a write.
fn record(file: &mut Recorded, modes: &Modes, stop: &Stop) -> Result<(), Ended> {
    stop.wait_until(|| modes.from.as_ref().is_none_or(|path| path.exists()));
    let mut frames = Frames::new(modes.looped || modes.live.is_some() || modes.burst > 0);
    let pace = Pace::new();
    // the stamps of the first frame there is and of the first that is recorded
    let (mut first, mut begun) = (None, None);
    let mut miss = modes.miss_ms.map(|ms| ms * 1_000_000);
    // when the stop was seen
    let mut stopped = None;
    let mut is_over =
        || stop.is_set() && stopped.get_or_insert_with(Instant::now).elapsed() >= modes.go_on;
    while !is_over() && !modes.idle {
        if modes.exit_after == Some(file.frames) {
            let down = || {
                Abort::Socket(OsError {
                    what: "receive".into(),
                    why: "Network is down".into(),
                })
            };
            return Err(modes.line.clone().unwrap_or_else(|| down().into()));
        }
        if modes.bad_block == Some(file.frames) && !file.is_bad {
            file.is_bad = true;
            file.write(&BAD_BLOCK).map_err(|e| written(&e))?;
        }
        // `burst` makes the frames go on for itself alone
        if frames.are_over() && !modes.looped && modes.live.is_none() {
            break;
        }
        let Some((stamp_ns, data)) = frames.next() else {
            break;
        };
        let since = stamp_ns - *first.get_or_insert(stamp_ns);
        let Some((due, stamp_ns)) = pace.place(modes, since, stamp_ns) else {
            continue;
        };
        let recorded = stamp_ns - *begun.get_or_insert(stamp_ns);
        if miss.is_some_and(|at| recorded >= at) && !is_fragment(&data) {
            miss = None;
            continue;
        }
        while pace.start.elapsed() < due && !is_over() {
            thread::sleep(STEP.min(due.saturating_sub(pace.start.elapsed())));
        }
        if is_over() {
            break;
        }
        file.frame(stamp_ns, data, modes)?;
    }
    stop.wait_until(|| false);
    for _ in 0..modes.burst {
        let (stamp_ns, data) = frames.next().expect("frames without end");
        file.frame(stamp_ns + modes.shift_ns, data, modes)?;
    }
    thread::sleep(modes.stop);
    Ok(())
}

/// The recording, and its copy with `tee`.
struct Recorded {
    file: OutputFile,
    copy: Option<File>,
    /// `cut_writes`.
    cut_writes: bool,
    /// Blocks written, and the bytes of the file.
    writes: u64,
    bytes: u64,
    /// The block of `bad_block` is in it.
    is_bad: bool,
    /// The frames in it, and the stamp of the last.
    frames: u64,
    stamp_ns: u64,
    /// The time of the last reading of the clock of the card; none in mode host.
    clock_ns: Option<u64>,
}

impl Recorded {
    /// Makes the file that `request` asks for, still empty.
    fn create(request: &Request, modes: &Modes) -> Result<Self, Refusal> {
        let not_made = |path: &Path, e: &io::Error| output::refusal(path, e);
        let copy = match &modes.tee {
            Some(path) => Some(File::create(path).map_err(|e| not_made(path, &e))?),
            None => None,
        };
        let mut file = OutputFile::new(&request.output);
        file.look()
            .and_then(|()| file.create())
            .map_err(|e| not_made(&request.output, &e))?;
        Ok(Self {
            file,
            copy,
            cut_writes: modes.cut_writes,
            writes: 0,
            bytes: 0,
            is_bad: false,
            frames: 0,
            stamp_ns: 0,
            clock_ns: (request.mode != Some(Mode::Host)).then_some(0),
        })
    }

    /// Takes the file away.
    fn remove(&mut self) -> Result<(), Refusal> {
        let removed = self.file.remove();
        removed.map_err(|e| Refusal::SetUp(failed("remove", &e)))
    }

    fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        if let Some(copy) = &mut self.copy {
            copy.write_all(bytes)?;
        }
        self.writes += 1;
        self.bytes += bytes.len() as u64;
        if !self.cut_writes {
            return self.file.append(bytes);
        }
        let (one, two) = bytes.split_at(bytes.len() / 2);
        self.file.append(one)?;
        if self.writes.is_multiple_of(CUT_EVERY) {
            thread::sleep(CUT_FOR);
        }
        self.file.append(two)
    }

    fn frame(&mut self, stamp_ns: i64, mut data: Vec<u8>, modes: &Modes) -> Result<(), Abort> {
        if modes.net_b {
            data[11] = 0x40;
        }
        self.frames += 1;
        self.stamp_ns = u64::try_from(stamp_ns).unwrap_or(0);
        let mut block = Vec::new();
        enhanced_packet(
            &Packet {
                number: self.frames,
                stamp_ns: self.stamp_ns,
                tag: None,
                data: &data,
                losses: 0,
            },
            &mut block,
        )?;
        self.write(&block).map_err(|e| written(&e))?;
        if self.frames.is_multiple_of(CLOCK_EVERY) {
            self.clock()?;
        }
        Ok(())
    }

    /// Writes a reading of the clock of the card, made just after the last frame, in mode adapter.
    fn clock(&mut self) -> Result<(), Abort> {
        let Some(last_ns) = self.clock_ns else {
            return Ok(());
        };
        // The clock of the host shows the same time.
        let card_ns = self.stamp_ns.max(last_ns + 1);
        self.clock_ns = Some(card_ns);
        let block = clock_block(&ClockBlock {
            reading: Reading {
                card_ns,
                read_ns: card_ns + 8,
                before_ns: card_ns,
                after_ns: card_ns + 2000,
            },
            link_down: false,
            boot: &BootId::decode(BOOT_ID).expect("a boot id"),
        })?;
        self.write(&block).map_err(|e| written(&e))
    }

    /// Ends the file, with its totals unless a mode says otherwise.
    fn finish(&mut self, modes: &Modes) -> Result<(), Abort> {
        self.clock()?;
        let mut end = statistics(&Totals {
            stamp_ns: self.stamp_ns,
            card_drops: modes.ifdrops,
            socket_drops: modes.drops,
            losses: 0,
            damaged: 0,
        })?;
        if modes.cut_end {
            end.truncate(end.len() / 2);
        }
        let failed = |e: io::Error| Abort::Output(failed("end of the file", &e));
        let without = self.bytes;
        if !modes.no_carrier {
            self.write(&end).map_err(failed)?;
        }
        self.file.sync().map_err(failed)?;
        if modes.take_back {
            thread::sleep(TOTALS_FOR);
            self.file.cut_back(without).map_err(failed)?;
            return Err(failed(io::Error::other("the totals are taken back")));
        }
        self.file.close().map_err(failed)?;
        // Closed, it is opened by its path for this, which has to name it still.
        self.file.cut_back(self.bytes).map_err(failed)?;
        if modes.no_carrier {
            return Err(Abort::NoCarrierAtEnd);
        }
        Ok(())
    }
}

/// The frames of `tx_100`, once or without end.
struct Frames {
    all: RawChannel,
    /// Index of the next one.
    at: usize,
    looped: bool,
    /// Times the frames have been through.
    round: i64,
    /// The last sequence number sent, per destination MAC.
    sn: HashMap<[u8; 6], u8>,
}

impl Frames {
    fn new(looped: bool) -> Self {
        Self {
            all: pcap::read(TX_100).expect("tx_100.pcap").channel,
            at: 0,
            looped,
            round: 0,
            sn: HashMap::new(),
        }
    }

    /// All of the sample has been given, once or more often.
    fn are_over(&self) -> bool {
        self.at == self.all.stamps.len()
    }

    /// Stamp and bytes of the next frame; from the second round on later by the rounds before it,
    /// and with the sequence number (its last byte) after the one sent last.
    fn next(&mut self) -> Option<(i64, Vec<u8>)> {
        if self.at == self.all.stamps.len() && self.looped {
            self.at = 0;
            self.round += 1;
        }
        let stamp_ns = self.all.stamps.get(self.at)? + self.round * PERIODS * PERIOD_NS;
        let mut data = self.all.data[self.all.ranges[self.at].clone()].to_vec();
        self.at += 1;
        let mac: [u8; 6] = data.get(..6)?.try_into().ok()?;
        let sn = data.last_mut()?;
        if self.round > 0 {
            // 0 comes only after a reset: 255 is followed by 1
            *sn = self.sn.get(&mac).map_or(*sn, |last| last % 255 + 1);
        }
        self.sn.insert(mac, *sn);
        Some((stamp_ns, data))
    }
}
