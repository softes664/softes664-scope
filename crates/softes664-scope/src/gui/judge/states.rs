// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Captures with results of the analyzer beside them, for the tests and for `tools/render-result.sh`:
//! the recordings as the recorder writes them (`recording.rs`), the results written here with the sums of
//! these files.

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use scope_core::judgement::{Dictionary, Kind};
use scope_core::model::Net;
use scope_file::scenario::{Fault, Nets, Planned, Scenario};
use scope_file::synth::{self, Data};
use sha2::{Digest, Sha256};

mod places;
#[path = "../../../../scope-file/tests/common/recording.rs"]
mod recording;

use places::{Places, at_entry};
use recording::{Recorded, START_NS};

/// The states, by the name the script takes.
pub const STATES: [&str; 21] = [
    "pass",
    "pair",
    "fail",
    "missed",
    "told",
    "not-determined",
    "no-placement",
    "no-verdict",
    "file-unusable",
    "newer-form",
    "unknown-code",
    "other-files",
    "sum-none",
    "unreadable",
    "another-run",
    "newer-no-net",
    "no-result-file",
    "cut",
    "damaged",
    "many",
    "long",
];

/// Those whose file of A is no result of the capture. They have no other file; with [`BESIDE`] after the name
/// the result of B is there, a PASS.
pub const NOT_SHOWN: [&str; 8] = [
    "other-files",
    "sum-none",
    "unreadable",
    "another-run",
    "newer-no-net",
    "no-result-file",
    "cut",
    "damaged",
];
/// See [`NOT_SHOWN`].
pub const BESIDE: &str = "+B";

/// Periods recorded: more than the two that a verdict needs.
const PERIODS: u32 = 4;
/// The speed that the table names, Mb/s.
const SPEED_MBPS: u32 = 100;
/// Place of the last byte of the source address and of the UDP length.
const SRC_MAC_END: usize = 11;
const UDP_LENGTH_END: usize = 39;
/// Place of the time to live and of the header checksum in a frame.
const TTL: usize = 22;
const IP_HEADER: std::ops::Range<usize> = 14..34;
const IP_CHECKSUM: usize = 24;

/// The name of the capture in its folder.
const NAME: &str = "tx-100";

/// A capture of both networks.
pub struct Capture {
    /// The frames of A and of B, in the order of their stamps.
    pub frames: [Vec<Planned>; 2],
    pub table: Vec<u8>,
    /// The recordings have their last block.
    pub whole: bool,
    /// From when to when the link of A and of B was lost, by the schedule, ns.
    lost_link: [Option<(i64, i64)>; 2],
}

impl Capture {
    /// `periods` periods of the schedule with `faults`.
    pub fn new(periods: u32, faults: Vec<Fault>) -> Self {
        let scenario = Scenario {
            table: synth::table_bytes(),
            periods,
            data: Data::Offsets,
            faults,
        };
        let made = scenario.frames().expect("the frames of the schedule");
        let of = |net| {
            let mut frames: Vec<_> = (made.planned.iter().filter(|p| p.net == net))
                .cloned()
                .collect();
            frames.sort_by_key(|p| p.t_ns);
            frames
        };
        Self {
            frames: [of(Net::A), of(Net::B)],
            table: made.table,
            whole: true,
            lost_link: [None; 2],
        }
    }

    /// Loses the link of `net` from `from_ns` to `to_ns`, with the frames that came then.
    pub fn lose_link(&mut self, net: Net, from_ns: i64, to_ns: i64) {
        self.lost_link[net as usize] = Some((from_ns, to_ns));
        self.frames[net as usize].retain(|p| !(from_ns..to_ns).contains(&p.t_ns));
    }

    /// Whether the link of `net` was lost at `t_ns`.
    fn in_lost_link(&self, net: Net, t_ns: i64) -> bool {
        let lost = self.lost_link[net as usize];
        lost.is_some_and(|(from, to)| (from..to).contains(&t_ns))
    }

    /// Index of frame `nth` of `vl` in the recording of `net`.
    pub fn index(&self, net: Net, vl: u16, nth: u32) -> usize {
        let mut frames = self.frames[net as usize].iter();
        let found = frames.position(|p| p.vl == vl && p.nth == Some(nth));
        found.expect("a frame of the schedule")
    }

    /// The record of that frame.
    pub fn record(&self, net: Net, vl: u16, nth: u32) -> usize {
        self.index(net, vl, nth) + 1
    }

