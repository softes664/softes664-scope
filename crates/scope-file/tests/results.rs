// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Result files of the analyzer beside a capture: which are shown, and which frame a record is.

use std::fmt::Write as _;
use std::fs;
use std::path::Path;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use scope_core::judgement::{Dictionary, Role, Verdict};
use scope_core::model::{Net, Run};
use scope_core::table::PERIOD_NS;
use scope_file::open;
use scope_file::results::{Inputs, Outcome, Results, Slot, find};
use sha2::{Digest, Sha256};
use softes664_capture_agent::pcapng::{
    Packet, Section, Totals, enhanced_packet, first_blocks, statistics,
};
use tempfile::TempDir;

/// Byte of the source MAC that tells the network, and its value on B.
const NET_BYTE: usize = 11;
const ON_B: u8 = 0x40;

/// Frames of `net` from the sample, each with its stamp.
fn frames(net: Net) -> Vec<(u64, Vec<u8>)> {
    let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/data/tx_100.pcap");
    let ch = scope_file::pcap::read(&fs::read(sample).unwrap())
        .unwrap()
        .channel;
    let all = ch.stamps.iter().zip(&ch.ranges).take(40);
    all.map(|(&stamp, range)| {
        let mut frame = ch.data[range.clone()].to_vec();
        if net == Net::B {
            frame[NET_BYTE] = ON_B;
        }
        (u64::try_from(stamp).unwrap(), frame)
    })
    .collect()
}

/// The recorder's file with `frames`.
fn recording(frames: &[(u64, Vec<u8>)]) -> Vec<u8> {
    let section = Section {
        interface: "eth0",
        card: "8086:1521",
        system: "Linux 7.0",
        set_up: "softes664-capture/1 card=8086:1521 mode=adapter stamp_acc_ns=1 timebase_ppb=2 \
                 evidence=T agent=0 config_sha256=0",
    };
    let mut file = first_blocks(&section).unwrap();
    for (n, (stamp_ns, data)) in (1..).zip(frames) {
        let packet = Packet {
            number: n,
            stamp_ns: *stamp_ns,
            tag: None,
            data,
            losses: 0,
        };
        enhanced_packet(&packet, &mut file).unwrap();
    }
    let totals = Totals {
        stamp_ns: 1,
        card_drops: 0,
        socket_drops: 0,
        losses: 0,
        damaged: 0,
    };
    file.extend(statistics(&totals).unwrap());
    file
}

fn table() -> Vec<u8> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/data/tx_100.table.bin");
    fs::read(path).unwrap()
}

fn sum(bytes: &[u8]) -> String {
    let mut out = String::new();
    for b in Sha256::digest(bytes) {
        write!(out, "{b:02x}").unwrap();
    }
    out
}

/// A folder with the capture `x` of both networks and its table.
struct Capture {
    dir: TempDir,
    a: Vec<u8>,
    b: Vec<u8>,
    table: Vec<u8>,
}

impl Capture {
    fn new() -> Self {
        let this = Self {
            dir: TempDir::new().unwrap(),
            a: recording(&frames(Net::A)),
            b: recording(&frames(Net::B)),
            table: table(),
        };
        this.put("x-A.pcapng", &this.a);
        this.put("x-B.pcapng", &this.b);
        this.put("x.table.bin", &this.table);
        this
    }

    fn put(&self, name: &str, bytes: &[u8]) {
        fs::write(self.dir.path().join(name), bytes).unwrap();
    }

    fn open(&self, name: &str) -> (Run, Results) {
        let run = open(&self.dir.path().join(name)).unwrap();
        let results = find(&run);
        (run, results)
    }

    /// What lies under the name of `slot`.
    fn outcome(&self, slot: Slot) -> Option<Outcome> {
        let (_, results) = self.open("x-A.pcapng");
        let found = results.slots().iter().find(|(s, _)| *s == slot);
        found.unwrap().1.clone()
    }
}

/// A result of the run on `capture` with `net`, whose detail lines are `lines`.
fn one(table: &str, capture: &str, net: &str, lines: &str) -> String {
    format!(
        "softes664-result/1 reasons=1\nsha256 table {table}\nsha256 capture {capture}\n\
         tool 0.4.0\noption net={net}\ninput table t\ninput capture c\n{lines}"
    )
}

const PASSED: &str = "placement fits=yes\npart frames=0 openings=1\n\
                      section frames=0 rate_ppb=0.00 spread_ns=0\nPASS\n";
const FAILED: &str = "placement fits=no\nreason failure IPV4-005 TOR-TXCAP-033 frame 3 found=64 \
                      expected=1\nFAIL\n";

const FAILED_FRAME: &str = "reason failure IPV4-005 TOR-TXCAP-033 frame 3 found=64 expected=1\n";

fn both(table: &str, a: &str, b: &str) -> String {
    format!(
        "softes664-result/1 reasons=1\nsha256 table {table}\nsha256 capture-a {a}\n\
         sha256 capture-b {b}\ntool 0.4.0\ninput table t\n\
         reason failure DUAL-002 TOR-TXCAP-121 frame A 5 number=1\n\
         reason failure DUAL-002 TOR-TXCAP-121 frame B 7 number=2\nFAIL\n"
    )
}

