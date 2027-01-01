// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The whole run in process, on files held in memory: the identification before any refusal, the
//! order of the refusals, an unreadable file, each missing option, and the `tx_100` inputs.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io;
use std::ops::Range;
use std::path::Path;

use super::*;
use crate::agent_capture::{AgentCapture, Order, SETUP};
use crate::checks::testkit::{self, HOUR_NS, Rec};
use crate::checks::{CheckFn, JUDGED, Outcome};
use crate::out::{Failure, Place, VERSION};

mod changed;
mod clock_blocks;
mod codes;
mod comparison;
mod network_b;
mod no_placement;
mod places;
mod result;
mod table_form;
mod told;
mod unfit;
mod with_result;

const TX100_TABLE: &[u8] = include_bytes!("../../../../tests/data/tx_100.table.bin");
const TX100_PCAP: &[u8] = include_bytes!("../../../../tests/data/tx_100.pcap");

/// A capture of the capture agent of the `tx_100` records.
fn tx100_capture() -> Vec<u8> {
    AgentCapture::of_classic(Order::Little, TX100_PCAP).bytes()
}

/// The options of a run on the `tx_100` files.
const N: [&str; 6] = ["--table", "t.bin", "--capture", "x.pcapng", "--net", "A"];

/// The identification of N, as printed.
const N_IDENT: [&str; 3] = [
    "option net=A",
    "input table t.bin",
    "input capture x.pcapng",
];

/// A command line and the files it may read.
#[derive(Clone)]
struct Setup {
    args: Vec<String>,
    files: BTreeMap<String, Vec<u8>>,
}

impl Setup {
    /// N with the `tx_100` files.
    fn n() -> Setup {
        Setup {
            args: N.map(str::to_owned).to_vec(),
            files: BTreeMap::from([
                ("t.bin".to_owned(), TX100_TABLE.to_vec()),
                ("x.pcapng".to_owned(), tx100_capture()),
            ]),
        }
    }

    /// Leaves out option `opt` and its value.
    fn without(mut self, opt: &str) -> Setup {
        let at = self.args.iter().position(|w| w == opt).unwrap();
        self.args.drain(at..at + 2);
        self
    }

    /// Sets option `opt` to `value`, given last.
    fn with(self, opt: &str, value: &str) -> Setup {
        self.without(opt).push(&[opt, value])
    }

    /// Appends the arguments `words`.
    fn push(mut self, words: &[&str]) -> Setup {
        self.args.extend(words.iter().map(|v| (*v).to_owned()));
        self
    }

    /// Puts the arguments `words` first.
    fn front(mut self, words: &[&str]) -> Setup {
        self.args
            .splice(0..0, words.iter().map(|v| (*v).to_owned()));
        self
    }

    /// Makes file `path` hold `bytes`.
    fn file(mut self, path: &str, bytes: &[u8]) -> Setup {
        self.files.insert(path.to_owned(), bytes.to_vec());
        self
    }

    /// Makes file `path` unreadable.
    fn gone(mut self, path: &str) -> Setup {
        self.files.remove(path);
        self
    }

    /// Runs the analyzer: its output lines and exit status.
    fn run(&self) -> (Vec<String>, u8) {
        let (lines, status, _) = self.run_reading();
        (lines, status)
    }

    /// Runs the analyzer: its output lines, exit status and the paths it read, in the order read.
    fn run_reading(&self) -> (Vec<String>, u8, Vec<String>) {
        self.run_on(REGISTRY)
    }

    /// [`run_reading`](Setup::run_reading) with the checks of `registry`.
    fn run_on(&self, registry: &[Check]) -> (Vec<String>, u8, Vec<String>) {
        let args: Vec<OsString> = self.args.iter().map(OsString::from).collect();
        let mut read = Vec::new();
        let report = run_on(registry, &args, |p: &Path| {
            let path = p.to_str().unwrap();
            read.push(path.to_owned());
            self.files
                .get(path)
                .cloned()
                .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))
        });
        let text = testkit::text(&report);
        let lines = text.lines().map(str::to_owned).collect();
        (lines, report.status(), read)
    }
}

#[test]
fn tor_txcap_012_a_refused_command_line_keeps_no_file() {
    let kept = |args: &[&str]| {
        let args: Vec<OsString> = args.iter().map(OsString::from).collect();
        let parsed = cli::parse(&args);
        let files = read_files(&parsed, &mut |_| Ok(vec![0; 1000]));
        let sizes = files.iter().map(|f| f.contents.as_ref().map(Vec::len));
        sizes.collect::<Vec<_>>()
    };
    assert_eq!(kept(&N), [Some(1000); 2]);
    // An option given twice names a third file.
    assert_eq!(
        kept(&[&N[..], &["--table", "u.bin"]].concat()),
        [Some(0); 3]
    );
}

