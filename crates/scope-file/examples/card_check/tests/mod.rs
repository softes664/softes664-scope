// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! A simulated run: frames of the card check's schedule sent, stamped and recorded by clocks with
//! known errors, written in the forms of the sender, of the clocks' reader and of the recorder (by
//! the recorder's own module), then checked as the program does it.

use std::ffi::OsString;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use scope_file::scenario::{self, Fault, Nets, Planned, write_schedule};
use softes664_capture_agent::clock::Reading;
use softes664_capture_agent::environment::BootId;
use softes664_capture_agent::pcapng::{
    ClockBlock, Packet, Section, Totals, clock_block, enhanced_packet, first_blocks, statistics,
};
use tempfile::TempDir;

use super::check;

mod options;
mod rate;
mod recording;
mod stamps;

/// The first launch of a run, TAI ns.
const T0: i64 = 1_766_600_000_000_000_000;
/// TAI less the system clock, ns.
const TAI_NS: i64 = 37_000_000_000;
const SECOND: i64 = 1_000_000_000;
/// The launch and its transmit stamp are this far apart.
const LAUNCH_NS: i64 = 40;
/// Receive stamp less transmit stamp when nothing else is asked for.
const DELAY_NS: i64 = 640;
/// The line of the configuration file, and the card.
const LINE: &str =
    "card=8086:1521 mode=adapter stamp_acc_ns=1000000 timebase_ppb=100000 evidence=T/1";
const CARD: &str = "8086:1521";

/// The recorder's block of a reading of the clock of the card.
fn reading() -> Vec<u8> {
    let boot = BootId::decode("0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0").unwrap();
    let reading = Reading {
        card_ns: 1,
        read_ns: 8,
        before_ns: 0,
        after_ns: 2000,
    };
    clock_block(&ClockBlock {
        reading,
        link_down: false,
        boot: &boot,
    })
    .unwrap()
}

/// A clock: how far it is ahead of the system clock `t` ns after the first launch.
type Ahead = fn(t: i64) -> i64;

/// A frame of the recorder's file.
#[derive(Debug, Clone)]
struct Frame {
    bytes: Vec<u8>,
    stamp_ns: i64,
    losses: u32,
}

/// One sending: the frames, and what the log says of each: its launch time and its stamp.
#[derive(Debug, Clone)]
struct Sending {
    frames: Vec<Planned>,
    log: Vec<(i64, Option<i64>)>,
}

/// A run, which a test changes before it is checked.
struct Bench {
    dir: TempDir,
    sendings: Vec<Sending>,
    frames: Vec<Frame>,
    totals: Option<Totals>,
    set_up: String,
    clocks: String,
    status: u8,
}

/// What a check printed.
struct Outcome {
    text: String,
    passed: bool,
}

impl Outcome {
    /// The value of the one line `key value`.
    fn get(&self, key: &str) -> Option<&str> {
        let mut found = self
            .text
            .lines()
            .filter_map(|l| l.strip_prefix(key)?.strip_prefix(' '));
        let value = found.next();
        assert_eq!(found.next(), None, "{key} twice:\n{}", self.text);
        value
    }

    #[track_caller]
    fn number(&self, key: &str) -> i64 {
        let value = self
            .get(key)
            .unwrap_or_else(|| panic!("no {key}:\n{}", self.text));
        value.parse().unwrap()
    }

    fn fails(&self) -> Vec<&str> {
        let lines = self.text.lines();
        lines.filter_map(|l| l.strip_prefix("fail ")).collect()
    }

    #[track_caller]
    fn passes(self) -> Self {
        assert!(self.passed, "{}", self.text);
        assert_eq!(self.fails(), [""; 0]);
        assert!(self.text.ends_with("result PASS\n"), "{}", self.text);
        self
    }

    /// It failed for exactly the reasons that hold the texts `reasons`, in this order.
    #[track_caller]
    fn fails_with(self, reasons: &[&str]) -> Self {
        assert!(!self.passed, "{}", self.text);
        assert!(self.text.ends_with("result FAIL\n"), "{}", self.text);
        let fails = self.fails();
        let same =
            fails.len() == reasons.len() && fails.iter().zip(reasons).all(|(f, r)| f.contains(r));
        assert!(same, "expected {reasons:?}:\n{}", self.text);
        self
    }

    /// No figure is there, and the check failed for the one reason `reason`.
    #[track_caller]
    fn has_no_figure(self, reason: &str) {
        assert_eq!(self.get("stamp_acc_ns"), None);
        self.fails_with(&[&format!("no figure: {reason}")]);
    }
}

/// Checks the command line `args`.
fn run(args: &[OsString]) -> Result<Outcome, String> {
    let report = check(args)?;
    Ok(Outcome {
        passed: report.passed(),
        text: report.to_string(),
    })
}

/// The time by a clock `ahead` of the system clock, which is `system` ns after the first launch.
fn by(ahead: Ahead, system: i64) -> i64 {
    T0 - TAI_NS + system + ahead(system)
}

/// When a clock `ahead` of the system clock shows `clock`: ns after the first launch by the system.
fn system_of(ahead: Ahead, clock: i64) -> i64 {
    let mut system = 0;
    for _ in 0..8 {
        system += clock - by(ahead, system);
    }
    assert_eq!(by(ahead, system), clock);
    system
}

/// A clock at TAI, as the sender's is.
fn tai(_: i64) -> i64 {
    TAI_NS
}