fn is_shown(outcome: Option<Outcome>, verdict: &Verdict) -> bool {
    matches!(outcome, Some(Outcome::Shown(b)) if b.judgement.verdict == *verdict)
}

#[test]
fn the_results_of_the_open_files_are_shown() {
    let c = Capture::new();
    let (t, a, b) = (sum(&c.table), sum(&c.a), sum(&c.b));
    c.put("x-A.result.txt", one(&t, &a, "A", FAILED).as_bytes());
    c.put("x-B.result.txt", one(&t, &b, "B", PASSED).as_bytes());
    c.put("x-AB.result.txt", both(&t, &a, &b).as_bytes());
    // either recording opens all of them
    for name in ["x-A.pcapng", "x-B.pcapng"] {
        let (run, results) = c.open(name);
        let verdicts: Vec<_> = results
            .shown()
            .map(|(s, b)| (s, &b.judgement.verdict))
            .collect();
        let expected = [
            (Slot::A, &Verdict::Fail),
            (Slot::B, &Verdict::Pass),
            (Slot::Ab, &Verdict::Fail),
        ];
        assert_eq!(verdicts, expected);
        let marked: Vec<_> = results.frames().map(|(c, i, _)| (c, i)).collect();
        assert_eq!(marked, [(0, 2), (0, 4), (1, 6)]);
        let of = |channel, record| results.reasons_of(channel, record).count();
        assert_eq!((of(0, 3), of(0, 5), of(0, 7)), (1, 1, 0));
        assert_eq!((of(1, 3), of(1, 5), of(1, 7)), (0, 0, 1));
        assert_eq!(run.channels[1].frames[6].record, 7);
    }
}

#[test]
fn a_capture_without_results_has_its_slots_empty() {
    let c = Capture::new();
    let (_, results) = c.open("x-A.pcapng");
    let slots: Vec<_> = results.slots().iter().map(|(s, _)| *s).collect();
    assert_eq!(slots, Slot::ALL);
    assert!(!results.any());
    fs::remove_file(c.dir.path().join("x-A.pcapng")).unwrap();
    let (_, results) = c.open("x-B.pcapng");
    assert_eq!(results.slots(), [(Slot::B, None)]);
    let pcap = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/data/tx_100.pcap");
    assert_eq!(find(&open(&pcap).unwrap()).slots(), []);
}

#[test]
fn the_analyzer_gets_the_files_that_are_open() {
    let c = Capture::new();
    let file = |name: &str| c.dir.path().join(name).into_os_string();
    let (run, results) = c.open("x-B.pcapng");
    assert_eq!(results.lacking(), Slot::ALL);
    let inputs = Inputs::of(&run).unwrap();
    let table = ("--table", file("x.table.bin"));
    let of_b = [
        table.clone(),
        ("--capture", file("x-B.pcapng")),
        ("--net", "B".into()),
    ];
    let of_both = [
        table,
        ("--capture-a", file("x-A.pcapng")),
        ("--capture-b", file("x-B.pcapng")),
    ];
    assert_eq!(inputs.options(Slot::B).unwrap(), of_b);
    assert_eq!(inputs.options(Slot::Ab).unwrap(), of_both);

    let text = one(&sum(&c.table), &sum(&c.a), "A", PASSED);
    c.put("x-A.result.txt", text.as_bytes());
    let (_, results) = c.open("x-A.pcapng");
    assert_eq!(results.lacking(), [Slot::B, Slot::Ab]);

    fs::remove_file(c.dir.path().join("x-A.pcapng")).unwrap();
    fs::remove_file(c.dir.path().join("x.table.bin")).unwrap();
    let inputs = Inputs::of(&open(&c.dir.path().join("x-B.pcapng")).unwrap()).unwrap();
    assert!(!inputs.has_table() && inputs.slots() == [Slot::B]);
    assert_eq!(inputs.options(Slot::B), None);
}

#[test]
fn a_result_of_other_files_is_not_shown() {
    let c = Capture::new();
    let (t, a, b) = (sum(&c.table), sum(&c.a), sum(&c.b));
    let other = sum(b"another file");
    let differ = |slot, name: &str, text: String| {
        c.put(name, text.as_bytes());
        match c.outcome(slot) {
            Some(Outcome::OtherFiles { differ, unread }) => (differ, unread),
            found => panic!("{found:?}"),
        }
    };
    let of_a = |table: &str, capture: &str| one(table, capture, "A", PASSED);
    let name = "x-A.result.txt";
    let found = differ(Slot::A, name, of_a(&other, &a));
    assert_eq!(found, (vec![Role::Table], vec![]));
    let found = differ(Slot::A, name, of_a(&t, &b));
    assert_eq!(found, (vec![Role::Capture], vec![]));
    let found = differ(Slot::A, name, of_a(&other, &b));
    assert_eq!(found, (vec![Role::Table, Role::Capture], vec![]));
    let found = differ(Slot::A, name, of_a(&t, "none"));
    assert_eq!(found, (vec![], vec![Role::Capture]));
    let found = differ(Slot::Ab, "x-AB.result.txt", both(&t, &b, &a));
    assert_eq!(found, (vec![Role::CaptureA, Role::CaptureB], vec![]));
    fs::remove_file(c.dir.path().join("x.table.bin")).unwrap();
    let found = differ(Slot::A, name, of_a(&t, &a));
    assert_eq!(found, (vec![Role::Table], vec![]));
}