/// Asserts an input error after the identification `ident`, and returns its `ERROR` line.
fn error_after(setup: &Setup, ident: &[&str]) -> String {
    let (lines, status) = setup.run();
    assert_eq!(status, 2, "{lines:?}");
    assert_eq!(lines[0], format!("tool {VERSION}"), "{lines:?}");
    let (last, middle) = lines[1..].split_last().unwrap();
    assert_eq!(middle, ident, "{lines:?}");
    assert!(last.starts_with("ERROR "), "{lines:?}");
    last.to_owned()
}

/// Whether `line` holds `word` as a whole word.
fn names(line: &str, word: &str) -> bool {
    line.split(' ').any(|w| w == word)
}

#[test]
fn tor_txcap_007_008_tx_100_passes_every_check() {
    // The bench run sends its sampling messages again: each copy takes an identification whose
    // datagram has ended.
    let (lines, status) = Setup::n().run();
    assert_eq!(status, 0, "{lines:?}");
    assert_eq!(lines[0], format!("tool {VERSION}"));
    assert_eq!(lines[1..=N_IDENT.len()], N_IDENT);
    let (last, values) = lines[1 + N_IDENT.len()..].split_last().unwrap();
    assert_eq!(last, "PASS");
    assert!(values.iter().all(|l| l.starts_with("value ")), "{lines:?}");
}

#[test]
fn tor_txcap_010_the_values_are_printed_with_failures_present_and_not_after_an_input_error() {
    let values = |lines: &[String]| -> Vec<String> {
        let of = lines.iter().filter(|l| l.starts_with("value "));
        of.cloned().collect()
    };
    // J of tx_100 and the clock data of the set-up line, 2000 ns and 5000 ppb: Ls is
    // 196 960 + 1 (0.9848 rounded up) + 4000 ns.
    let setup = SETUP.strip_prefix("softes664-capture/1 ").unwrap();
    // The figures of the placement were computed apart from this crate, with fractions by the text
    // of TOR-TXCAP-052: 15 842 hundredths of ppb, and spreads of 1088.79, 1090.38 and 1567.68 ns.
    let want = [
        "value skipped=0",
        &format!("value setup {setup}"),
        "value opening entry=0 time_us=0",
        "value losses=0 first=0 last=0 damaged=0",
        "value vl vl_id=0x0011 frames=640 entries=640 spread_ns=1089",
        "value vl vl_id=0x0012 frames=320 entries=320 spread_ns=1091",
        "value vl vl_id=0x0013 frames=1280 entries=1280 spread_ns=1568",
        "value rate_ppb=-158.42",
        "value j_ns=196960 limit_ns=200961",
        "value spread_ns=1568",
    ];
    let mut capture = AgentCapture::of_classic(Order::Little, TX100_PCAP);
    *capture.packets[100].data.last_mut().unwrap() ^= 0x80;
    let failing = Setup::n().capture(&capture.bytes());
    for (setup, ends) in [(Setup::n(), 0), (failing, 1)] {
        let (lines, status) = setup.run();
        assert_eq!(status, ends, "{lines:?}");
        assert_eq!(values(&lines), want);
    }
    for (name, fault, _) in FAULTS.iter().chain(&PLACEMENT_FAULTS) {
        let (lines, status) = fault(Setup::n()).run();
        assert_eq!(status, 2, "{name}");
        assert_eq!(values(&lines), Vec::<String>::new(), "{name}");
    }
}

#[test]
fn tor_txcap_002_only_the_files_given_are_read_each_occurrence_once() {
    for (setup, want) in [
        (Setup::n(), &["t.bin", "x.pcapng"][..]),
        // The table first, whatever the order of the options.
        (Setup::n().with("--table", "t.bin"), &["t.bin", "x.pcapng"]),
        (Setup::n().gone("t.bin"), &["t.bin", "x.pcapng"]),
        (Setup::n().front(&["--bogus"]), &["t.bin", "x.pcapng"]),
        (Setup::n().without("--capture"), &["t.bin"]),
        (
            Setup::n().push(&["--table", "u.bin"]),
            &["t.bin", "u.bin", "x.pcapng"],
        ),
        // The file of an option not of the list.
        (
            Setup::n().push(&["--console", "c.log"]),
            &["t.bin", "x.pcapng"],
        ),
    ] {
        let (lines, _, read) = setup.run_reading();
        assert_eq!(read, want, "{lines:?}");
    }
}

