// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Stand-in for the host's tcpdump in the agent tests (`tcpdump` of their `agent.toml`).
//!
//! Parses tcpdump's argv like the real one (`-i`, `-J`, `-j`, `--time-stamp-precision`, `-B`, `-U`,
//! `-w -`, `--`, filter) and echoes it to stderr. Behaviour per port from `SCOPE_FAKE` =
//! `<port>=<mode>[,<mode>];...`:
//!
//! - `nohw`: `-J` lists no `adapter_unsynced`;
//! - `fail_start`: the capture exits 1 before the header (`-J` still lists the types);
//! - `exit_after:N`: exits 1 after N frames;
//! - `net:B`: the last source MAC byte becomes `0x40`;
//! - `shift_ns:N`: stamps shifted by N ns;
//! - `idle`: header only, no frames;
//! - `from:PATH`: no frame before the file PATH exists;
//! - `no_header`: prints the listening line, never writes the header;
//! - `header_delay:MS`: waits MS ms after the listening line before the header;
//! - `tstamp_fallback`: `-J` lists `adapter_unsynced`, the capture prints libpcap's fallback
//!   warning to stderr and goes on with a valid ns header;
//! - `ignore_int`: SIGINT, SIGTERM and SIGHUP are ignored, only SIGKILL ends it;
//! - `speed:N`: streams at N times the speed of the recording (1: it lasts 5 s) instead of 10;
//! - `loop`: streams the recording again and again, its stamps and sequence numbers going on;
//! - `nopace`: streams the frames as fast as it can (no pacing);
//! - `drops:K`, `ifdrops:I`: the summary says K packets dropped by kernel and adds an `I packets
//!   dropped by interface` line;
//! - `us_magic`: the pcap header has the microsecond magic;
//! - `linktype:N`: the pcap header has link type N;
//! - `cut_record`: after the header, writes half a record and exits 1;
//! - `list_fail`: `-J` lists the types, then exits 1;
//! - `list_empty`: `-J` lists nothing and exits 0;
//! - `refuse_j`: a capture exits 1 before the header, as tcpdump does when the card cannot be set
//!   to the time stamp type of `-j`;
//! - `list_hang`: `-J` lists the types, then hangs until it is killed or its parent has ended;
//! - `quiet`: no `listening on` line;
//! - `hold_stdout:S`: after the header, starts `sleep S` on the same stdout, so the stream stays
//!   open S seconds after the fake has exited;
//! - `tee:PATH`: writes a copy of all it puts out on stdout to the file PATH;
//! - `stop_exit:N`: at a stop, exits N after its summary;
//! - `no_summary`: at a stop, prints no summary (its drops are unknown).
//!
//! Default: streams `tests/data/tx_100.pcap` (ns magic) paced at 10x speed, then waits. On SIGINT
//! it prints a tcpdump-style summary to stderr and exits 0; as with the real one, SIGTERM and
//! SIGHUP do the same, a SIGHUP that was ignored when it started excepted.

use std::collections::HashMap;
use std::fs::File;
use std::io::{self, Write};
use std::os::unix::process::parent_id;
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use scope_core::fit::PERIOD_NS;
use scope_file::pcap::stream::{Reader, Record};

// The binary crate has no library: its module is compiled into this program too.
#[path = "../src/signals.rs"]
mod signals;

/// The streamed capture: ns magic, little-endian, Ethernet.
const TX_100: &[u8] = include_bytes!("../../../tests/data/tx_100.pcap");

/// Schedule periods in the recording.
const PERIODS: i64 = 40;

/// Replay speed-up without `speed:N`.
const SPEED: i64 = 10;

/// Poll step while pacing or idle.
const STEP: Duration = Duration::from_millis(5);

#[derive(Debug, Default)]
struct Args {
    iface: Option<String>,
    list_types: bool,
    filter: Option<String>,
}