#[test]
fn a_result_of_another_run_is_not_shown() {
    let c = Capture::new();
    let (t, a, b) = (sum(&c.table), sum(&c.a), sum(&c.b));
    let of_a = one(&t, &a, "A", PASSED);
    let of_b = one(&t, &b, "B", PASSED);
    let of_both = both(&t, &a, &b);
    for (name, slot, text, of) in [
        ("x-A.result.txt", Slot::A, &of_b, Slot::B),
        ("x-A.result.txt", Slot::A, &of_both, Slot::Ab),
        (
            "x-A.result.txt",
            Slot::A,
            &one(&t, &a, "B", PASSED),
            Slot::B,
        ),
        ("x-B.result.txt", Slot::B, &of_a, Slot::A),
        ("x-B.result.txt", Slot::B, &of_both, Slot::Ab),
        ("x-AB.result.txt", Slot::Ab, &of_a, Slot::A),
        ("x-AB.result.txt", Slot::Ab, &of_b, Slot::B),
    ] {
        c.put(name, text.as_bytes());
        assert_eq!(c.outcome(slot), Some(Outcome::AnotherRun(of)), "{name}");
    }
}

#[test]
fn a_file_of_a_higher_form_needs_its_network() {
    let c = Capture::new();
    let (t, a, b) = (sum(&c.table), sum(&c.a), sum(&c.b));
    let higher = |text: &str| {
        let text = text.replacen("result/1", "result/2", 1);
        text.replacen("placement", "arrangement", 1)
    };
    let name = "x-A.result.txt";
    c.put(name, higher(&one(&t, &a, "A", FAILED)).as_bytes());
    let found = c.outcome(Slot::A);
    assert!(matches!(&found, Some(Outcome::Shown(b)) if b.reasons().is_none()));
    assert!(is_shown(found, &Verdict::Fail));
    c.put(name, higher(&one(&t, &a, "B", FAILED)).as_bytes());
    assert_eq!(c.outcome(Slot::A), Some(Outcome::AnotherRun(Slot::B)));
    let without = one(&t, &a, "A", FAILED).replacen("option net=A\n", "", 1);
    c.put(name, higher(&without).as_bytes());
    assert_eq!(c.outcome(Slot::A), Some(Outcome::Newer(2)));
    c.put("x-AB.result.txt", higher(&both(&t, &a, &b)).as_bytes());
    assert!(is_shown(c.outcome(Slot::Ab), &Verdict::Fail));
}

#[test]
fn a_file_that_is_no_whole_result_says_why() {
    let c = Capture::new();
    let good = one(&sum(&c.table), &sum(&c.a), "A", PASSED);
    let name = "x-A.result.txt";
    let found = |text: &str| {
        c.put(name, text.as_bytes());
        c.outcome(Slot::A)
    };
    assert_eq!(found(&good[..good.len() - 1]), Some(Outcome::Cut));
    assert_eq!(found(""), Some(Outcome::NotAResult));
    let wrong = good.replacen("tool ", "tools ", 1);
    assert_eq!(found(&wrong), Some(Outcome::Damaged(4)));
    fs::remove_file(c.dir.path().join(name)).unwrap();
    fs::create_dir(c.dir.path().join(name)).unwrap();
    let unreadable = c.outcome(Slot::A);
    assert!(matches!(unreadable, Some(Outcome::Unreadable(_))));
}

#[test]
fn a_pipe_under_the_name_does_not_block() {
    let c = Capture::new();
    let pipe = c.dir.path().join("x-A.result.txt");
    let made = std::process::Command::new("mkfifo").arg(&pipe).status();
    assert!(made.unwrap().success());
    let (tell, told) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tell.send(c.outcome(Slot::A));
    });
    let found = told.recv_timeout(Duration::from_secs(60)).unwrap();
    assert!(matches!(found, Some(Outcome::Unreadable(_))));
}

#[test]
fn a_table_that_cannot_be_decoded_is_there_all_the_same() {
    let mut c = Capture::new();
    c.table = b"no table".to_vec();
    c.put("x.table.bin", &c.table);
    let lines = "reason input-error FILE-001 TOR-TXCAP-011 file table\nERROR table\n";
    let text = one(&sum(&c.table), &sum(&c.a), "A", lines);
    c.put("x-A.result.txt", text.as_bytes());
    let (run, results) = c.open("x-A.pcapng");
    assert!(run.table.is_none());
    assert_eq!(results.shown().count(), 1);
}