/// A fault: its name, how it changes a setup (what other faults changed in it stays), a word its
/// `ERROR` line names.
type Fault = (&'static str, fn(Setup) -> Setup, &'static str);

/// The faults of the files in the order the run refuses them, after one of the command line.
const FAULTS: [Fault; 8] = [
    ("command line", |s| s.with("--net", "C"), "--net"),
    ("unreadable table", |s| s.gone("t.bin"), "table"),
    ("unreadable capture", |s| s.gone("x.pcapng"), "capture"),
    // The reserved byte of the last schedule entry.
    (
        "table form",
        |s| s.table_edited(|b| b[TX100_TABLE.len() - 1] = 1),
        "entry",
    ),
    // The vl_id of VL record 1 that of record 0.
    (
        "table rules",
        |s| s.table_edited(|b| b.copy_within(VLS..VLS + 2, VLS + VL_LEN)),
        "vl_id",
    ),
    // The first byte of the byte-order magic.
    ("capture", |s| s.edited("x.pcapng", |b| b[8] ^= 1), "magic"),
    // The snap length holds for both tables, the first record is longer.
    (
        "record above snaplen",
        |s| s.edited("x.pcapng", lengthen_first_record),
        "snaplen",
    ),
    // Every VL record on network B only.
    (
        "limits",
        |s| {
            s.table_edited(|b| {
                for vl in b[VLS..VLS + 3 * VL_LEN].chunks_mut(VL_LEN) {
                    vl[8] = 2;
                }
            })
        },
        "network",
    ),
];

/// Gives `capture`, little-endian, the snap length 1536, 18 above the largest lmax a table may
/// have, and its first record 1600 bytes more.
fn lengthen_first_record(capture: &mut Vec<u8>) {
    let word = |b: &[u8], at: usize| u32::from_le_bytes(b[at..at + 4].try_into().unwrap());
    // Each block has its length at byte 4: the section, the interface, then the first packet.
    let len = |b: &[u8], block: usize| usize::try_from(word(b, block + 4)).unwrap();
    let interface = len(capture, 0);
    let packet = interface + len(capture, interface);
    let end = packet + len(capture, packet);
    capture[interface + 12..interface + 16].copy_from_slice(&1536_u32.to_le_bytes());
    // The length of the block, the captured and the original length, the length again.
    for at in [packet + 4, packet + 20, packet + 24, end - 4] {
        let longer = word(capture, at) + 1600;
        capture[at..at + 4].copy_from_slice(&longer.to_le_bytes());
    }
    capture.splice(packet + 28..packet + 28, [0; 1600]);
}

/// The faults of the placement in the order the run refuses them, after all of [`FAULTS`]: each
/// puts the kit's table and a capture of its own in the place of the files that can be read.
const PLACEMENT_FAULTS: [Fault; 3] = [
    // The segment after the pause has 3 frames, a period 4 entries.
    ("short segment", |s| s.kit(&[0..9, 40..43], 0), "segment"),
    // An hour is 28 125 periods of the kit's table.
    (
        "long pause",
        |s| s.kit(&[0..9, 9..13], HOUR_NS),
        "3600000000000",
    ),
    // After 600 s the frames of one segment fit a period more or less.
    ("two fit", |s| s.kit(&[0..9, 18_761..18_765], 0), "fitting"),
];

impl Setup {
    /// The kit's table and a capture of the frames `segments` of a run of it, a loss marked before
    /// each segment but the first, all frames after the first segment `later_ns` later.
    fn kit(self, segments: &[Range<usize>], later_ns: i64) -> Setup {
        let (recs, marks) = kit_recs(segments, later_ns);
        self.kit_file(&testkit::marked_file(&recs, &marks))
    }

    /// The kit's table and `capture`.
    fn kit_file(self, capture: &[u8]) -> Setup {
        self.table(&testkit::encode(&testkit::sample()))
            .capture(capture)
    }
}

/// The records of [`Setup::kit`] and the losses marked on them.
fn kit_recs(segments: &[Range<usize>], later_ns: i64) -> (Vec<Rec>, Vec<(usize, u32)>) {
    let periods = segments.last().unwrap().end.div_ceil(4);
    let all = testkit::run(&testkit::sample(), u32::try_from(periods).unwrap());
    let all = testkit::recs(&all);
    let (mut recs, mut marks) = (Vec::new(), Vec::new());
    for segment in segments {
        if !recs.is_empty() {
            marks.push((recs.len(), 1));
        }
        recs.extend_from_slice(&all[segment.clone()]);
    }
    for rec in &mut recs[segments[0].len()..] {
        rec.stamp_ns += later_ns;
    }
    (recs, marks)
}