#[derive(Debug, Default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent command-line switches of the fake"
)]
struct Modes {
    nohw: bool,
    fail_start: bool,
    exit_after: Option<u64>,
    net_b: bool,
    shift_ns: i64,
    idle: bool,
    from: Option<String>,
    no_header: bool,
    tstamp_fallback: bool,
    ignore_int: bool,
    header_delay_ms: u64,
    speed: Option<i64>,
    looped: bool,
    nopace: bool,
    drops: u64,
    ifdrops: Option<u64>,
    us_magic: bool,
    linktype: Option<u32>,
    cut_record: bool,
    list_fail: bool,
    list_empty: bool,
    refuse_j: bool,
    list_hang: bool,
    quiet: bool,
    hold_stdout_s: Option<u64>,
    tee: Option<String>,
    stop_exit: u8,
    no_summary: bool,
}

fn main() -> ExitCode {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    eprintln!("fake_tcpdump argv: {argv:?}");
    let args = match parse_args(&argv) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("tcpdump: {e}");
            return ExitCode::from(1);
        }
    };
    eprintln!(
        "fake_tcpdump filter: {:?}",
        args.filter.as_deref().unwrap_or("")
    );
    let Some(port) = args.iface.clone() else {
        eprintln!("tcpdump: no interface given (-i)");
        return ExitCode::from(1);
    };
    let spec = std::env::var("SCOPE_FAKE").unwrap_or_default();
    let modes = match parse_modes(&spec, &port) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("fake_tcpdump: SCOPE_FAKE: {e}");
            return ExitCode::from(2);
        }
    };
    if args.list_types {
        list_types(&port, &modes);
        if modes.list_hang {
            let parent = parent_id();
            while parent_id() == parent {
                thread::sleep(Duration::from_millis(200));
            }
        }
        return if modes.list_fail {
            ExitCode::from(1)
        } else {
            ExitCode::SUCCESS
        };
    }
    if modes.refuse_j {
        eprintln!("tcpdump: {port}: Can't set time stamp type: unsupported by that device");
        return ExitCode::from(1);
    }
    if modes.fail_start {
        eprintln!("tcpdump: {port}: You don't have permission to capture on that device");
        return ExitCode::from(1);
    }
    capture(&port, &modes)
}

fn parse_args(argv: &[String]) -> Result<Args, String> {
    let mut args = Args::default();
    let mut it = argv.iter();
    let mut rest: Vec<&str> = Vec::new();
    while let Some(a) = it.next() {
        let mut value = |opt: &str| {
            it.next()
                .map(String::as_str)
                .ok_or_else(|| format!("option requires an argument -- '{opt}'"))
        };
        match a.as_str() {
            "-i" => args.iface = Some(value("i")?.to_string()),
            "-J" => args.list_types = true,
            "-j" => {
                let t = value("j")?;
                if !["host", "adapter", "adapter_unsynced"].contains(&t) {
                    return Err(format!("invalid time stamp type {t}"));
                }
            }
            "--time-stamp-precision=nano" | "--time-stamp-precision=micro" | "-U" => {}
            "-B" => {
                value("B")?
                    .parse::<u32>()
                    .map_err(|_| "invalid buffer size".to_string())?;
            }
            "-w" => {
                if value("w")? != "-" {
                    return Err("the fake writes to stdout only (-w -)".into());
                }
            }
            "--" => {
                rest.extend(it.by_ref().map(String::as_str));
            }
            s if s.starts_with('-') => return Err(format!("invalid option -- '{s}'")),
            s => {
                rest.push(s);
                rest.extend(it.by_ref().map(String::as_str));
            }
        }
    }
    if !rest.is_empty() {
        args.filter = Some(rest.join(" "));
    }
    Ok(args)
}