    /// Gives that frame the time to live `ttl`, its header checksum right.
    pub fn set_ttl(&mut self, net: Net, (vl, nth): (u16, u32), ttl: u8) {
        let at = self.index(net, vl, nth);
        let frame = &mut self.frames[net as usize][at].bytes;
        frame[TTL] = ttl;
        frame[IP_CHECKSUM..IP_CHECKSUM + 2].fill(0);
        let (words, _) = frame[IP_HEADER].as_chunks::<2>();
        let mut sum: u32 = words
            .iter()
            .map(|w| u32::from(u16::from_be_bytes(*w)))
            .sum();
        while sum > 0xffff {
            sum = (sum & 0xffff) + (sum >> 16);
        }
        let sum = !u16::try_from(sum).expect("16 bits");
        frame[IP_CHECKSUM..IP_CHECKSUM + 2].copy_from_slice(&sum.to_be_bytes());
    }

    /// Writes the recordings, the table and the agent's note to `dir`.
    pub fn write(&self, dir: &Path) -> Files {
        let frames = self.frames.iter().flatten().collect();
        let files = Recorded {
            lost_link: self.lost_link,
            whole: self.whole,
            ..Recorded::new(frames, &self.table, SPEED_MBPS)
        };
        let files = files.files(NAME).expect("the files of the capture");
        files.write(dir).expect("the capture");
        Files {
            dir: dir.to_owned(),
            recordings: files
                .recordings
                .map(|r| r.expect("frames on both networks")),
            table: self.table.clone(),
            places: Places::of(self),
        }
    }
}

/// The files of a capture in their folder.
pub struct Files {
    dir: PathBuf,
    recordings: [Vec<u8>; 2],
    table: Vec<u8>,
    places: Places,
}

impl Files {
    /// Writes `bytes` to the file of the capture that ends in `suffix`.
    pub fn put(&self, suffix: &str, bytes: &[u8]) {
        fs::write(self.path(suffix), bytes).expect(suffix);
    }

    /// The file of the capture that ends in `suffix`.
    pub fn path(&self, suffix: &str) -> PathBuf {
        self.dir.join(format!("{NAME}{suffix}"))
    }

    /// Writes the result of the run on the recording of `net`.
    fn one(&self, net: Net, result: &Result) {
        self.put(
            &format!("-{}.result.txt", net.name()),
            self.of_one(net, result).as_bytes(),
        );
    }

    /// The text of that result.
    fn of_one(&self, net: Net, result: &Result) -> String {
        let table = sum(&self.table);
        let capture = sum(&self.recordings[net as usize]);
        let sums = format!("sha256 table {table}\nsha256 capture {capture}\n");
        let option = format!("option net={}\n", net.name());
        let places = match result.places() {
            None => String::new(),
            Some((fits, true)) => {
                format!(
                    "placement fits={fits}\n{}",
                    self.places.placed[net as usize]
                )
            }
            Some((fits, false)) => {
                format!(
                    "placement fits={fits}\n{}",
                    self.places.unplaced[net as usize]
                )
            }
        };
        result.text(&sums, &option, &places)
    }

    /// Writes the result of the comparison.
    fn both(&self, result: &Result) {
        let [a, b] = [&self.recordings[0], &self.recordings[1]].map(|r| sum(r));
        let table = sum(&self.table);
        let sums = format!("sha256 table {table}\nsha256 capture-a {a}\nsha256 capture-b {b}\n");
        let pairs = result.places().map_or("", |_| &self.places.pairs);
        self.put("-AB.result.txt", result.text(&sums, "", pairs).as_bytes());
    }
}

fn sum(bytes: &[u8]) -> String {
    let mut out = String::new();
    for b in Sha256::digest(bytes) {
        write!(out, "{b:02x}").expect("a string");
    }
    out
}

/// What a result says.
struct Result {
    form: u32,
    /// Of the dictionary.
    version: u32,
    reasons: Vec<String>,
    last: &'static str,
    /// The places of the frames are told, where the verdict and the reasons allow it.
    placed: bool,
}

impl Result {
    fn new(last: &'static str, reasons: Vec<String>) -> Self {
        Self {
            form: 1,
            version: Dictionary::embedded().version(),
            reasons,
            last,
            placed: true,
        }
    }

    /// A run in which no placement fits and none is told.
    fn unplaced(reasons: Vec<String>) -> Self {
        Self {
            placed: false,
            ..Self::new("FAIL", reasons)
        }
    }

    fn pass() -> Self {
        Self::new("PASS", Vec::new())
    }