/// Offset of the 3 VL records of `tx_100`'s table and the length of one (HLR-CFG-005).
const VLS: usize = 64;
const VL_LEN: usize = 16;

impl Setup {
    /// Makes the table hold `bytes`, unless it cannot be read.
    fn table(self, bytes: &[u8]) -> Setup {
        self.contents("t.bin", bytes)
    }

    /// Changes the table by `edit`, unless it cannot be read, and writes its CRC-32 again.
    fn table_edited(self, edit: impl FnOnce(&mut [u8])) -> Setup {
        self.edited("t.bin", |b| {
            edit(b);
            testkit::renew_crc(b);
        })
    }

    /// Changes the bytes of file `path` by `edit`, unless it cannot be read.
    fn edited(mut self, path: &str, edit: impl FnOnce(&mut Vec<u8>)) -> Setup {
        if let Some(held) = self.files.get_mut(path) {
            edit(held);
        }
        self
    }

    /// Makes the capture hold `bytes`, unless it cannot be read.
    fn capture(self, bytes: &[u8]) -> Setup {
        self.contents("x.pcapng", bytes)
    }

    fn contents(mut self, path: &str, bytes: &[u8]) -> Setup {
        if let Some(held) = self.files.get_mut(path) {
            *held = bytes.to_vec();
        }
        self
    }

    /// The identification lines of N as this setup's files and network change them.
    fn ident(&self) -> Vec<String> {
        let net = self.args.last().unwrap();
        let input = |role: &str, path: &str| {
            let word = if self.files.contains_key(path) {
                ""
            } else {
                "unreadable "
            };
            format!("input {role} {word}{path}")
        };
        vec![
            format!("option net={net}"),
            input("table", "t.bin"),
            input("capture", "x.pcapng"),
        ]
    }

    /// The `ERROR` line after the whole identification [`Setup::ident`].
    fn error(&self) -> String {
        let ident = self.ident();
        error_after(self, &ident.iter().map(String::as_str).collect::<Vec<_>>())
    }
}

#[test]
fn tor_txcap_008_011_of_several_faults_the_first_in_the_order_of_the_run_decides() {
    for (at, (name, first, word)) in FAULTS.iter().enumerate() {
        let alone = first(Setup::n()).error();
        assert!(names(&alone, word), "{name}: {alone}");
        for (other, second, _) in &FAULTS[at + 1..] {
            let both = second(first(Setup::n())).error();
            assert_eq!(both, alone, "{name} and {other}");
            assert_ne!(second(Setup::n()).error(), alone, "{name} and {other}");
        }
        let all = FAULTS[at..].iter().fold(Setup::n(), |s, (_, f, _)| f(s));
        assert_eq!(all.error(), alone, "{name} with the faults after it");
    }
}

/// Verifies TOR-TXCAP-008, 011, 099, 110, 112: an input error of the placement stands alone after
/// the identification, also where checks would fail, and comes after every other input error.
#[test]
fn tor_txcap_008_011_the_input_errors_of_the_placement_come_last_and_alone() {
    let spoiled: [fn(&mut Rec); 2] = [
        // The IPv4 checksum (033); for 110 and 112 also a frame of no VL (031, 050).
        |rec| rec.data[24] ^= 1,
        |rec| rec.data[5] = 0x99,
    ];
    let changed = |segments: &[Range<usize>], later_ns, change: fn(&mut Rec)| {
        let (mut recs, marks) = kit_recs(segments, later_ns);
        change(&mut recs[4]);
        Setup::n().kit_file(&testkit::marked_file(&recs, &marks))
    };
    for (name, fault, word) in PLACEMENT_FAULTS {
        let alone = fault(Setup::n()).error();
        assert!(names(&alone, word), "{name}: {alone}");
        // Beside it every fault of the others decides; that of the table's form is made for the
        // bytes of `tx_100` only.
        for (other, first, word) in FAULTS.iter().filter(|f| f.0 != "table form") {
            let both = first(fault(Setup::n())).error();
            assert!(names(&both, word) && both != alone, "{other}: {both}");
        }
    }
    let short = |change| changed(&[0..9, 40..43], 0, change).error();
    let long = |change| changed(&[0..9, 9..13], HOUR_NS, change).error();
    for change in spoiled {
        assert_eq!(short(change), PLACEMENT_FAULTS[0].1(Setup::n()).error());
        assert_eq!(long(change), PLACEMENT_FAULTS[1].1(Setup::n()).error());
    }
    let unclear = |change| changed(&[0..9, 18_761..18_765], 0, change);
    let two = PLACEMENT_FAULTS[2].1(Setup::n()).error();
    assert_eq!(unclear(spoiled[0]).error(), two);
    // With a frame of no VL no placement fits: the run is judged (111).
    let (lines, status) = unclear(spoiled[1]).run();
    assert_eq!(status, 1, "{lines:?}");
    assert!(
        lines
            .iter()
            .any(|l| l.starts_with("FAIL TOR-TXCAP-050 frame 5 "))
    );
}

