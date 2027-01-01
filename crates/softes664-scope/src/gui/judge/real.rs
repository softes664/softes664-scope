// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! What the viewer makes of the files that the analyzer itself writes.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use scope_core::judgement::{Kind, Verdict};
use scope_core::layer::Due;
use scope_core::model::{Net, Run, idx32};
use scope_file::results::{self, Results, Slot};
use scope_file::scenario::{Fault, Nets};

use super::states::{Capture, Files};
use crate::gui::timeline::{Look, TimelineIndex};
use crate::gui::{details, reasons};

/// The program that is run.
const PROGRAM: &str = "SCOPE_REAL_ANALYZER";
/// The longest that one run may take.
const LIMIT: Duration = Duration::from_secs(60);
/// The largest jitter that a table can allow, ns.
const JITTER_MOST_NS: i64 = 500_000;
/// The VL and the number of the frame that is changed or left out.
const FRAME: (u16, u32) = (17, 5);
/// The place of the time to live.
const TTL: usize = 22;

/// The analyzer that [`PROGRAM`] names.
fn program() -> PathBuf {
    let program = std::env::var_os(PROGRAM).map(PathBuf::from);
    let program = program.unwrap_or_else(|| panic!("{PROGRAM} names no analyzer"));
    fs::canonicalize(&program).unwrap_or_else(|e| panic!("{PROGRAM}: {e}"))
}