#[test]
fn a_result_goes_by_the_name_of_the_recording_not_by_its_frames() {
    let mut c = Capture::new();
    // the cables were swapped
    std::mem::swap(&mut c.a, &mut c.b);
    c.put("x-A.pcapng", &c.a);
    c.put("x-B.pcapng", &c.b);
    let (t, a, b) = (sum(&c.table), sum(&c.a), sum(&c.b));
    c.put("x-A.result.txt", one(&t, &a, "A", FAILED).as_bytes());
    c.put("x-AB.result.txt", both(&t, &a, &b).as_bytes());
    let (run, results) = c.open("x-A.pcapng");
    let marked = results.frames().map(|(c, i, _)| (run.channels[c].net, i));
    let marked: Vec<_> = marked.collect();
    let want = [(Net::A, 2), (Net::A, 4), (Net::B, 6)];
    assert_eq!(marked, want.map(|(net, i)| (Some(net), i)));
    assert_eq!(run.channels[0].frames[2].net, Some(Net::B));
}

#[test]
fn a_recording_named_otherwise_takes_the_network_of_its_frames() {
    let c = Capture::new();
    c.put("run.pcapng", &c.b);
    c.put("run.table.bin", &c.table);
    let text = one(&sum(&c.table), &sum(&c.b), "B", PASSED);
    c.put("run-B.result.txt", text.as_bytes());
    let (_, results) = c.open("run.pcapng");
    let slots: Vec<_> = results.shown().map(|(s, _)| s).collect();
    assert_eq!((results.slots().len(), slots), (1, vec![Slot::B]));
}

#[test]
fn a_damaged_recording_is_summed_whole() {
    let mut c = Capture::new();
    // no block after its half, and more of that than is read at once
    let whole = c.a.len();
    c.a.truncate(whole / 2);
    c.a.extend(vec![0xff; 200_000]);
    fs::remove_file(c.dir.path().join("x-A.pcapng")).unwrap();
    c.put("x-A.pcapng.failed", &c.a);
    let (t, a) = (sum(&c.table), sum(&c.a));
    c.put("x-A.result.txt", one(&t, &a, "A", PASSED).as_bytes());
    let (run, results) = c.open("x-A.pcapng.failed");
    assert!(run.channels[0].frames.len() < 40);
    let shown: Vec<_> = results.shown().map(|(s, _)| s).collect();
    assert_eq!(shown, [Slot::A]);
    // a whole recording that comes later is not the one that is open
    c.put("x-A.pcapng", &recording(&frames(Net::A)));
    assert_eq!(find(&run).shown().count(), 1);
}

#[test]
fn a_record_that_was_not_read_has_no_frame() {
    let mut c = Capture::new();
    c.a.truncate(c.a.len() / 2);
    c.put("x-A.pcapng", &c.a);
    let lines = "placement fits=no\n\
                 reason failure IPV4-005 TOR-TXCAP-033 frame 39 found=64 expected=1\nFAIL\n";
    c.put(
        "x-A.result.txt",
        one(&sum(&c.table), &sum(&c.a), "A", lines).as_bytes(),
    );
    let (_, results) = c.open("x-A.pcapng");
    assert_eq!(results.shown().count(), 1);
    assert_eq!(results.frames().count(), 0);
}

#[test]
fn another_programs_file_is_no_recording_of_the_capture() {
    let c = Capture::new();
    c.put("x-B.pcapng", b"another file");
    let (t, a, b) = (sum(&c.table), sum(&c.a), sum(b"another file"));
    c.put("x-AB.result.txt", both(&t, &a, &b).as_bytes());
    let (_, results) = c.open("x-A.pcapng");
    assert_eq!(results.slots(), [(Slot::A, None)]);
}

#[test]
fn a_record_names_its_frame_whatever_its_stamp() {
    let c = Capture::new();
    let mut frames = frames(Net::A);
    // the 3rd frame has the stamp of the 1st and the other way round, the 5th one that is left out
    let (first, third) = (frames[0].0, frames[2].0);
    frames[0].0 = third;
    frames[2].0 = first;
    frames[4].0 = u64::try_from(i64::MAX).unwrap();
    let file = recording(&frames);
    c.put("x-A.pcapng", &file);
    let reason =
        |n: u32| format!("reason failure IPV4-005 TOR-TXCAP-033 frame {n} found=2 expected=1\n");
    let lines: String = (1..=6).map(reason).collect();
    let lines = format!("placement fits=no\n{lines}FAIL\n");
    let text = one(&sum(&c.table), &sum(&file), "A", &lines);
    c.put("x-A.result.txt", text.as_bytes());
    let (run, results) = c.open("x-A.pcapng");
    let channel = &run.channels[0];
    let bytes = |i: u32| &channel.data[channel.frames[i as usize].bytes.clone()];
    let found: Vec<&[u8]> = results.frames().map(|(_, i, _)| bytes(i)).collect();
    let expected: Vec<&[u8]> = [0, 1, 2, 3, 5].iter().map(|&i| &frames[i].1[..]).collect();
    assert_eq!(found, expected);
}

/// Place of the low byte of the table's format version.
const FORMAT_VERSION: usize = 5;
/// Place of the networks byte of the first VL record of the table, and the bytes of a record.
const NETWORKS: usize = 72;
const VL_LEN: usize = 16;