/// Verifies TOR-TXCAP-011, 099, 110, 112: a short segment before a long pause before two
/// placements.
#[test]
fn tor_txcap_011_of_several_input_errors_of_the_placement_the_first_decides() {
    let error = |segments: &[Range<usize>], later_ns| {
        let e = Setup::n().kit(segments, later_ns).error();
        let of = |word: &str| names(&e, word);
        [of("segment"), of("3600000000000"), of("fitting")]
    };
    // Two sizes fit each of these pauses, or would.
    assert_eq!(error(&[0..9, 9..12], HOUR_NS), [true, false, false]);
    assert_eq!(error(&[0..8, 9..13], HOUR_NS), [true, false, false]);
    assert_eq!(error(&[0..9, 9..13], HOUR_NS), [false, true, false]);
    // The step is 1 ms longer than that.
    let hour = HOUR_NS - 1_000_000;
    assert_eq!(error(&[0..9, 9..13], hour), [false, false, true]);
}

/// The failure lines of a run that is judged.
fn judged(setup: &Setup) -> Vec<String> {
    let (lines, status) = setup.run();
    let fails = lines.iter().filter(|l| l.starts_with("FAIL "));
    let fails: Vec<String> = fails.cloned().collect();
    assert_eq!(status, u8::from(!fails.is_empty()), "{lines:?}");
    fails
}

/// Verifies TOR-TXCAP-007: the requirements of the placement but 050 have no failure line.
#[test]
fn tor_txcap_007_of_the_placement_only_050_has_failure_lines() {
    assert_eq!(judged(&Setup::n().kit(&[0..9, 20..30], 0)), [""; 0]);
    // A frame left out without a mark, and no frame.
    let mut recs = testkit::recs(&testkit::run(&testkit::sample(), 5));
    recs.remove(13);
    let none_fits = Setup::n().kit_file(&testkit::marked_file(&recs, &[]));
    let no_frame = Setup::n().kit_file(&testkit::marked_file(&[], &[]));
    for (setup, place) in [(none_fits, "frame 14 "), (no_frame, "run ")] {
        let lines = judged(&setup);
        let of_050 = format!("FAIL TOR-TXCAP-050 {place}");
        assert!(lines.iter().any(|l| l.starts_with(&of_050)), "{lines:?}");
        for uid in [52, 93, 99, 107, 110, 111, 112] {
            let named = format!("TOR-TXCAP-{uid:03}");
            assert!(!lines.iter().any(|l| l.contains(&named)), "{lines:?}");
        }
    }
}

/// Verifies TOR-TXCAP-007, 031 to 043: a check is blocked only where a frame ends before the bytes
/// it needs, and by the one that fails for their absence.
#[test]
fn tor_txcap_007_the_blocked_lines_of_one_changed_frame() {
    // The first of VL 18: 60 bytes, 16 of IP data, UDP 1002 to 2002.
    let blocked = |change: &dyn Fn(&mut Vec<u8>)| {
        let mut recs = testkit::recs(&testkit::run(&testkit::sample(), 5));
        change(&mut recs[1].data);
        let lines = judged(&Setup::n().kit_file(&testkit::marked_file(&recs, &[])));
        let mut found = Vec::new();
        for line in &lines {
            let words: Vec<&str> = line.split(' ').collect();
            if let [_, uid, "run", "not", "judged:", by, "failed"] = words[..] {
                let number = |uid: &str| uid[uid.len() - 3..].parse::<u16>().unwrap();
                found.push((number(uid), number(by)));
            }
        }
        found
    };
    let of_total = |total: u8| move |d: &mut Vec<u8>| d[16..18].copy_from_slice(&[0, total]);
    assert_eq!(blocked(&|_| {}), []);
    // Of no VL below 14 bytes.
    for (len, want) in [
        (12, &[(39, 32)][..]),
        (13, &[(39, 32)]),
        (14, &[(34, 33), (39, 32)]),
        (33, &[(34, 33)]),
    ] {
        assert_eq!(blocked(&|d| d.truncate(len)), want, "{len} bytes");
    }
    for (total, want) in [
        (20, &[(43, 35)][..]),
        (21, &[(43, 35)]),
        (23, &[(43, 35)]),
        (24, &[]),
    ] {
        assert_eq!(blocked(&of_total(total)), want, "total length {total}");
    }
    // The addresses of no port too, and a whole UDP header with the ports of none.
    let no_address = |d: &mut Vec<u8>| {
        of_total(23)(d);
        d[29] = 9;
    };
    assert_eq!(blocked(&no_address), [(43, 35)]);
    assert_eq!(blocked(&|d| d[34] = 0xff), []);
}

