// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! How long the comparison of two decoded captures of 10^6 ES frames each takes (TOR-TXCAP-117 to
//! 133): a right pair, and pairs whose stamps and losses are made to be slow for a search that goes
//! by time or over the gaps. The timing test is ignored by default; run it in release. It prints
//! the time of each pair, the memory of the first one where the system tells it, and fails on a
//! wrong result or a time above [`LONGEST`]. An ordinary test compares the same pairs with few
//! frames.
//!
//! ```text
//! cargo test --manifest-path crates/scope-analyze/Cargo.toml --target-dir target/analyzer \
//!     --release --locked --lib -- \
//!     --ignored --nocapture --test-threads=1 compare::tests::long
//! ```

use std::fs;
use std::time::Duration;

use scope_decode::table::{NETWORK_A, NETWORK_B, Table};

use super::kit::{Recording, numbered};
use super::{CompareError, MIDDLE_NS, compare};
use crate::agent_capture::AgentCapture;
use crate::checks::testkit::{self, timed};
use crate::cli::{Net, Role};
use crate::inputs;
use crate::out::{Results, Value};

/// The frames of each capture in the timing test.
const FRAMES: usize = 1_000_000;

/// Those of each in the ordinary test.
const FEW_FRAMES: usize = 1000;

/// The longest a comparison of two captures of [`FRAMES`] frames may take.
const LONGEST: Duration = Duration::from_secs(2);

/// The BAG of the one VL compared, ns.
const BAG_NS: i64 = 1_000_000;

/// The time between two readings of a card clock, ns.
const READINGS_NS: usize = 500_000_000;

/// The table of the test kit with a VL sent every ms, 17, on both networks.
pub(crate) fn table() -> Table {
    let mut t = testkit::sample_every_ms();
    t.vls[0].networks = NETWORK_A | NETWORK_B;
    t
}

/// What a network carries: a frame of VL 17 per ms, `count` in all, the first 10 ms after the first
/// reading, those that `is_sent` names by their index.
pub(crate) fn recording(net: Net, count: usize, is_sent: impl Fn(usize) -> bool) -> Recording {
    let mut data = numbered(net, 0, 0);
    let last = data.len() - 1;
    let times = (0..).map(|bags| MIDDLE_NS + bags * BAG_NS);
    let mut frames = Vec::with_capacity(count);
    for (index, at) in times.take(count).enumerate() {
        data[last] = index
            .checked_sub(1)
            .map_or(0, |n| u8::try_from(n % 255 + 1).unwrap());
        if is_sent(index) {
            frames.push((at, data.clone()));
        }
    }
    let from = MIDDLE_NS - 10 * BAG_NS;
    let to = MIDDLE_NS + (i64::try_from(count).unwrap() + 10) * BAG_NS;
    let times = (from..to).step_by(READINGS_NS).chain([to]);
    Recording {
        frames,
        readings: times.map(|p| (p, p + 300)).collect(),
        acc_ns: 2000,
        ..Recording::exact(from, to)
    }
}

/// The recordings of a right pair of `count` frames each.
fn right(count: usize) -> [Recording; 2] {
    Net::ALL.map(|net| recording(net, count, |_| true))
}

/// The memory the process holds in kB and the most it held since the last call: where the system
/// tells it, else `None`.
pub(crate) fn memory_kb() -> Option<(u64, u64)> {
    let status = fs::read_to_string("/proc/self/status").ok()?;
    let field = |name: &str| {
        let line = status.lines().find_map(|l| l.strip_prefix(name))?;
        line.split_whitespace().next()?.parse().ok()
    };
    // 5 sets the most held back to what is held now.
    fs::write("/proc/self/clear_refs", "5").ok()?;
    Some((field("VmRSS:")?, field("VmHWM:")?))
}

/// What the comparison of the captures `a` and `b` gives, and how long it took.
fn compared(what: &str, [a, b]: [AgentCapture; 2]) -> (Result<Results, CompareError>, Duration) {
    let table = inputs::table(&testkit::encode(&table())).unwrap();
    // The builders go before the comparison, so that the memory is that of a run.
    let [a, b] = [a, b].map(|capture| capture.bytes());
    let a = inputs::capture(&a, Role::CaptureA, &table).unwrap();
    let b = inputs::capture(&b, Role::CaptureB, &table).unwrap();
    memory_kb();
    let (results, took) = timed(what, || compare(&table, &a, &b));
    if let Some((held, most)) = memory_kb() {
        eprintln!("  memory: {most} kB at most, {held} kB with the results");
    }
    (results, took)
}