fn parse_modes(spec: &str, port: &str) -> Result<Modes, String> {
    let mut modes = Modes::default();
    for entry in spec.split(';').filter(|e| !e.is_empty()) {
        let (p, list) = entry
            .split_once('=')
            .ok_or_else(|| format!("entry without '=': {entry}"))?;
        if p != port {
            continue;
        }
        for mode in list.split(',').filter(|m| !m.is_empty()) {
            let (name, arg) = match mode.split_once(':') {
                Some((n, a)) => (n, Some(a)),
                None => (mode, None),
            };
            let num = |a: Option<&str>| {
                a.and_then(|a| a.parse::<i64>().ok())
                    .ok_or_else(|| format!("mode {name} needs a number"))
            };
            match (name, arg) {
                ("nohw", None) => modes.nohw = true,
                ("fail_start", None) => modes.fail_start = true,
                ("exit_after", a) => {
                    modes.exit_after =
                        Some(u64::try_from(num(a)?).map_err(|_| "exit_after below 0".to_string())?);
                }
                ("net", Some("B")) => modes.net_b = true,
                ("net", Some("A")) => modes.net_b = false,
                ("shift_ns", a) => modes.shift_ns = num(a)?,
                ("idle", None) => modes.idle = true,
                ("from", Some(path)) => modes.from = Some(path.to_owned()),
                ("no_header", None) => modes.no_header = true,
                ("tstamp_fallback", None) => modes.tstamp_fallback = true,
                ("ignore_int", None) => modes.ignore_int = true,
                ("header_delay", a) => {
                    modes.header_delay_ms =
                        u64::try_from(num(a)?).map_err(|_| "header_delay below 0".to_string())?;
                }
                ("speed", a) => modes.speed = Some(num(a)?.max(1)),
                ("loop", None) => modes.looped = true,
                ("nopace", None) => modes.nopace = true,
                ("drops", a) => {
                    modes.drops =
                        u64::try_from(num(a)?).map_err(|_| "drops below 0".to_string())?;
                }
                ("ifdrops", a) => {
                    modes.ifdrops =
                        Some(u64::try_from(num(a)?).map_err(|_| "ifdrops below 0".to_string())?);
                }
                ("us_magic", None) => modes.us_magic = true,
                ("linktype", a) => {
                    modes.linktype =
                        Some(u32::try_from(num(a)?).map_err(|_| "bad linktype".to_string())?);
                }
                ("cut_record", None) => modes.cut_record = true,
                ("list_fail", None) => modes.list_fail = true,
                ("list_empty", None) => modes.list_empty = true,
                ("refuse_j", None) => modes.refuse_j = true,
                ("list_hang", None) => modes.list_hang = true,
                ("quiet", None) => modes.quiet = true,
                ("hold_stdout", a) => {
                    modes.hold_stdout_s = Some(
                        u64::try_from(num(a)?).map_err(|_| "hold_stdout below 0".to_string())?,
                    );
                }
                ("tee", Some(path)) => modes.tee = Some(path.to_owned()),
                ("stop_exit", a) => {
                    modes.stop_exit =
                        u8::try_from(num(a)?).map_err(|_| "bad stop_exit".to_string())?;
                }
                ("no_summary", None) => modes.no_summary = true,
                _ => return Err(format!("unknown mode {mode}")),
            }
        }
    }
    Ok(modes)
}

fn list_types(port: &str, modes: &Modes) {
    if modes.list_empty {
        return;
    }
    eprintln!("Time stamp types for {port} (use option -j to set):");
    eprintln!("  host (Host)");
    if !modes.nohw {
        eprintln!("  adapter (Adapter)");
        eprintln!("  adapter_unsynced (Adapter, not synced with system time)");
    }
}

/// Set by the signals that end a capture.
fn stop_flag(modes: &Modes) -> io::Result<Arc<AtomicBool>> {
    let stop = Arc::new(AtomicBool::new(false));
    // With `ignore_int` the handler sets a flag nobody reads: the signals are then ignored.
    let flag = if modes.ignore_int {
        Arc::new(AtomicBool::new(false))
    } else {
        Arc::clone(&stop)
    };
    for sig in signals::ending() {
        signal_hook::flag::register(sig, Arc::clone(&flag))?;
    }
    Ok(stop)
}