/// A capture whose table has the first of its three VLs on A alone, the others on both networks.
fn one_vl_on_a() -> Capture {
    let mut c = Capture::new();
    for (vl, networks) in [1, 3, 3].into_iter().enumerate() {
        c.table[NETWORKS + vl * VL_LEN] = networks;
    }
    c.put("x.table.bin", &c.table);
    c
}

/// Period, entry and delay of each frame of a recording of [`Capture`], by its record; `None` for a VL
/// that is not on `net`. The sample has a frame at every entry, the first one without a delay.
fn places(c: &Capture, net: Net) -> Vec<Option<(u32, u16, i64)>> {
    let run = open(&c.dir.path().join("x-A.pcapng")).unwrap();
    let table = run.table.as_ref().unwrap();
    let entries: Vec<_> = table.tx_entries().collect();
    let at = |e: usize| i64::from(entries[e].1.time_us) * 1_000;
    let place = |(i, f): (usize, &scope_core::frame::Frame)| {
        let (period, e) = (i / entries.len(), i % entries.len());
        let (entry, sent) = entries[e];
        let vl = &table.vls[usize::from(sent.vl)];
        assert_eq!(vl.vl_id, f.vl, "frame {i}");
        let period = u32::try_from(period).unwrap();
        let due = i64::from(period) * PERIOD_NS + at(e) - at(0);
        let there = vl.transmits_on(net.bit());
        there.then(|| (period, u16::try_from(entry).unwrap(), f.t_ns - due))
    };
    run.channels[0]
        .frames
        .iter()
        .enumerate()
        .map(place)
        .collect()
}

/// The detail lines of a result with `places`, by record, and `reasons`.
fn told(places: &[Option<(u32, u16, i64)>], reasons: &str) -> String {
    let mut lines = String::new();
    let mut n = 0;
    for (record, place) in (1..).zip(places) {
        n += 1;
        if let Some((period, entry, delay)) = place {
            writeln!(lines, "frame {record} {period} {entry} {delay}").unwrap();
        } else {
            writeln!(lines, "stray {record}").unwrap();
        }
    }
    let last = if reasons.is_empty() { "PASS" } else { "FAIL" };
    let fits = if reasons.is_empty() { "yes" } else { "no" };
    format!(
        "placement fits={fits}\npart frames={n} openings=1\n\
         section frames={n} rate_ppb=0.00 spread_ns=0\n{lines}{reasons}{last}\n"
    )
}

/// `c` as the window opens it.
fn facts(c: &Capture) -> (Run, Results) {
    let run = scope_file::open(&c.dir.path().join("x-A.pcapng")).unwrap();
    let results = find(&run);
    (run, results)
}

/// The entries without a frame in the layer of `channel`: period, entry, whether a fault.
fn empty(run: &Run, results: &Results, channel: usize) -> Vec<(u32, u32, bool)> {
    let layer = results.layer(channel).expect("a layer");
    let rows = 0..run.channels[channel].vls.len();
    let dues = rows.flat_map(|row| layer.row(row));
    let empty = dues.filter(|due| due.frame.is_none());
    empty
        .map(|due| (due.period, due.entry, due.fault))
        .collect()
}

#[test]
fn places_and_pairs_come_and_go_with_their_results() {
    let c = one_vl_on_a();
    let (t, a, b) = (sum(&c.table), sum(&c.a), sum(&c.b));
    let places = places(&c, Net::A);
    let of_a = one(&t, &a, "A", &told(&places, ""));
    let of_b = "placement fits=no\nunplaced 2\nunplaced 5\n\
                reason not-judged TIME-018 TOR-TXCAP-150 frame 5\n\
                reason failure IPV4-005 TOR-TXCAP-033 frame 7 found=64 expected=1\nFAIL\n";
    let of_b = one(&t, &b, "B", of_b);
    let pairs = format!("pair 3 4 -120 {}\npair 5 5 {} 80\n", i64::MAX, i64::MIN);
    let of_both = both(&t, &a, &b).replacen("reason failure", &format!("{pairs}reason failure"), 1);
    let (run, mut results) = facts(&c);
    assert!(results.layer(0).is_none() && results.skew(0, 2).is_none());

    let inputs = Inputs::of(&run).unwrap();
    for (slot, text) in [(Slot::A, &of_a), (Slot::B, &of_b), (Slot::Ab, &of_both)] {
        results.set(&run, slot, Some(inputs.bind(slot, text.as_bytes())));
    }
    assert_eq!(results.shown().count(), 3);
    let layer = results.layer(0).unwrap();
    for (frame, place) in (0..).zip(&places) {
        let (due, delay) = layer.place(frame).unwrap();
        let (period, entry, late) = place.unwrap();
        assert_eq!((due.period, due.entry, delay), (period, entry.into(), late));
        assert_eq!(due.t_ns, run.channels[0].frames[frame as usize].t_ns - late);
        let (row, index) = results.entry(0, due.period, due.entry).unwrap();
        assert_eq!(layer.row(row)[index], *due);
    }
    assert_eq!(empty(&run, &results, 0), []);
    assert!(results.layer(1).is_none());
    let unplaced = |c| (0..40).filter(|&f| results.is_unplaced(c, f)).collect();
    let unplaced: [Vec<u32>; 2] = [unplaced(0), unplaced(1)];
    assert_eq!(unplaced, [vec![], vec![1, 4]]);
    // the 3rd frame of A is the 4th of B
    let first = Some((-120, i64::MAX));
    assert_eq!((results.skew(0, 2), results.skew(1, 3)), (first, first));
    assert_eq!(results.skew(1, 4), Some((i64::MIN, 80)));
    assert_eq!((results.skew(0, 3), results.skew(1, 2)), (None, None));

    results.set(&run, Slot::Ab, None);
    assert_eq!(results.skew(0, 2), None);
    assert!(results.layer(0).is_some() && results.is_unplaced(1, 1));
    results.set(&run, Slot::A, Some(Outcome::Cut));
    results.set(&run, Slot::B, None);
    assert!(results.layer(0).is_none() && !results.is_unplaced(1, 1));
    assert_eq!(results.frames().count(), 0);
}