/// Runs the analyzer with `args` and `--result` for the file of the capture that ends in `suffix`.
fn judge(program: &Path, files: &Files, args: &[(&str, &str)], suffix: &str) {
    let mut command = Command::new(program);
    for (option, of) in args {
        // a network is given as it is, a file by the end of its name
        let is_file = of.contains('.');
        let value = if is_file { files.path(of) } else { of.into() };
        command.arg(option).arg(value);
    }
    command.arg("--result").arg(files.path(suffix));
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap_or_else(|e| panic!("{}: {e}", program.display()));
    let end = Instant::now() + LIMIT;
    while child.try_wait().expect("its state").is_none() {
        if Instant::now() > end {
            child.kill().expect("killed");
            child.wait().expect("its end");
            panic!("{suffix}: not done after {LIMIT:?}");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Writes `capture`, has its recordings judged, those of both compared when `both`, and opens it.
fn judged(program: &Path, capture: &Capture, both: bool) -> (Run, Results, tempfile::TempDir) {
    let dir = tempfile::tempdir().expect("a folder");
    let files = capture.write(dir.path());
    let table = ("--table", ".table.bin");
    let one = |net, recording, result| {
        let args = [table, ("--capture", recording), ("--net", net)];
        judge(program, &files, &args, result);
    };
    one("A", "-A.pcapng", "-A.result.txt");
    if both {
        one("B", "-B.pcapng", "-B.result.txt");
        let args = [
            table,
            ("--capture-a", "-A.pcapng"),
            ("--capture-b", "-B.pcapng"),
        ];
        judge(program, &files, &args, "-AB.result.txt");
    }
    let run = scope_file::open(&files.path("-A.pcapng")).expect("the capture");
    let results = results::find(&run);
    (run, results, dir)
}

/// The verdicts that are shown, and the codes of the reasons.
fn found(results: &Results) -> Vec<(Slot, Verdict, Vec<String>)> {
    let shown = results.shown().map(|(slot, bound)| {
        let reasons = bound.reasons().expect("a form that is read");
        let codes = reasons.list().iter().map(|r| reasons.code(r).to_owned());
        (slot, bound.judgement.verdict.clone(), codes.collect())
    });
    shown.collect()
}

/// Checks that `results` lay the schedule over each channel of `run`: every frame on an entry, with a delay
/// that is no fault, and no entry without a frame.
pub fn every_entry_has_its_frame(run: &Run, results: &Results) {
    for (c, channel) in run.channels.iter().enumerate() {
        let layer = results.layer(c).expect("the schedule");
        assert_eq!(empty(run, results, c), []);
        for i in 0..idx32(channel.frames.len()) {
            let (_, late_ns) = layer.place(i).expect("an entry");
            assert!(
                (0..=JITTER_MOST_NS).contains(&late_ns),
                "frame {i}: {late_ns} ns"
            );
        }
    }
}

/// The entries without a frame in channel `c`.
fn empty(run: &Run, results: &Results, c: usize) -> Vec<Due> {
    let layer = results.layer(c).expect("the schedule");
    let rows = (0..run.channels[c].vls.len()).flat_map(|row| layer.row(row));
    rows.filter(|due| due.frame.is_none()).copied().collect()
}

/// The one verdict of a run on network A that cannot come to PASS or FAIL, with the kind of its reasons; it
/// lays no schedule over the frames.
fn without_verdict(program: &Path, capture: &Capture) -> Kind {
    let (run, results, _dir) = judged(program, capture, false);
    let mut channels = 0..run.channels.len();
    assert!(channels.all(|c| results.layer(c).is_none()), "no places");
    let found = found(&results);
    assert!(
        matches!(&found[..], [(Slot::A, Verdict::Error(_), codes)] if !codes.is_empty()),
        "{found:?}"
    );
    let (_, bound) = results.shown().next().expect("one");
    let kinds = bound.reasons().expect("its reasons").list();
    assert!(kinds.iter().all(|r| r.kind == kinds[0].kind));
    kinds[0].kind
}

#[test]
#[ignore = "runs the analyzer that SCOPE_REAL_ANALYZER names; run by tools/verify.sh"]
fn the_files_of_the_analyzer() {
    let program = program();
    let program = program.as_path();

    let right = Capture::new(4, vec![]);
    let (run, results, _dir) = judged(program, &right, true);
    let passed = |slot| (slot, Verdict::Pass, vec![]);
    assert_eq!(
        found(&results),
        [Slot::A, Slot::B, Slot::Ab].map(passed),
        "a right capture"
    );
    every_entry_has_its_frame(&run, &results);

    another_time_to_live(program);

    // whatever is said of a frame that is missing, the file is read and belongs to the capture
    let mut fewer = Capture::new(4, vec![]);
    let at = fewer.index(Net::A, FRAME.0, FRAME.1);
    fewer.frames[Net::A as usize].remove(at);
    let (_, results, _dir) = judged(program, &fewer, true);
    let slots: Vec<Slot> = results.shown().map(|(slot, _)| slot).collect();
    assert_eq!(slots, [Slot::A, Slot::B, Slot::Ab], "a frame left out");

    let mut short = Capture::new(1, vec![]);
    for frames in &mut short.frames {
        frames.truncate(frames.len() / 2);
    }
    let kind = without_verdict(program, &short);
    assert_eq!(kind, Kind::NotJudged, "half a period");

    let mut table = Capture::new(4, vec![]);
    let last = table.table.len() - 1;
    table.table[last] ^= 1;
    let kind = without_verdict(program, &table);
    assert_eq!(kind, Kind::InputError, "a table with a wrong sum");

    cut_recording(program, &short);
}

/// Periods of the captures whose frames are placed though one is wrong, and the wrong frame of each: far from
/// both ends, where a place can be told.
const LONG: u32 = 5;
const LEFT_OUT: (u16, u32) = (17, 40);
const LATE: (u16, u32) = (18, 20);
/// How late [`LATE`] is, ns: less than the 16 ms between two frames of its VL.
const LATE_NS: i64 = 12_000_000;
/// How far a time in the schedule may lie from that of the frame planned there, ns.
const NEAR_NS: u64 = 1_000;

#[test]
#[ignore = "runs the analyzer that SCOPE_REAL_ANALYZER names; run by tools/verify.sh"]
fn the_files_of_the_analyzer_tell_a_placement() {
    let program = program();
    let of_a = |run: &Run| {
        let c = run.channels.iter().position(|c| c.net == Some(Net::A));
        c.expect("network A")
    };

    // a frame left out: one entry without a frame, a fault, at the time of that frame
    let (vl, nth) = LEFT_OUT;
    let whole = Capture::new(LONG, vec![]);
    let of_whole = &whole.frames[Net::A as usize];
    let after_first = of_whole[whole.index(Net::A, vl, nth)].t_ns - of_whole[0].t_ns;
    let gone = Fault::Drop {
        net: Nets::A,
        vl,
        nth,
        count: 1,
    };
    let (run, results, _dir) = judged(&program, &Capture::new(LONG, vec![gone]), false);
    let c = of_a(&run);
    let missed = empty(&run, &results, c);
    let [due] = missed[..] else {
        panic!("{missed:?}");
    };
    let t_ns = run.channels[c].frames[0].t_ns + after_first;
    assert!(due.fault && due.t_ns.abs_diff(t_ns) <= NEAR_NS, "{due:?}");
    let row = results.entry(c, due.period, due.entry).expect("its row").0;
    assert_eq!(run.channels[c].vls[row].vl_id, vl);

    // a late frame: red, on its own entry, and nothing is missed
    let (vl, nth) = LATE;
    let late = Fault::Shift {
        net: Nets::A,
        vl,
        nth,
        ns: LATE_NS,
    };
    let capture = Capture::new(LONG, vec![late]);
    let at = capture.index(Net::A, vl, nth);
    let (run, results, _dir) = judged(&program, &capture, false);
    let c = of_a(&run);
    assert_eq!(empty(&run, &results, c), []);
    let layer = results.layer(c).expect("the schedule");
    let (_, late_ns) = layer.place(idx32(at)).expect("an entry");
    assert!(late_ns.abs_diff(LATE_NS) <= NEAR_NS, "{late_ns} ns");
    let looks = &TimelineIndex::new(&run, &results).channels[c].looks;
    let red = (0..looks.len()).filter(|&i| looks[i] == Look::Red);
    assert_eq!(red.collect::<Vec<_>>(), [at]);
}

/// One frame of B with another time to live: the reason stands at that very frame.
fn another_time_to_live(program: &Path) {
    let mut wrong = Capture::new(4, vec![]);
    wrong.set_ttl(Net::B, FRAME, 64);
    let at = wrong.index(Net::B, FRAME.0, FRAME.1);
    let bytes = wrong.frames[Net::B as usize][at].bytes.clone();
    let (run, results, _dir) = judged(program, &wrong, true);
    let found = found(&results);
    let [(_, a, _), (_, b, of_b), (_, both, of_both)] = &found[..] else {
        panic!("{found:?}");
    };
    assert_eq!(
        (a, b, both),
        (&Verdict::Pass, &Verdict::Fail, &Verdict::Fail)
    );
    assert!(of_b.iter().any(|c| c == "IPV4-005"), "{of_b:?}");
    assert!(of_both.iter().any(|c| c == "DUAL-006"), "{of_both:?}");
    let c = run.channels.iter().position(|c| c.net == Some(Net::B));
    let c = c.expect("network B");
    let frames = 0..u32::try_from(run.channels[c].frames.len()).expect("a count");
    let with_reason: Vec<u32> = frames
        .filter(|&i| {
            let mut said = reasons::of_frame(&run, &results, (c, i));
            said.any(|s| s.code() == "IPV4-005")
        })
        .collect();
    let [i] = with_reason[..] else {
        panic!("{with_reason:?}");
    };
    assert_eq!(details::frame_bytes(&run, c, i), bytes);
    let marked = details::wrong_bytes(&run, &results, c, i);
    assert!(marked.contains(&(TTL..TTL + 1)), "{marked:?}");
}

/// The recording of A of `capture` without its last bytes: a file that the analyzer cannot use.
fn cut_recording(program: &Path, capture: &Capture) {
    let dir = tempfile::tempdir().expect("a folder");
    let files = capture.write(dir.path());
    let path = files.path("-A.pcapng");
    let whole = fs::read(&path).expect("the recording");
    files.put("-A.pcapng", &whole[..whole.len() - 6]);
    let args = [
        ("--table", ".table.bin"),
        ("--capture", "-A.pcapng"),
        ("--net", "A"),
    ];
    judge(program, &files, &args, "-A.result.txt");
    let run = scope_file::open(&path).expect("the rest of the recording");
    let results = results::find(&run);
    let found = found(&results);
    assert!(
        matches!(&found[..], [(Slot::A, Verdict::Error(_), _)]),
        "{found:?}"
    );
    let (_, bound) = results.shown().next().expect("one");
    let first = &bound.reasons().expect("its reasons").list()[0];
    assert_eq!(first.kind, Kind::InputError);
}