fn capture(port: &str, modes: &Modes) -> ExitCode {
    let stop = match stop_flag(modes) {
        Ok(stop) => stop,
        Err(e) => {
            eprintln!("fake_tcpdump: signal handler: {e}");
            return ExitCode::from(2);
        }
    };
    if modes.tstamp_fallback {
        eprintln!(
            "tcpdump: WARNING: When trying to set timestamp type 'adapter_unsynced' on {port}: \
             That type of time stamp is not supported by that device"
        );
    }
    if !modes.quiet {
        eprintln!(
            "tcpdump: listening on {port}, link-type EN10MB (Ethernet), snapshot length 262144 \
             bytes"
        );
    }
    let mut out = match Out::new(modes.tee.as_deref()) {
        Ok(out) => out,
        Err(e) => {
            eprintln!("fake_tcpdump: tee: {e}");
            return ExitCode::from(2);
        }
    };
    let mut frames = 0u64;
    if modes.no_header {
        return wait_for_stop(&stop, frames, modes);
    }
    thread::sleep(Duration::from_millis(modes.header_delay_ms));
    if out
        .write_all(&header(modes))
        .and_then(|()| out.flush())
        .is_err()
    {
        return ExitCode::from(1);
    }
    if let Some(Err(e)) = modes.hold_stdout_s.map(hold_stdout) {
        eprintln!("fake_tcpdump: sleep: {e}");
        return ExitCode::from(2);
    }
    if modes.cut_record {
        // A record header announcing 60 bytes, then 10 of them.
        let mut rec = Vec::new();
        for w in [1u32, 0, 60, 60] {
            rec.extend_from_slice(&w.to_le_bytes());
        }
        rec.extend_from_slice(&[0u8; 10]);
        let _ = out.write_all(&rec).and_then(|()| out.flush());
        eprintln!("tcpdump: pcap_loop: cut");
        return ExitCode::from(1);
    }
    if modes.idle {
        return wait_for_stop(&stop, frames, modes);
    }
    if let Some(path) = &modes.from {
        while !std::path::Path::new(path).exists() {
            if stop.load(Ordering::Relaxed) {
                return summary(frames, modes);
            }
            thread::sleep(STEP);
        }
    }
    let mut recording = Recording::new(modes.looped);
    let speed = modes.speed.unwrap_or(SPEED);
    let start = Instant::now();
    let mut first = None;
    loop {
        if modes.exit_after == Some(frames) {
            eprintln!("tcpdump: pcap_loop: The interface disappeared");
            return ExitCode::from(1);
        }
        let Some(rec) = recording.next() else {
            break;
        };
        let t0 = *first.get_or_insert(rec.stamp_ns);
        let due = Duration::from_nanos(u64::try_from((rec.stamp_ns - t0) / speed).unwrap_or(0));
        while !modes.nopace && start.elapsed() < due {
            if stop.load(Ordering::Relaxed) {
                return summary(frames, modes);
            }
            thread::sleep(STEP.min(due.saturating_sub(start.elapsed())));
        }
        if stop.load(Ordering::Relaxed) {
            return summary(frames, modes);
        }
        if out
            .write_all(&record(rec, modes))
            .and_then(|()| out.flush())
            .is_err()
        {
            return ExitCode::from(1);
        }
        frames += 1;
    }
    wait_for_stop(&stop, frames, modes)
}

/// Starts `sleep s` on our stdout: the pipe gets a second writer that SIGINT and the guard do not
/// end.
fn hold_stdout(s: u64) -> io::Result<()> {
    std::process::Command::new("sleep")
        .arg(s.to_string())
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map(drop)
}

/// stdout, and with `tee` a copy of every byte that reached it.
struct Out {
    stdout: io::StdoutLock<'static>,
    copy: Option<File>,
}

impl Out {
    fn new(tee: Option<&str>) -> io::Result<Self> {
        Ok(Self {
            stdout: io::stdout().lock(),
            copy: tee.map(File::create).transpose()?,
        })
    }
}