#[test]
fn a_reason_at_an_entry_marks_what_lies_on_it() {
    let c = one_vl_on_a();
    let mut places = places(&c, Net::A);
    // the 21st frame lies on the entry of the 20th, its own one is empty
    let (one_before, own) = (places[19].unwrap(), places[20].unwrap());
    let run = scope_file::open(&c.dir.path().join("x-A.pcapng")).unwrap();
    let frames = &run.channels[0].frames;
    let delay = frames[20].t_ns - frames[19].t_ns + one_before.2;
    places[20] = Some((one_before.0, one_before.1, delay));
    // the 10th frame came late
    let late = "reason failure TIME-015 TOR-TXCAP-151 frame 10 vl=0x0011 distance=9\n";
    let at = |code, (period, entry, _): (u32, u16, i64), count| {
        let place = format!("TOR-TXCAP-149 entry 1 {period} {entry}");
        format!("reason failure {code} {place} count={count} vl=0x0011 at=1.000000000\n")
    };
    let two = at("TIME-017", one_before, 2);
    let reasons = format!("{late}{two}{}", at("TIME-016", own, 1));
    let text = one(&sum(&c.table), &sum(&c.a), "A", &told(&places, &reasons));
    c.put("x-A.result.txt", text.as_bytes());

    let (run, results) = facts(&c);
    assert_eq!(empty(&run, &results, 0), [(own.0, own.1.into(), true)]);
    let (_, bound) = results.shown().next().unwrap();
    let list = bound.reasons().unwrap();
    assert_eq!(list.list().len(), 3, "a reason stands once in the list");
    let marked: Vec<_> = results
        .frames()
        .map(|(c, f, r)| (c, f, list.code(r)))
        .collect();
    let expected = [(0, 9, "TIME-015"), (0, 19, "TIME-017"), (0, 20, "TIME-017")];
    assert_eq!(marked, expected);
    let of = |channel, record| -> Vec<&str> {
        let reasons = results.reasons_of(channel, record);
        reasons.map(|(.., r)| list.code(r)).collect()
    };
    assert_eq!((of(0, 20), of(0, 21)), (vec!["TIME-017"], vec!["TIME-017"]));
    assert_eq!((of(0, 10), of(0, 22)), (vec!["TIME-015"], vec![]));
    assert_eq!(of(1, 20), Vec::<&str>::new());
}

#[test]
fn what_is_said_at_an_entry_holds_for_the_frames_in_range_alone() {
    let c = one_vl_on_a();
    let mut places = places(&c, Net::A);
    // the 21st and the 22nd frame lie on the entry of the 20th too, the last of them came late
    let there = places[19].unwrap();
    let run = scope_file::open(&c.dir.path().join("x-A.pcapng")).unwrap();
    let frames = &run.channels[0].frames;
    for i in [20, 21] {
        let delay = frames[i].t_ns - frames[19].t_ns + there.2;
        places[i] = Some((there.0, there.1, delay));
    }
    let reasons = format!(
        "reason failure TIME-015 TOR-TXCAP-151 frame 22 vl=0x0011 distance=9\n\
         reason failure TIME-017 TOR-TXCAP-149 entry 1 {} {} count=2 vl=0x0011 at=1.000000000\n",
        there.0, there.1
    );
    let text = one(&sum(&c.table), &sum(&c.a), "A", &told(&places, &reasons));
    c.put("x-A.result.txt", text.as_bytes());
    let (_, results) = facts(&c);
    let (_, bound) = results.shown().next().unwrap();
    let list = bound.reasons().unwrap();
    let marked = results.frames().map(|(_, f, r)| (f, list.code(r)));
    let expected = [(21, "TIME-015"), (19, "TIME-017"), (20, "TIME-017")];
    assert_eq!(marked.collect::<Vec<_>>(), expected);
    let of = |record| -> Vec<&str> {
        let reasons = results.reasons_of(0, record);
        reasons.map(|(.., r)| list.code(r)).collect()
    };
    assert_eq!([of(21), of(22)], [["TIME-017"], ["TIME-015"]]);
}