/// The readings of the clocks `names`, once a second from 2 s before the first launch for
/// `seconds`: samples of 1200 ns.
fn readings(names: &[(&str, Ahead)], seconds: i64) -> String {
    let mut text = String::from("# clock system offset width step\n");
    for s in -2..seconds {
        let t = s * SECOND + 123_456;
        for (name, ahead) in names {
            let system = T0 - TAI_NS + t;
            let _ = writeln!(text, "{name} {system} {} 1200 {T0}", ahead(t));
        }
    }
    text
}

/// The frames of network A of the schedule CC-S over `periods` periods, with `faults`.
fn schedule(periods: u32, faults: Vec<Fault>) -> Vec<Planned> {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/sender/card-check.toml");
    let entries = scenario::load(&file).unwrap();
    let mut s = entries
        .into_iter()
        .find(|e| e.id == "CC-S")
        .unwrap()
        .scenario;
    s.periods = periods;
    s.faults = faults;
    let mut planned = s.frames().unwrap().planned;
    planned.retain(|p| p.net == scope_core::frame::Net::A);
    planned
}

impl Bench {
    /// A good run of 24 periods, 3 s, with both cards' clocks at TAI.
    fn new() -> Self {
        Self::with_clocks(tai, tai)
    }

    /// The same with these clocks.
    fn with_clocks(tx: Ahead, rx: Ahead) -> Self {
        let mut bench = Self {
            dir: tempfile::tempdir().unwrap(),
            sendings: Vec::new(),
            frames: Vec::new(),
            totals: Some(Totals {
                stamp_ns: 0,
                card_drops: 0,
                socket_drops: 0,
                losses: 0,
                damaged: 0,
            }),
            set_up: format!("softes664-capture/1 {LINE} agent=0.1.0 config_sha256=00"),
            clocks: readings(&[("tx", tx), ("rx", rx)], 20),
            status: 0,
        };
        bench.send(schedule(24, Vec::new()), T0, tx, rx);
        bench
    }

    /// Sends `frames` from `t0` on and records them.
    fn send(&mut self, frames: Vec<Planned>, t0: i64, tx: Ahead, rx: Ahead) {
        let mut log = Vec::new();
        for p in &frames {
            let launch = t0 + p.t_ns;
            let stamp = launch + LAUNCH_NS;
            log.push((launch, Some(stamp)));
            self.frames.push(Frame {
                bytes: p.bytes.clone(),
                stamp_ns: by(rx, system_of(tx, stamp)) + DELAY_NS,
                losses: 0,
            });
        }
        self.sendings.push(Sending { frames, log });
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    /// The bytes of the recorder's file.
    fn file(&self) -> Vec<u8> {
        let mut file = first_blocks(&Section {
            interface: "p1a",
            card: CARD,
            system: "Linux 7.0; driver igb 7.0 firmware 1.6",
            set_up: &self.set_up,
        })
        .unwrap();
        for (number, f) in (1..).zip(&self.frames) {
            let packet = Packet {
                number,
                stamp_ns: u64::try_from(f.stamp_ns).unwrap(),
                tag: None,
                data: &f.bytes,
                losses: f.losses,
            };
            enhanced_packet(&packet, &mut file).unwrap();
        }
        if let Some(totals) = &self.totals {
            file.extend(statistics(totals).unwrap());
        }
        file
    }

    /// Writes the inputs with `file` as the recorder's, and gives the arguments that name them,
    /// without those of the clocks.
    fn write(&self, file: &[u8]) -> Vec<OsString> {
        fs::write(self.path("rec.pcapng"), file).unwrap();
        fs::write(self.path("clocks"), &self.clocks).unwrap();
        let mut args: Vec<OsString> = vec!["run".into(), "--recording".into()];
        args.push(self.path("rec.pcapng").into());
        args.extend(["--status".into(), self.status.to_string().into()]);
        for (k, s) in self.sendings.iter().enumerate() {
            let (sch, log) = (
                self.path(&format!("{k}.sch")),
                self.path(&format!("{k}.log")),
            );
            let mut bytes = Vec::new();
            write_schedule(&mut bytes, scope_core::frame::Net::A, &s.frames).unwrap();
            fs::write(&sch, bytes).unwrap();
            let mut text = String::new();
            for (i, (launch, stamp)) in s.log.iter().enumerate() {
                let stamp = stamp.map_or("-".to_owned(), |s| s.to_string());
                let _ = writeln!(text, "{i} {launch} {stamp}");
            }
            fs::write(&log, text).unwrap();
            args.extend(["--sent".into(), sch.into(), log.into()]);
        }
        args
    }

    /// Checks the run without its clocks, with the further arguments `more`.
    #[track_caller]
    fn check(&self, more: &[&str]) -> Outcome {
        self.check_file(&self.file(), more)
    }

    /// The same with `file` as the recorder's.
    #[track_caller]
    fn check_file(&self, file: &[u8], more: &[&str]) -> Outcome {
        let mut args = self.write(file);
        args.extend(more.iter().map(OsString::from));
        run(&args).unwrap()
    }

    /// Checks the run with its clocks.
    #[track_caller]
    fn check_stamps(&self) -> Outcome {
        let mut args = self.write(&self.file());
        args.push("--clocks".into());
        args.push(self.path("clocks").into());
        args.extend(["--tx-clock", "tx", "--rx-clock", "rx"].map(OsString::from));
        run(&args).unwrap()
    }
}
