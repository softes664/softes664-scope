// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Runs of the comparison: its identification, the order of its input errors, which file a cause
//! names, the files of the wrong networks, one file given twice, and the whole output of a right
//! pair.

use super::*;
use crate::agent_capture::{BOOT, Statistics};
use crate::cli::Net;
use crate::compare::tests::kit::{Pair, Recording, frame, reword};

/// The options of a comparison.
const AB: [&str; 6] = [
    "--table",
    "t.bin",
    "--capture-a",
    "a.pcapng",
    "--capture-b",
    "b.pcapng",
];

/// Its identification, as printed.
const AB_IDENT: [&str; 3] = [
    "input table t.bin",
    "input capture-a a.pcapng",
    "input capture-b b.pcapng",
];

/// The files of a comparison before they are written, and what its command line has beside
/// [`AB`].
#[derive(Clone)]
struct Files {
    beside: &'static [&'static str],
    table: Vec<u8>,
    a: AgentCapture,
    b: AgentCapture,
    gone: Vec<&'static str>,
}

/// The run on the files of a right recording.
pub(super) fn right_pair() -> Setup {
    Files::right().setup()
}

/// The run on the files of `pair`, those of B with another boot of the host when `boots` is 2.
pub(super) fn setup_of_pair(pair: &Pair, boots: u8) -> Setup {
    let mut files = Files::of(pair);
    if boots == 2 {
        boot_again(&mut files.b);
    }
    files.setup()
}

impl Files {
    /// Those of a right recording.
    fn right() -> Files {
        Files::of(&Pair::right(1))
    }

    /// Those of `pair`.
    fn of(pair: &Pair) -> Files {
        Files {
            beside: &[],
            table: testkit::encode(&pair.table),
            a: pair.a.capture(),
            b: pair.b.capture(),
            gone: Vec::new(),
        }
    }

    fn setup(&self) -> Setup {
        let files = [
            ("t.bin", self.table.clone()),
            ("a.pcapng", self.a.bytes()),
            ("b.pcapng", self.b.bytes()),
        ];
        let held = files.into_iter().filter(|(p, _)| !self.gone.contains(p));
        Setup {
            args: AB.map(str::to_owned).to_vec(),
            files: held.map(|(p, bytes)| (p.to_owned(), bytes)).collect(),
        }
        .push(self.beside)
    }

    /// The `ERROR` line of the run, its one line after the identification.
    fn error(&self) -> String {
        let (lines, status) = self.setup().run();
        assert_eq!(status, 2, "{lines:?}");
        // The option beside those of the comparison has a line too.
        let ident = 1 + AB_IDENT.len() + self.beside.len() / 2;
        assert_eq!(lines.len(), ident + 1, "{lines:?}");
        assert!(lines[ident].starts_with("ERROR "), "{lines:?}");
        lines[ident].clone()
    }
}

/// Makes a record of `capture` longer than its snap length, which the table allows.
fn cut_by_snaplen(capture: &mut AgentCapture) {
    capture.interface.snaplen = 1000;
    capture.packets[3].data.resize(1001, 0);
}

/// Gives the clock blocks of `capture` another boot of the host.
fn boot_again(capture: &mut AgentCapture) {
    for (_, clock) in &mut capture.clocks {
        reword(clock, BOOT, &BOOT.replace('0', "1"));
    }
}

/// Takes every frame out of `capture`.
fn empty(capture: &mut AgentCapture) {
    capture.packets.clear();
    for (at, _) in &mut capture.clocks {
        *at = 0;
    }
}

/// A fault: how it changes the files, the first word of its cause and another one.
type PairFault = (fn(&mut Files), &'static str, &'static str);

/// The faults of a comparison in the order the run refuses them.
const PAIR_FAULTS: [PairFault; 17] = [
    (|f| f.beside = &["--net", "A"], "option", "--net"),
    (|f| f.gone.push("t.bin"), "table", "unreadable"),
    (|f| f.gone.push("a.pcapng"), "capture-a", "unreadable"),
    (|f| f.gone.push("b.pcapng"), "capture-b", "unreadable"),
    // The reserved byte of the last schedule entry.
    (
        |f| edit_table(f, |b| *b.last_mut().unwrap() = 1),
        "table",
        "entry",
    ),
    // The vl_id of VL record 1 that of record 0.
    (
        |f| edit_table(f, |b| b.copy_within(VLS..VLS + 2, VLS + VL_LEN)),
        "table",
        "vl_id",
    ),
    (|f| f.a.section.magic = 0, "capture-a", "magic"),
    (|f| f.a.interface.snaplen = 1, "capture-a", "snaplen"),
    (|f| cut_by_snaplen(&mut f.a), "capture-a", "record"),
    (|f| f.b.section.magic = 0, "capture-b", "magic"),
    (|f| f.b.interface.snaplen = 1, "capture-b", "snaplen"),
    (|f| cut_by_snaplen(&mut f.b), "capture-b", "record"),
    (|f| f.a.clocks.clear(), "capture-a", "clock"),
    (|f| f.b.clocks.clear(), "capture-b", "clock"),
    (|f| boot_again(&mut f.b), "capture-a", "boots"),
    // Both VLs of both networks on network A only.
    (
        |f| {
            edit_table(f, |b| {
                b[VLS + 8] = 1;
                b[VLS + VL_LEN + 8] = 1;
            });
        },
        "table",
        "VL",
    ),
    (
        |f| {
            empty(&mut f.a);
            empty(&mut f.b);
        },
        "VL",
        "0x0011",
    ),
];