/// Verifies TOR-TXCAP-010, 050: the whole report of a capture without an ES frame and with losses.
#[test]
fn tor_txcap_010_the_report_of_a_capture_without_a_frame() {
    let mut recs = testkit::recs(&testkit::run(&testkit::sample(), 1))[..3].to_vec();
    for rec in &mut recs {
        rec.data[6] = 0;
    }
    let file = testkit::marked_file(&recs, &[(1, 3), (2, 4)]);
    let (lines, status) = Setup::n().kit_file(&file).run();
    assert_eq!(status, 1);
    let setup = SETUP.strip_prefix("softes664-capture/1 ").unwrap();
    let want = [
        &format!("tool {VERSION}"),
        "option net=A",
        "input table t.bin",
        "input capture x.pcapng",
        "FAIL TOR-TXCAP-050 run no frame of the ES",
        "value skipped=3",
        &format!("value setup {setup}"),
        "value opening none",
        "value losses=7 first=7 last=0 damaged=0",
        "value vl vl_id=0x0011 frames=0 entries=none spread_ns=none",
        "value vl vl_id=0x0012 frames=0 entries=none spread_ns=none",
        "value vl vl_id=0x0013 frames=0 entries=none spread_ns=none",
        "value rate_ppb=none",
        "value j_ns=76160 limit_ns=80161",
        "value spread_ns=none",
        "FAIL",
    ];
    assert_eq!(lines, want);
}

/// A registry of `run` for every requirement a run judges.
fn every_check(run: CheckFn) -> Vec<Check> {
    JUDGED.iter().map(|&uid| Check { uid, run }).collect()
}

/// The check that finds nothing.
fn passes(_: &Inputs<'_>) -> Outcome {
    Outcome::default()
}

/// Two periods and more of the kit's table of the largest J, each frame of the record indices
/// `late` so many ns late.
fn with_late(late: &[(Range<usize>, i64)]) -> Setup {
    let t = testkit::sample_most_jitter();
    let mut recs = testkit::recs(&testkit::run(&t, 3));
    for (records, late_ns) in late {
        for rec in &mut recs[records.clone()] {
            rec.stamp_ns += late_ns;
        }
    }
    let file = testkit::marked_file(&recs, &[]);
    Setup::n().table(&testkit::encode(&t)).capture(&file)
}

/// A capture with two steps that could hide a frame, from record 3 to 4 and from 20 to 21.
fn with_two_hidden() -> Setup {
    with_late(&[(3..10, 500_000), (20..393, 500_000)])
}

/// Verifies TOR-TXCAP-008, 011, 109: when no check fails, a step that could hide a missing frame
/// ends the run in one `ERROR` line after the identification, for the first of several.
#[test]
fn tor_txcap_008_109_a_hidden_frame_is_an_input_error_when_no_check_failed() {
    let setup = with_two_hidden();
    for registry in [&every_check(passes), REGISTRY] {
        let (lines, status, _) = setup.run_on(registry);
        assert_eq!(status, 2, "{lines:?}");
        assert_eq!(lines.len(), 2 + N_IDENT.len(), "{lines:?}");
        assert_eq!(lines[0], format!("tool {VERSION}"));
        assert_eq!(lines[1..=N_IDENT.len()], N_IDENT);
        let error = lines.last().unwrap();
        assert!(error.starts_with("ERROR "), "{error}");
        assert!(names(error, "3") && names(error, "4"), "{error}");
        assert!(!names(error, "20") && !names(error, "21"), "{error}");
        // 10 us less are too short: 990 000 + 500 000 + 4000 ns against 1 499 843.
        let (lines, status, _) = with_late(&[(3..393, 490_000)]).run_on(registry);
        assert_eq!((status, lines.last().unwrap().as_str()), (0, "PASS"));
        let values = lines.iter().filter(|l| l.starts_with("value ")).count();
        assert_eq!(values + 2 + N_IDENT.len(), lines.len(), "{lines:?}");
        assert!(values > 0, "{lines:?}");
    }
}