#[test]
fn many_reasons_at_an_entry_mark_its_frames_once() {
    let c = one_vl_on_a();
    let mut places = places(&c, Net::A);
    let there = places[19].unwrap();
    let run = scope_file::open(&c.dir.path().join("x-A.pcapng")).unwrap();
    let frames = &run.channels[0].frames;
    places[20] = Some((
        there.0,
        there.1,
        frames[20].t_ns - frames[19].t_ns + there.2,
    ));
    let at = format!("TOR-TXCAP-900 entry 1 {} {}", there.0, there.1);
    let mut reasons = format!("reason not-judged AAA-001 {at}\n");
    for n in 1..=100 {
        writeln!(reasons, "reason failure NEW-{n:03} {at}").unwrap();
    }
    let text = one(&sum(&c.table), &sum(&c.a), "A", &told(&places, &reasons));
    let text = text.replacen("reasons=1", "reasons=99", 1);
    c.put("x-A.result.txt", text.as_bytes());
    let (_, results) = facts(&c);
    let (_, bound) = results.shown().next().unwrap();
    let list = bound.reasons().unwrap();
    let marked = results.frames().map(|(_, f, r)| (f, list.code(r)));
    // the strongest, not the first
    let expected = [(19, "NEW-001"), (20, "NEW-001")];
    assert_eq!(marked.collect::<Vec<_>>(), expected);
    assert_eq!(results.reasons_of(0, 21).count(), 101);
}

#[test]
fn a_frame_out_of_range_ends_no_stretch_of_entries() {
    let c = one_vl_on_a();
    let mut places = places(&c, Net::A);
    // the last frame is said to have come before an entry a few periods later
    let (period, entry, _) = places[39].unwrap();
    places[39] = Some((period + 3, entry, -9));
    let early = "reason failure TIME-014 TOR-TXCAP-151 frame 40 vl=0x0011 distance=9\n";
    let text = one(&sum(&c.table), &sum(&c.a), "A", &told(&places, early));
    c.put("x-A.result.txt", text.as_bytes());
    let (run, results) = facts(&c);
    assert_eq!(empty(&run, &results, 0), []);
    let (due, delay) = results.layer(0).unwrap().place(39).unwrap();
    assert_eq!((due.period, delay), (period + 3, -9));
}

#[test]
fn lines_in_doubt_give_no_place_and_no_skew() {
    let c = one_vl_on_a();
    let (t, a, b) = (sum(&c.table), sum(&c.a), sum(&c.b));
    let places = places(&c, Net::A);
    let right = told(&places, FAILED_FRAME);
    let line = right.lines().find(|l| l.starts_with("frame 40 ")).unwrap();
    let layer = |text: &str| {
        c.put("x-A.result.txt", one(&t, &a, "A", text).as_bytes());
        let (_, results) = facts(&c);
        // the reasons hold all the same
        assert_eq!(results.reasons_of(0, 3).count(), 1);
        let shown = results.layer(0).is_some();
        // and it is said that the schedule is not shown
        let without: Vec<Slot> = results.without_schedule().collect();
        assert_eq!(without, if shown { vec![] } else { vec![Slot::A] });
        shown
    };
    assert!(layer(&right));
    assert!(!layer(&right.replace(line, &line.replacen("40", "39", 1))));
    assert!(!layer(&right.replace(line, &line.replacen("40", "41", 1))));
    let nowhere = line.rsplit_once(' ').unwrap().0;
    assert!(!layer(&right.replace(line, &format!("{nowhere} none"))));
    let skew = |pairs: &str| {
        let text =
            both(&t, &a, &b).replacen("reason failure", &format!("{pairs}reason failure"), 1);
        c.put("x-AB.result.txt", text.as_bytes());
        facts(&c).1.skew(0, 0)
    };
    assert_eq!(skew("pair 1 1 2 3\npair 2 2 2 3\n"), Some((2, 3)));
    assert_eq!(skew("pair 1 1 2 3\npair 2 1 2 3\n"), None);
    assert_eq!(skew("pair 1 1 2 3\npair 2 41 2 3\n"), None);
}

#[test]
fn a_table_with_an_entry_outside_the_period_has_no_schedule_and_that_is_said() {
    let mut c = one_vl_on_a();
    let lines = told(&places(&c, Net::A), FAILED_FRAME);
    let table = facts(&c).0.table.unwrap();
    // the last one that sends; the entries end the table
    let (last, _) = table.tx_entries().last().unwrap();
    let at = c.table.len() - 8 * (table.entries.len() - last);
    for (time_us, shown) in [(127_999_u32, true), (128_000, false), (u32::MAX, false)] {
        c.table[at..at + 4].copy_from_slice(&time_us.to_be_bytes());
        c.put("x.table.bin", &c.table);
        let text = one(&sum(&c.table), &sum(&c.a), "A", &lines);
        c.put("x-A.result.txt", text.as_bytes());
        let (run, results) = facts(&c);
        assert!(run.table.is_some());
        assert_eq!(results.layer(0).is_some(), shown, "{time_us}");
        assert_eq!(results.without_schedule().count(), usize::from(!shown));
        // the reasons hold all the same
        assert_eq!(results.reasons_of(0, 3).count(), 1);
    }
}