/// The number of failure lines of each of 121, 123 and 124.
fn failed(results: &Results) -> [usize; 3] {
    [121, 123, 124].map(|uid| results.failures.iter().filter(|f| f.uid == uid).count())
}

/// The pairs of VL 17 in `results`, their gaps and the frames these excuse.
fn counted(results: &Results) -> [usize; 3] {
    let mut counts = [0; 3];
    for value in &results.values {
        match value {
            Value::Copies { pairs, .. } => counts[0] += pairs,
            Value::Gap { no_copy, .. } => {
                counts[1] += 1;
                counts[2] += no_copy;
            }
            _ => {}
        }
    }
    counts
}

/// A right pair with a reading every 500 ms.
fn right_pair(count: usize) -> Duration {
    let (results, took) = compared("a right pair", right(count).map(|r| r.capture()));
    let results = results.unwrap();
    assert_eq!(failed(&results), [0; 3]);
    assert_eq!(counted(&results), [count, 0, 0]);
    took
}

/// All frames of one number with one stamp: every one is as near as any other, so the first two of
/// the files are the one pair.
fn one_stamp(count: usize) -> Duration {
    let captures = right(count).map(|mut recording| {
        let first = recording.frames[0].clone();
        recording.frames.fill(first);
        recording.capture()
    });
    let (results, took) = compared("one number and one stamp", captures);
    let results = results.unwrap();
    assert_eq!(failed(&results), [2 * (count - 1), 0, 0]);
    assert_eq!(counted(&results), [1, 0, 0]);
    took
}

/// Every second frame lost on B, a loss before each one there.
fn a_loss_before_each(count: usize) -> Duration {
    let a = recording(Net::A, count, |_| true);
    let mut b = recording(Net::B, count, |index| index % 2 == 1);
    b.marks = (0..b.frames.len()).map(|at| (at, 1)).collect();
    let (results, took) = compared("a loss before each frame", [a, b].map(|r| r.capture()));
    let results = results.unwrap();
    assert_eq!(failed(&results), [0; 3]);
    let half = count / 2;
    assert_eq!(counted(&results), [half, half, half]);
    took
}

/// Stamps early and late in turn by the most an accuracy may be, and a loss before each frame of
/// both: the limits of the gaps step back all the time. One pair has two contents, so that the
/// run has values.
fn stamps_that_step_back(count: usize) -> Duration {
    let acc_ns = 1_000_000;
    let mut recordings = right(count);
    *recordings[1].frames[count / 2]
        .1
        .iter_mut()
        .rev()
        .nth(1)
        .unwrap() ^= 1;
    let captures = recordings.map(|mut recording| {
        recording.acc_ns = acc_ns;
        recording.marks = (0..count).map(|at| (at, 1)).collect();
        let mut capture = recording.capture();
        for (index, packet) in capture.packets.iter_mut().enumerate() {
            let off_ns = if index % 2 == 0 { acc_ns } else { -acc_ns };
            packet.stamp = packet.stamp.checked_add_signed(off_ns).unwrap();
        }
        capture
    });
    let (results, took) = compared("stamps that step back", captures);
    let results = results.unwrap();
    assert_eq!(failed(&results), [0, 2, 0]);
    assert_eq!(counted(&results), [count, 2 * count, 0]);
    took
}

/// The pairs, each made with the frames per file asked for.
const PAIRS: [fn(usize) -> Duration; 4] = [
    right_pair,
    one_stamp,
    a_loss_before_each,
    stamps_that_step_back,
];

#[test]
fn the_pairs_of_the_timing_test_end_as_they_should() {
    for pair in PAIRS {
        pair(FEW_FRAMES);
    }
}

#[test]
#[ignore = "timing, in release"]
fn a_million_frames_per_file() {
    for pair in PAIRS {
        let took = pair(FRAMES);
        assert!(took <= LONGEST, "{took:?}, at most {LONGEST:?}");
    }
}