impl Write for Out {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let n = self.stdout.write(buf)?;
        if let Some(copy) = &mut self.copy {
            copy.write_all(&buf[..n])?;
        }
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.stdout.flush()
    }
}

/// The frames of `tx_100`, once or without end.
struct Recording {
    reader: Reader<&'static [u8]>,
    looped: bool,
    /// Times the recording has been through.
    round: i64,
    /// The last sequence number sent, per destination MAC.
    sn: HashMap<[u8; 6], u8>,
}

impl Recording {
    fn new(looped: bool) -> Self {
        Self {
            reader: Self::open(),
            looped,
            round: 0,
            sn: HashMap::new(),
        }
    }

    fn open() -> Reader<&'static [u8]> {
        Reader::new(TX_100).expect("tx_100.pcap header")
    }

    /// The next frame; from the second round on later by the rounds before it, and with the
    /// sequence number (its last byte) after the one sent last.
    fn next(&mut self) -> Option<Record> {
        let mut rec = self.reader.next_record().expect("tx_100.pcap record");
        if rec.is_none() && self.looped {
            self.reader = Self::open();
            self.round += 1;
            rec = self.reader.next_record().expect("tx_100.pcap record");
        }
        let mut rec = rec?;
        rec.stamp_ns += self.round * PERIODS * PERIOD_NS;
        let mac: [u8; 6] = rec.data.get(..6)?.try_into().ok()?;
        let sn = rec.data.last_mut()?;
        if self.round > 0 {
            // 0 comes only after a reset: 255 is followed by 1
            *sn = self.sn.get(&mac).map_or(*sn, |last| last % 255 + 1);
        }
        self.sn.insert(mac, *sn);
        Some(rec)
    }
}

/// The pcap file header to write: `tx_100`'s, with the magic and link type `modes` ask for.
fn header(modes: &Modes) -> Vec<u8> {
    let mut header = TX_100[..24].to_vec();
    if modes.us_magic {
        header[..4].copy_from_slice(&0xa1b2_c3d4u32.to_le_bytes());
    }
    if let Some(lt) = modes.linktype {
        header[20..24].copy_from_slice(&lt.to_le_bytes());
    }
    header
}

/// The bytes of `rec` as a nanosecond pcap record, shifted and moved to network B as `modes`
/// ask.
fn record(mut rec: Record, modes: &Modes) -> Vec<u8> {
    rec.stamp_ns += modes.shift_ns;
    if modes.net_b && rec.data.len() >= 12 {
        rec.data[11] = 0x40;
    }
    let sec = u32::try_from(rec.stamp_ns.div_euclid(1_000_000_000)).unwrap_or(0);
    let nsec = u32::try_from(rec.stamp_ns.rem_euclid(1_000_000_000)).unwrap_or(0);
    let caplen = u32::try_from(rec.data.len()).unwrap_or(u32::MAX);
    let mut buf = Vec::with_capacity(16 + rec.data.len());
    for w in [sec, nsec, caplen, rec.orig_len] {
        buf.extend_from_slice(&w.to_le_bytes());
    }
    buf.extend_from_slice(&rec.data);
    buf
}

fn wait_for_stop(stop: &AtomicBool, frames: u64, modes: &Modes) -> ExitCode {
    while !stop.load(Ordering::Relaxed) {
        thread::sleep(STEP);
    }
    summary(frames, modes)
}

/// tcpdump's exit summary (none with `no_summary`); exits 0, or as `stop_exit` says.
fn summary(frames: u64, modes: &Modes) -> ExitCode {
    if modes.no_summary {
        return ExitCode::from(modes.stop_exit);
    }
    let s = |n: u64| if n == 1 { "packet" } else { "packets" };
    eprintln!("{frames} {} captured", s(frames));
    eprintln!("{frames} {} received by filter", s(frames));
    eprintln!("{} {} dropped by kernel", modes.drops, s(modes.drops));
    if let Some(i) = modes.ifdrops {
        eprintln!("{i} {} dropped by interface", s(i));
    }
    ExitCode::from(modes.stop_exit)
}