    /// What fits, as the line `placement` has it, and whether the places of the frames are told, by the
    /// reasons; `None` for a file with a defect.
    fn places(&self) -> Option<(&'static str, bool)> {
        let has = |code: &str| {
            self.reasons
                .iter()
                .any(|r| r.split(' ').nth(2) == Some(code))
        };
        if self.reasons.iter().any(|r| r.contains(" input-error ")) {
            return None;
        }
        Some(if self.last.starts_with("ERROR") {
            ("none", false)
        } else if !self.placed {
            ("no", false)
        } else if has("TIME-013") {
            ("no", true)
        } else {
            ("yes", true)
        })
    }

    /// The file with the lines `sums`, `option` and `details`, those before the reasons.
    fn text(&self, sums: &str, option: &str, details: &str) -> String {
        let mut out = format!(
            "softes664-result/{} reasons={}\n{sums}tool 0.4.0\n{option}{details}",
            self.form, self.version
        );
        for reason in &self.reasons {
            writeln!(out, "{reason}").expect("a string");
        }
        writeln!(out, "{}", self.last).expect("a string");
        out
    }
}

/// The line of a reason of `code` at `place` with `values`.
fn reason(code: &str, place: &str, values: &str) -> String {
    let entry = Dictionary::embedded().code(code).expect("a code");
    let kind = match entry.kind {
        Kind::Failure => "failure",
        Kind::NotJudged => "not-judged",
        Kind::InputError => "input-error",
    };
    let line = format!(
        "reason {kind} {code} {} {place} {values}",
        entry.requirement
    );
    line.trim_end().to_owned()
}

/// Writes the capture of `state` (one of [`STATES`], one of [`NOT_SHOWN`] also with [`BESIDE`]) to `dir`; gives
/// the recording of A.
pub fn write(state: &str, dir: &Path) -> PathBuf {
    let (state, beside) = match state.strip_suffix(BESIDE) {
        Some(state) => (state, true),
        None => (state, false),
    };
    let not_shown = NOT_SHOWN.contains(&state);
    assert!(
        STATES.contains(&state) && (not_shown || !beside),
        "no state {state:?}"
    );
    let files = match state {
        "fail" | "newer-form" | "unknown-code" => failing(state, dir),
        "many" => many(dir, 60, MANY),
        "long" => many(dir, 900, LONG),
        "missed" => missing(dir),
        "told" => told(dir),
        "not-determined" => not_determined(dir),
        "pair" => apart(dir),
        "no-placement" => no_placement(dir),
        "file-unusable" => unusable(dir),
        _ => passing(&Capture::new(PERIODS, Vec::new()), dir),
    };
    let a = "-A.result.txt";
    let of_a = files.of_one(Net::A, &Result::pass());
    match state {
        "no-verdict" => no_verdict(&files),
        "other-files" => {
            let of_other = of_a.replace(&sum(&files.table), &sum(b"another table"));
            files.put(a, of_other.as_bytes());
        }
        "sum-none" => {
            let unread = of_a.replace(&sum(&files.table), "none");
            files.put(a, unread.as_bytes());
        }
        "unreadable" => {
            fs::remove_file(files.path(a)).expect(a);
            fs::create_dir(files.path(a)).expect(a);
        }
        "another-run" => files.put(a, files.of_one(Net::B, &Result::pass()).as_bytes()),
        "newer-no-net" => {
            let newer = of_a.replace("result/1", "result/2");
            files.put(a, newer.replace("option net=A\n", "").as_bytes());
        }
        "no-result-file" => files.put(a, b"minutes of a meeting\n"),
        "cut" => files.put(a, &of_a.as_bytes()[..of_a.len() - 3]),
        "damaged" => {
            let damaged = of_a.replace("placement fits=yes", "placement fits=perhaps");
            files.put(a, damaged.as_bytes());
        }
        _ => {}
    }
    if not_shown {
        let others = ["-AB.result.txt", "-B.result.txt"];
        for other in &others[..if beside { 1 } else { 2 }] {
            fs::remove_file(files.path(other)).expect(other);
        }
    }
    files.path("-A.pcapng")
}

/// Writes a capture whose result of A has the one fault `code` with `values`, at each of `frames` (VL and
/// place); gives the recording of A.
pub fn with_fault(dir: &Path, code: &str, values: &str, frames: &[(u16, u32)]) -> PathBuf {
    let capture = Capture::new(PERIODS, Vec::new());
    let files = passing(&capture, dir);
    let records = frames
        .iter()
        .map(|(vl, nth)| capture.record(Net::A, *vl, *nth));
    let mut records: Vec<usize> = records.collect();
    records.sort_unstable();
    let at = |record| reason(code, &format!("frame {record}"), values);
    let reasons = records.into_iter().map(at).collect();
    files.one(Net::A, &Result::new("FAIL", reasons));
    files.path("-A.pcapng")
}