/// Changes the table of `files` by `edit` and writes its CRC-32 again.
fn edit_table(files: &mut Files, edit: impl FnOnce(&mut [u8])) {
    edit(&mut files.table);
    testkit::renew_crc(&mut files.table);
}

/// Verifies TOR-TXCAP-008, 011, 115, 118, 127: of two faults that follow one another in the order
/// of the run the former decides, and the cause names its file.
#[test]
fn tor_txcap_008_011_of_two_faults_of_a_comparison_the_first_decides() {
    let right = Files::right();
    let alone = |fault: &PairFault| {
        let mut files = right.clone();
        fault.0(&mut files);
        files.error()
    };
    for fault in &PAIR_FAULTS {
        let line = alone(fault);
        assert!(line.starts_with(&format!("ERROR {} ", fault.1)), "{line}");
        assert!(names(&line, fault.2), "{line}");
    }
    for faults in PAIR_FAULTS.windows(2) {
        let mut both = right.clone();
        // The later one first, so that the former finds the field both change as its own.
        faults[1].0(&mut both);
        faults[0].0(&mut both);
        assert_eq!(
            both.error(),
            alone(&faults[0]),
            "{} {}",
            faults[1].1,
            faults[1].2
        );
    }
}

/// Verifies TOR-TXCAP-011, 116, 128, 131: a wrong clock block of either capture is an input error
/// that names it.
#[test]
fn tor_txcap_011_a_wrong_clock_block_of_either_capture_is_an_input_error() {
    let wrong = |capture: &mut AgentCapture| {
        let clock = &mut capture.clocks[0].1;
        *clock = Statistics::clock(clock.stamp, 0, 10_001);
    };
    let (mut in_a, mut in_b) = (Files::right(), Files::right());
    wrong(&mut in_a.a);
    wrong(&mut in_b.b);
    assert!(in_a.error().starts_with("ERROR capture-a at byte "));
    assert!(in_b.error().starts_with("ERROR capture-b at byte "));
}

#[test]
fn tor_txcap_002_a_comparison_reads_its_three_files_once() {
    let (_, _, read) = Files::right().setup().run_reading();
    assert_eq!(read, ["t.bin", "a.pcapng", "b.pcapng"]);
}

/// Verifies TOR-TXCAP-006, 113, 115: the options and files of either kind of run in their order,
/// the values as given.
#[test]
fn tor_txcap_006_115_a_refused_comparison_has_its_whole_identification() {
    let setup = Files::right().setup();
    let setup = setup
        .front(&["--capture-b", "b\n", "--net", "C", "--capture", "gone"])
        .push(&["--net", "A", "--capture", "t.bin", "--capture-a", "x"]);
    let e = error_after(
        &setup,
        &[
            "option net=C",
            "option net=A",
            "input table t.bin",
            "input capture unreadable gone",
            "input capture t.bin",
            "input capture-a a.pcapng",
            "input capture-a unreadable x",
            r"input capture-b unreadable b\x0a",
            "input capture-b b.pcapng",
        ],
    );
    assert!(names(&e, "--capture-b") && !e.contains("missing"), "{e}");
    let e = error_after(
        &setup.without("--capture-a").without("--capture-a"),
        &[
            "option net=C",
            "option net=A",
            "input table t.bin",
            "input capture unreadable gone",
            "input capture t.bin",
            r"input capture-b unreadable b\x0a",
            "input capture-b b.pcapng",
        ],
    );
    assert!(names(&e, "--capture-a"), "{e}");
}

#[test]
fn tor_txcap_127_the_captures_of_the_wrong_networks_give_no_verdict() {
    let mut files = Files::right();
    std::mem::swap(&mut files.a, &mut files.b);
    let e = files.error();
    assert!(names(&e, "0x0011"), "{e}");
}