/// The analyzer refuses such a table now, so its older result cannot be made again.
#[test]
fn an_older_result_on_a_table_of_version_5_is_shown_whole() {
    let mut c = Capture::new();
    c.table[FORMAT_VERSION] = 5;
    c.put("x.table.bin", &c.table);
    let places = places(&c, Net::A);
    let lines = told(&places, FAILED_FRAME);
    let text = one(&sum(&c.table), &sum(&c.a), "A", &lines);
    let text = text.replacen("reasons=1", "reasons=2", 1);
    let text = text.replacen("tool 0.4.0", "tool 0.5.0", 1);
    c.put("x-A.result.txt", text.as_bytes());
    let (run, results) = facts(&c);
    assert_eq!(results.lacking(), [Slot::B, Slot::Ab]);
    assert!(is_shown(c.outcome(Slot::A), &Verdict::Fail));

    let layer = results.layer(0).expect("the schedule");
    for (frame, place) in (0..).zip(&places) {
        let (due, delay) = layer.place(frame).unwrap();
        let found = (due.period, due.entry, delay);
        assert_eq!(Some(found), place.map(|(p, e, d)| (p, e.into(), d)));
    }
    assert_eq!(empty(&run, &results, 0), []);

    let of_frame = results.reasons_of(0, 3).map(|(_, bound, reason)| {
        let code = bound.reasons().unwrap().code(reason);
        let known = Dictionary::embedded().code(code).unwrap();
        known.description.as_str()
    });
    let expected = ["time to live is not that of the table"];
    assert_eq!(of_frame.collect::<Vec<_>>(), expected);
}

#[test]
fn a_result_that_is_not_for_the_open_files_or_not_known_has_no_places() {
    let c = one_vl_on_a();
    let (t, a) = (sum(&c.table), sum(&c.a));
    let lines = told(&places(&c, Net::A), FAILED_FRAME);
    let right = one(&t, &a, "A", &lines);
    let marks = |text: &str| {
        c.put("x-A.result.txt", text.as_bytes());
        let (_, results) = facts(&c);
        assert_eq!(results.without_schedule().count(), 0);
        (results.layer(0).is_some(), results.frames().count())
    };
    assert_eq!(marks(&right), (true, 1));
    assert_eq!(
        marks(&right.replace(&t, &sum(b"another table"))),
        (false, 0)
    );
    assert_eq!(marks(&right.replace("result/1", "result/2")), (false, 0));
}

#[test]
fn swapped_recordings_keep_the_schedule_of_their_files() {
    let mut c = one_vl_on_a();
    let (of_a, of_b) = (places(&c, Net::A), places(&c, Net::B));
    assert!(of_b.contains(&None));
    std::mem::swap(&mut c.a, &mut c.b);
    c.put("x-A.pcapng", &c.a);
    c.put("x-B.pcapng", &c.b);
    let t = sum(&c.table);
    let text = one(&t, &sum(&c.a), "A", &told(&of_a, ""));
    c.put("x-A.result.txt", text.as_bytes());
    let text = one(&t, &sum(&c.b), "B", &told(&of_b, ""));
    c.put("x-B.result.txt", text.as_bytes());
    let (run, results) = facts(&c);
    assert_eq!(results.shown().count(), 2);
    for (channel, places) in [of_a, of_b].iter().enumerate() {
        assert_eq!(empty(&run, &results, channel), []);
        let layer = results.layer(channel).unwrap();
        for (frame, place) in (0..).zip(places) {
            let found = layer.place(frame).map(|(due, _)| (due.period, due.entry));
            assert_eq!(
                found,
                place.map(|(period, entry, _)| (period, entry.into()))
            );
        }
    }
}

/// A bound of the time a long result adds to the opening; run by hand, in a release build.
#[test]
#[ignore = "a file of 10^6 frames and as many reasons, for a release build"]
fn long_result() {
    const N: u32 = 1_000_000;
    let c = Capture::new();
    let mut lines = format!(
        "placement fits=yes\npart frames={N} openings=1\n\
         section frames={N} rate_ppb=0.00 spread_ns=0\n"
    );
    for n in 1..=N {
        writeln!(lines, "frame {n} {} {} 1870", n / 100, n % 100).unwrap();
    }
    for n in 1..=N {
        let reason = "reason failure IPV4-005 TOR-TXCAP-033 frame";
        writeln!(lines, "{reason} {n} found=64 expected=1").unwrap();
    }
    lines.push_str("FAIL\n");
    let text = one(&sum(&c.table), &sum(&c.a), "A", &lines);
    c.put("x-A.result.txt", text.as_bytes());
    let run = open(&c.dir.path().join("x-A.pcapng")).unwrap();
    let started = Instant::now();
    let results = find(&run);
    let took = started.elapsed();
    let (_, bound) = results.shown().next().unwrap();
    assert_eq!(bound.reasons().unwrap().list().len(), N as usize);
    println!("{} MB in {took:?}", text.len() / 1_000_000);
    assert!(took < Duration::from_secs(3), "{took:?}");
}