/// Verifies TOR-TXCAP-008, 109: beside one failure line, a blocked one or one of a check not built
/// the step is not judged, and the values stay.
#[test]
fn tor_txcap_008_109_a_hidden_frame_is_not_judged_beside_a_failure_line() {
    let fails: CheckFn = |inputs| {
        let capture = &inputs.capture;
        let place = Place::frame(capture.resolution, &capture.records[5]);
        let text = "made up".to_owned();
        Outcome {
            failures: vec![Failure {
                uid: 77,
                place,
                text,
            }],
            blocked_by: None,
            ..Outcome::default()
        }
    };
    let blocked: CheckFn = |_| Outcome {
        failures: Vec::new(),
        blocked_by: Some(50),
        ..Outcome::default()
    };
    let with = |run: Option<CheckFn>| {
        let mut registry = every_check(passes);
        registry.retain(|check| check.uid != 77);
        registry.extend(run.map(|run| Check { uid: 77, run }));
        with_two_hidden().run_on(&registry)
    };
    for (run, line) in [
        (Some(fails), "FAIL TOR-TXCAP-077 frame 6 "),
        (Some(blocked), "FAIL TOR-TXCAP-077 run blocked "),
        (None, "FAIL TOR-TXCAP-077 run not built"),
    ] {
        let (lines, status, _) = with(run);
        assert_eq!(status, 1, "{lines:?}");
        let (last, rest) = lines[1 + N_IDENT.len()..].split_last().unwrap();
        assert_eq!(last, "FAIL");
        assert!(rest[0].starts_with(line), "{lines:?}");
        // Opening, losses, set-up, limits, rate, spread, records skipped and three VLs.
        assert_eq!(rest.len(), 1 + 10, "{lines:?}");
        assert!(
            rest[1..].iter().all(|l| l.starts_with("value ")),
            "{lines:?}"
        );
    }
}

/// The kit's table of an entry distance of 1 ms and a capture without a packet whose set-up line
/// gives the stamps the accuracy `stamp_acc_ns` and the clock no error.
fn sent_every_ms(stamp_acc_ns: i64) -> Setup {
    let mut capture = AgentCapture::new(Order::Little, Vec::new());
    testkit::set_clock(&mut capture, stamp_acc_ns, 0);
    Setup::n()
        .table(&testkit::encode(&testkit::sample_every_ms()))
        .capture(&capture.bytes())
}

#[test]
fn tor_txcap_098_ls_at_the_entry_distance_is_an_input_error() {
    // Ls is 76 160 ns + 2 x the accuracy, the entry distance 1 000 000 ns.
    let e = sent_every_ms(461_920).error();
    assert!(names(&e, "Ls") && names(&e, "1000000"), "{e}");
    let (lines, status) = sent_every_ms(461_919).run();
    assert_eq!(status, 1, "{lines:?}");
    assert_eq!(lines.last().unwrap(), "FAIL", "{lines:?}");
}

#[test]
fn tor_txcap_004_a_classic_pcap_file_is_an_input_error() {
    let e = Setup::n().capture(TX100_PCAP).error();
    assert!(names(&e, "capture") && names(&e, "pcapng"), "{e}");
}

#[test]
fn tor_txcap_004_a_snaplen_that_could_cut_a_frame_of_the_table_is_an_input_error() {
    // The largest lmax of tx_100 is 1518.
    let with = |snaplen| {
        let mut capture = AgentCapture::of_classic(Order::Big, TX100_PCAP);
        capture.interface.snaplen = snaplen;
        Setup::n().capture(&capture.bytes())
    };
    let e = with(1535).error();
    assert!(names(&e, "snaplen") && names(&e, "1535,"), "{e}");
    assert_eq!(with(1536).run().1, 0);
}

#[test]
fn tor_txcap_006_008_a_refused_word_leaves_the_identification_whole() {
    for (setup, word) in [
        (Setup::n().push(&["--version"]), "7"),
        (Setup::n().front(&["--mode"]), "1"),
        (Setup::n().push(&["--net"]), "--net"),
    ] {
        let e = error_after(&setup, &N_IDENT);
        assert!(names(&e, word), "{e}");
        assert!(!e.contains("missing"), "{e}");
    }
}

#[test]
fn tor_txcap_006_each_occurrence_of_an_option_has_its_line() {
    let setup = Setup::n()
        .front(&["--capture", "gone", "--net", "a"])
        .push(&["--table", "t.bin"]);
    let e = error_after(
        &setup,
        &[
            "option net=a",
            "option net=A",
            "input table t.bin",
            "input table t.bin",
            "input capture unreadable gone",
            "input capture x.pcapng",
        ],
    );
    assert!(names(&e, "--net"), "{e}");
}