/// Writes a capture with a result of A and one of B, each the last line and its reasons (code, place and
/// values); gives the recording of A.
pub fn with_reasons(dir: &Path, results: [(&'static str, [&str; 3]); 2]) -> PathBuf {
    let files = Capture::new(PERIODS, Vec::new()).write(dir);
    for (net, (last, [code, place, values])) in [Net::A, Net::B].into_iter().zip(results) {
        files.one(net, &Result::new(last, vec![reason(code, place, values)]));
    }
    files.path("-A.pcapng")
}

/// `capture` with three results `PASS`.
fn passing(capture: &Capture, dir: &Path) -> Files {
    let files = capture.write(dir);
    files.one(Net::A, &Result::pass());
    files.one(Net::B, &Result::pass());
    files.both(&Result::pass());
    files
}

/// The frame of the states with faults whose time to live is wrong: VL and place.
pub const WRONG_TTL: (u16, u32) = (17, 5);
/// Those frames of A.
const WRONG_TTLS: u32 = 12;
/// The frame of A that is sent 100 us late, within its limit, so its result says nothing of it: VL and
/// place.
pub const LATE: (u16, u32) = (18, 5);

/// The frame of A that is not there in the state `missed`: VL and place.
pub const MISSED: (u16, u32) = (17, 5);

/// A frame of A that was not sent, and a lost link of B near it.
fn missing(dir: &Path) -> Files {
    let (vl, nth) = MISSED;
    let gone = Fault::Drop {
        net: Nets::A,
        vl,
        nth,
        count: 1,
    };
    let mut capture = Capture::new(PERIODS, vec![gone]);
    capture.lose_link(Net::B, 45_500_000, 51_500_000);
    let files = capture.write(dir);
    let after = format!("frame {}", capture.record(Net::A, vl, nth + 1));
    let before = capture.record(Net::A, vl, nth - 1);
    let numbers = format!("found={} expected={nth} before={before}", nth + 1);
    let of_a = vec![
        reason("SEQ-001", &after, &numbers),
        at_entry(&capture, "TIME-016", MISSED, 1),
        reason("TIME-013", "run", ""),
    ];
    let copy = format!("frame B {}", capture.record(Net::B, vl, nth));
    let of_both = vec![reason("DUAL-002", &copy, &format!("number={nth}"))];
    files.one(Net::A, &Result::new("FAIL", of_a));
    files.one(Net::B, &Result::pass());
    files.both(&Result::new("FAIL", of_both));
    files
}

/// How late the frame [`LATE`] of A is in the state `told`, ns.
pub const TOLD_LATE_NS: i64 = 2_000_000;

/// A frame of A out of its time, its copy in time.
fn told(dir: &Path) -> Files {
    let (vl, nth) = LATE;
    let late = Fault::Shift {
        net: Nets::A,
        vl,
        nth,
        ns: TOLD_LATE_NS,
    };
    let capture = Capture::new(PERIODS, vec![late]);
    let files = capture.write(dir);
    let [a, b] = [Net::A, Net::B].map(|net| capture.record(net, vl, nth));
    let distance = format!("vl=0x{vl:04x} distance={TOLD_LATE_NS}");
    let of_a = vec![
        reason("TIME-015", &format!("frame {a}"), &distance),
        reason("TIME-013", "run", ""),
    ];
    let limits = [-1, 1].map(|sign| sign * 9_114 - TOLD_LATE_NS);
    let limits = format!("copy={b} low={} high={}", limits[0], limits[1]);
    let of_both = vec![reason("DUAL-008", &format!("frame A {a}"), &limits)];
    files.one(Net::A, &Result::new("FAIL", of_a));
    files.one(Net::B, &Result::pass());
    files.both(&Result::new("FAIL", of_both));
    files
}

/// The first frame of the state `not-determined` that does not fit: VL and place.
pub const MOVED: (u16, u32) = (17, 6);

/// From one frame on a VL goes on 3 ms later on both networks: no placement fits, and none is told.
fn not_determined(dir: &Path) -> Files {
    let (vl, nth) = MOVED;
    let moved = Fault::ShiftFrom {
        net: Nets::Both,
        vl,
        nth,
        ns: 3_000_000,
    };
    let capture = Capture::new(PERIODS, vec![moved]);
    let files = capture.write(dir);
    for net in [Net::A, Net::B] {
        let first = format!("frame {}", capture.record(net, vl, nth));
        let reasons = vec![
            reason("TIME-018", &first, ""),
            reason("TIME-013", "run", ""),
        ];
        files.one(net, &Result::unplaced(reasons));
    }
    files.both(&Result::pass());
    files
}

/// The frame of A that comes a second time in [`twice`]: VL and place.
pub const TWICE: (u16, u32) = (17, 5);

/// Writes a capture with a frame of A that comes again 100 us later on the same entry; the path of the
/// recording of A.
pub fn twice(dir: &Path) -> PathBuf {
    let mut capture = Capture::new(PERIODS, Vec::new());
    let at = capture.index(Net::A, TWICE.0, TWICE.1);
    let mut again = capture.frames[0][at].clone();
    again.t_ns += 100_000;
    capture.frames[0].insert(at + 1, again);
    let files = capture.write(dir);
    let second = format!("frame {}", at + 2);
    let numbers = format!(
        "found={n} expected={} before={}",
        TWICE.1 + 1,
        at + 1,
        n = TWICE.1
    );
    let of_a = vec![
        reason("SEQ-001", &second, &numbers),
        at_entry(&capture, "TIME-017", TWICE, 2),
        reason("TIME-013", "run", ""),
    ];
    files.one(Net::A, &Result::new("FAIL", of_a));
    files.one(Net::B, &Result::pass());
    files.path("-A.pcapng")
}

/// Writes a right capture whose first frame on each network came `late_ns` after its time; the path of the
/// recording of A.
pub fn first_late(dir: &Path, late_ns: i64) -> PathBuf {
    let mut capture = Capture::new(PERIODS, Vec::new());
    for frames in &mut capture.frames {
        frames[0].t_ns += late_ns;
    }
    passing(&capture, dir).path("-A.pcapng")
}

/// How long after that of A the copy of B comes in the state `pair`, ns.
const APART_NS: i64 = 3_500;

/// Right copies, those of B a little later; the frame [`LATE`] of A is late within its limit.
fn apart(dir: &Path) -> Files {
    let mut capture = Capture::new(PERIODS, Vec::new());
    for p in &mut capture.frames[1] {
        p.t_ns += APART_NS;
    }
    let late = capture.index(Net::A, LATE.0, LATE.1);
    capture.frames[0][late].t_ns += 100_000;
    passing(&capture, dir)
}

/// Faults of A and of the copies; for `newer-form` and `unknown-code` the same frames.
fn failing(state: &str, dir: &Path) -> Files {
    let late = Fault::Shift {
        net: Nets::A,
        vl: LATE.0,
        nth: LATE.1,
        ns: 100_000,
    };
    let lost = Fault::Drop {
        net: Nets::A,
        vl: 18,
        nth: 7,
        count: 1,
    };
    let mut capture = Capture::new(PERIODS, vec![late, lost]);
    let mut of_a = Vec::new();
    let mut of_both = Vec::new();
    let mut at = |net: Net, (vl, nth): (u16, u32), code: &str, values: &str| {
        let record = capture.record(net, vl, nth);
        of_a.push((record, code.to_owned(), values.to_owned()));
        record
    };
    let (vl, first) = WRONG_TTL;
    for nth in first..first + WRONG_TTLS {
        at(Net::A, (vl, nth), "IPV4-005", "found=64 expected=1");
    }
    at(Net::A, (18, 3), "UDP-004", "found=110 expected=108");
    at(Net::A, (18, 3), "UDP-006", "");
    let macs = [Net::B, Net::A].map(|net| {
        let frame = &capture.frames[net as usize][capture.index(net, 18, 9)];
        let hex: Vec<_> = frame.bytes[6..12]
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        hex.join(":")
    });
    let other = format!("found={} expected={}", macs[0], macs[1]);
    at(Net::A, (18, 9), "ETH-001", &other);
    at(Net::A, (19, 6), "ETH-011", "");
    let before = capture.record(Net::A, 18, 6);
    let other = format!("found=8 expected=7 before={before}");
    at(Net::A, (18, 8), "SEQ-001", &other);
    let copy = |net: Net, vl: u16, nth: u32| capture.record(net, vl, nth);
    let differs = copy(Net::A, vl, first);
    let missing = copy(Net::B, 18, 7);
    let same = copy(Net::B, vl, first);
    of_both.push(reason(
        "DUAL-006",
        &format!("frame A {differs}"),
        &format!("copy={same} offset=22 bytes=3"),
    ));
    of_both.push(reason(
        "DUAL-002",
        &format!("frame B {missing}"),
        "number=7",
    ));
    of_a.sort();
    let mut lines: Vec<String> = of_a
        .iter()
        .map(|(record, code, values)| reason(code, &format!("frame {record}"), values))
        .collect();
    lines.push(at_entry(&capture, "TIME-016", (18, 7), 1));
    lines.push(reason("TIME-013", "run", ""));
    for nth in first..first + WRONG_TTLS {
        capture.set_ttl(Net::A, (vl, nth), 64);
    }
    let of_b = capture.index(Net::B, 18, 9);
    let mac_end = capture.frames[1][of_b].bytes[SRC_MAC_END];
    let of_a = capture.index(Net::A, 18, 9);
    capture.frames[0][of_a].bytes[SRC_MAC_END] = mac_end;
    let long = capture.index(Net::A, 18, 3);
    capture.frames[0][long].bytes[UDP_LENGTH_END] = 110;
    let files = capture.write(dir);
    if state == "unknown-code" {
        let record = differs + 1;
        lines = vec![
            format!("reason failure IPV4-099 TOR-TXCAP-201 frame {record} found=0x40"),
            at_entry(&capture, "TIME-016", (18, 7), 1),
            "reason failure NEW-001 TOR-TXCAP-202 run limit=3".to_owned(),
            reason("TIME-013", "run", ""),
        ];
    }
    let mut results = [
        Result::new("FAIL", lines),
        Result::pass(),
        Result::new("FAIL", of_both),
    ];
    for result in &mut results {
        match state {
            "newer-form" => result.form = 2,
            "unknown-code" => result.version += 1,
            _ => {}
        }
    }
    let [a, b, both] = results;
    files.one(Net::A, &a);
    files.one(Net::B, &b);
    files.both(&both);
    files
}

/// Frames of A left out: no placement fits, and the comparison was not made.
fn no_placement(dir: &Path) -> Files {
    let lost = |vl, nth| Fault::Drop {
        net: Nets::A,
        vl,
        nth,
        count: 1,
    };
    let capture = Capture::new(PERIODS, vec![lost(17, 20), lost(19, 41)]);
    let files = capture.write(dir);
    let a = vec![reason("TIME-013", "run", "")];
    files.one(Net::A, &Result::unplaced(a));
    files.one(Net::B, &Result::pass());
    files
}

/// A capture too short for a verdict.
fn no_verdict(files: &Files) {
    let short = || {
        let why = reason("TIME-008", "run", "frames=90 least=112");
        Result::new(
            "ERROR no stretch of frames without a pause covers two periods",
            vec![why],
        )
    };
    files.one(Net::A, &short());
    files.one(Net::B, &short());
    fs::remove_file(files.path("-AB.result.txt")).expect("the comparison");
}

/// Recordings without their last block.
fn unusable(dir: &Path) -> Files {
    let mut capture = Capture::new(PERIODS, Vec::new());
    capture.whole = false;
    let files = capture.write(dir);
    let cut = |place| {
        let why = reason("CAP-016", place, "");
        Result::new(
            "ERROR capture without its closing statistics block",
            vec![why],
        )
    };
    files.one(Net::A, &cut("file capture"));
    files.one(Net::B, &cut("file capture"));
    files.both(&cut("file capture-a"));
    files
}

/// Reasons of the states `many` and `long`.
pub const MANY: usize = 5000;
pub const LONG: usize = 100_000;

/// A capture of `periods` periods with `n` reasons.
fn many(dir: &Path, periods: u32, n: usize) -> Files {
    let capture = Capture::new(periods, Vec::new());
    let files = capture.write(dir);
    let each = |from: usize, n: usize| -> Vec<String> {
        (from..from + n)
            .map(|record| {
                let (code, values) = if record % 3 == 0 {
                    ("IPV4-004", "found=0x10 expected=0x00")
                } else {
                    ("IPV4-005", "found=64 expected=1")
                };
                reason(code, &format!("frame {record}"), values)
            })
            .collect()
    };
    let a = capture.frames[0].len();
    assert!((n / 2..n).contains(&a), "{a} frames");
    files.one(Net::A, &Result::new("FAIL", each(1, a)));
    files.one(Net::B, &Result::new("FAIL", each(1, n - a)));
    files.both(&Result::pass());
    files
}