/// Verifies TOR-TXCAP-007, 121: one file given twice holds no frame of the other network.
#[test]
fn tor_txcap_121_the_capture_of_a_given_twice_fails_at_each_judged_frame() {
    let setup = Files::right().setup().with("--capture-b", "a.pcapng");
    let (lines, status) = setup.run();
    assert_eq!(status, 1, "{lines:?}");
    let ident = ["input table t.bin", AB_IDENT[1], "input capture-b a.pcapng"];
    assert_eq!(lines[1..4], ident);
    assert_eq!(lines.last().unwrap(), "FAIL");
    let fails = lines.iter().filter(|l| l.starts_with("FAIL TOR-TXCAP-"));
    let fails: Vec<_> = fails.collect();
    // 12 frames of a period are on both networks.
    assert_eq!(fails.len(), 12, "{lines:?}");
    assert!(
        fails
            .iter()
            .all(|l| l.starts_with("FAIL TOR-TXCAP-121 frame A ")),
        "{lines:?}"
    );
}

/// Verifies TOR-TXCAP-006, 007, 008, 126: the whole output of a right pair. Both captures cover the
/// 18 ms from the start of that of B to its end.
#[test]
fn tor_txcap_126_the_output_of_a_right_pair() {
    let vl = |net| [1, 0].map(|vl| frame(net, vl));
    let [first, second] = vl(Net::A);
    let mut a = Recording::exact(1_990_000_000, 2_010_000_000)
        .with(1_995_000_000, &first)
        .with(2_000_000_000, &second);
    let [first, second] = vl(Net::B);
    let b = Recording::exact(1_991_000_000, 2_009_000_000)
        .with(1_995_030_000, &first)
        .with(1_999_999_000, &second);
    a.timebase_ppb = 30_000;
    a.marks = vec![(0, 2)];
    let (lines, status) = Files::of(&Pair::of(a, b)).setup().run();
    let setup = |net, t| {
        format!(
            "value setup net={net} card=8086:150e mode=adapter stamp_acc_ns=0 timebase_ppb={t} \
             evidence=VP-TX/CAP-1/example agent=0.3.1 config_sha256=\
             cc2adcc1c90e4c19dacd06731cff26df7fc32a9bf66d556f6e4ef6125eb7988e"
        )
    };
    assert_eq!(
        lines,
        [
            &format!("tool {VERSION}"),
            AB_IDENT[0],
            AB_IDENT[1],
            AB_IDENT[2],
            &setup("A", 30_000),
            &setup("B", 20_000),
            "value file net=A skipped=0 frames=2 judged=2 readings=4 losses=2 damaged=0",
            "value file net=B skipped=0 frames=2 judged=2 readings=4 losses=0 damaged=0",
            "value common_ns=18000000",
            "value gap net=A before=start after=1 losses=2 length_ns=4000000 no_copy=0",
            "value copy vl_id=0x0011 pairs=1 skew_min_ns=-1000 skew_max_ns=-1000",
            "value copy vl_id=0x0012 pairs=1 skew_min_ns=30000 skew_max_ns=30000",
            "PASS",
        ]
    );
    assert_eq!(status, 0);
}

/// Verifies TOR-TXCAP-129: what a run on one capture finds in either file is no matter of the
/// comparison: a wrong checksum of the IPv4 header and a frame of the schedule left out, on both
/// networks alike.
#[test]
fn tor_txcap_129_a_fault_both_networks_share_is_not_judged() {
    let mut pair = Pair::right(3);
    let first = frame(Net::A, 0);
    for side in [&mut pair.a, &mut pair.b] {
        // The first frame is of VL record 0, the one left out the next of it.
        let of_vl = |(_, data): &(i64, Vec<u8>)| data[..6] == first[..6];
        assert!(of_vl(&side.frames[0]));
        side.frames[0].1[24] ^= 1;
        let next = side.frames.iter().skip(1).position(of_vl).unwrap();
        side.frames.remove(next + 1);
    }
    let setup = Files::of(&pair).setup();
    let (lines, status) = setup.run();
    assert_eq!((lines.last().unwrap().as_str(), status), ("PASS", 0));
    for (net, path) in [("A", "a.pcapng"), ("B", "b.pcapng")] {
        let mut alone = setup.clone();
        alone.args = ["--table", "t.bin", "--capture", path, "--net", net]
            .map(str::to_owned)
            .to_vec();
        let (lines, status) = alone.run();
        assert_eq!(status, 1, "{lines:?}");
        for uid in ["033", "040"] {
            let start = format!("FAIL TOR-TXCAP-{uid} frame ");
            assert!(lines.iter().any(|l| l.starts_with(&start)), "{lines:?}");
        }
    }
}