#[test]
fn tor_txcap_006_011_a_missing_option_has_no_line_and_the_error_names_it() {
    for (opt, at) in [("--net", 0), ("--table", 1), ("--capture", 2)] {
        let mut ident = N_IDENT.to_vec();
        ident.remove(at);
        let alone = Setup::n().without(opt);
        let e = error_after(&alone, &ident);
        assert!(names(&e, opt), "{e}");
        // Also beside a defect of a word and of each file left.
        let spoiled = alone.push(&["--bogus"]).table(b"").capture(b"");
        let e = error_after(&spoiled, &ident);
        assert!(names(&e, opt), "{e}");
    }
    let nothing = Setup {
        args: Vec::new(),
        files: BTreeMap::new(),
    };
    let e = error_after(&nothing, &[]);
    for opt in ["--table", "--capture", "--net"] {
        assert!(names(&e, opt), "{e}");
    }
}

#[test]
fn tor_txcap_113_a_path_that_begins_with_unreadable_and_a_blank_is_an_input_error() {
    let path = "unreadable t.bin";
    let setup = Setup::n().file(path, TX100_TABLE).with("--table", path);
    // The input error comes whether the file can be read or not; its line shows which.
    let ident = [N_IDENT[0], r"input table unreadable\x20t.bin", N_IDENT[2]];
    let e = error_after(&setup, &ident);
    assert!(names(&e, "--table"), "{e}");
    let ident = [
        N_IDENT[0],
        r"input table unreadable unreadable\x20t.bin",
        N_IDENT[2],
    ];
    let e = error_after(&setup.gone(path), &ident);
    assert!(names(&e, "--table"), "{e}");
}

#[test]
fn tor_txcap_006_a_path_with_the_word_unreadable_elsewhere_is_a_path_like_any_other() {
    for path in [
        "unreadable",
        "./unreadable x",
        "a/unreadable/t.bin",
        "x unreadable",
    ] {
        for (opt, role, bytes) in [
            ("--table", "table", TX100_TABLE),
            ("--capture", "capture", &tx100_capture()),
        ] {
            let setup = Setup::n().file(path, bytes).with(opt, path);
            let (lines, status) = setup.run();
            assert_eq!(status, 0, "{lines:?}");
            assert!(lines.contains(&format!("input {role} {path}")), "{lines:?}");
            let (lines, status) = setup.gone(path).run();
            assert_eq!(status, 2, "{lines:?}");
            let shown = format!("input {role} unreadable {path}");
            assert!(lines.contains(&shown), "{lines:?}");
        }
    }
}

#[test]
fn tor_txcap_113_a_word_a_line_cannot_show_is_an_input_error_and_is_escaped() {
    let path = "t\nPASS";
    let setup = Setup::n().file(path, TX100_TABLE).with("--table", path);
    let ident = ["option net=A", r"input table t\x0aPASS", N_IDENT[2]];
    let e = error_after(&setup, &ident);
    assert!(names(&e, "--table"), "{e}");
    let ident = [
        "option net=A",
        r"input table unreadable t\x0aPASS",
        N_IDENT[2],
    ];
    error_after(&setup.gone(path), &ident);
    let e = error_after(
        &Setup::n().with("--net", "A\r"),
        &[r"option net=A\x0d", N_IDENT[1], N_IDENT[2]],
    );
    assert!(names(&e, "--net"), "{e}");
    // A backslash: the file `t\x20` exists and is not the file `t `.
    let path = r"t\x20";
    let setup = Setup::n().file(path, TX100_TABLE).with("--table", path);
    let ident = [N_IDENT[0], r"input table t\x5cx20", N_IDENT[2]];
    let e = error_after(&setup, &ident);
    assert!(names(&e, "--table"), "{e}");
    // An unknown option has no line and the refusal names its place, never the word.
    let e = error_after(&Setup::n().push(&["--a\nPASS"]), &N_IDENT);
    assert!(names(&e, "7") && !e.contains("PASS"), "{e}");
}

#[cfg(unix)]
#[test]
fn tor_txcap_113_a_path_that_is_not_utf8_is_read_as_given_and_refused() {
    use std::os::unix::ffi::OsStringExt;
    let bad = OsString::from_vec(b"t\xff".to_vec());
    let mut args: Vec<OsString> = N.map(OsString::from).to_vec();
    args[1].clone_from(&bad);
    let report = run(&args, |p: &Path| {
        let table = p.as_os_str() == bad;
        Ok(if table {
            TX100_TABLE.to_vec()
        } else {
            tx100_capture()
        })
    });
    assert_eq!(report.status(), 2);
    let text = testkit::text(&report);
    let lines: Vec<&str> = text.lines().collect();
    let ident = [N_IDENT[0], r"input table t\xff", N_IDENT[2]];
    assert_eq!(lines[1..4], ident, "{text}");
    assert_eq!(lines.len(), 5, "{text}");
    assert!(names(lines[4], "--table"), "{text}");
}
