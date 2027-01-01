// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! What the result file costs a run on captures of 10^6 ES frames each (TOR-TXCAP-012, 137): right
//! ones, ones with a reason or several at each frame, and ones that make much work for what does
//! not fit (144 to 154). The timing test is ignored by default;
//! run it in release. For each shape it runs without the file and with it, prints the times, and
//! fails when the second takes more than [`LONGER`] longer or, where the system tells it, more than
//! [`MORE_KB`] more memory. The file goes nowhere, so the time of the disk is not in it. An
//! ordinary test makes the same shapes with few frames and reads their files.
//!
//! ```text
//! cargo test --manifest-path crates/scope-analyze/Cargo.toml --target-dir target/analyzer \
//!     --release --locked --lib -- \
//!     --ignored --nocapture --test-threads=1 result::tests::long
//! ```

use std::cell::Cell;
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io::{self, Write};
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

use scope_decode::table::{NETWORK_B, Table};

use crate::checks::cuts_counted;
use crate::checks::testkit::{self, Rec, T0_NS, timed};
use crate::cli::Net;
use crate::compare::tests::long::{memory_kb, recording, table as table_of_both};
use crate::form;
use crate::out::Report;
use crate::result::file::tests::Memory;
use crate::result::file::{Files, NewFile};
use crate::run::run;

/// The ES frames of each capture in the timing test, and in the ordinary one.
const FRAMES: usize = 1_000_000;
const FEW_FRAMES: usize = 1000;

/// How much longer a run on [`FRAMES`] frames may take with the file.
const LONGER: Duration = Duration::from_secs(5);

/// How much more memory it may hold at most, kB.
const MORE_KB: u64 = 1_200_000;

/// A run: its command line without the option and its files by their paths.
struct Shape {
    args: &'static str,
    inputs: Vec<(&'static str, Vec<u8>)>,
    /// How it ends.
    status: u8,
    /// The codes of the reasons of many of its frames, each with the least number of them for 100
    /// frames.
    codes: &'static [(&'static str, usize)],
    /// What the file says first of a run on one capture.
    says: Says,
}

/// What a file says of the places of the frames.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Says {
    /// A placement fits.
    Fitting,
    /// None fits, one is told.
    Told,
    /// None fits, none is told.
    Untold,
    /// Nothing: a comparison.
    Nothing,
}

impl Says {
    /// What the detail lines `detail` of a file say.
    fn of(detail: &[&str]) -> Says {
        match detail {
            ["placement fits=yes", ..] => Says::Fitting,
            ["placement fits=no", second, ..] if second.starts_with("part ") => Says::Told,
            ["placement fits=no", second, ..] if second.starts_with("unplaced ") => Says::Untold,
            _ => Says::Nothing,
        }
    }
}

/// One code at nearly each frame.
const EACH: usize = 90;

/// `count` frames and up to a period more of network A by table `t`.
fn sent(t: &Table, count: usize) -> Vec<Rec> {
    let in_period = testkit::run(t, 1).len();
    let periods = u32::try_from(count.div_ceil(in_period)).unwrap();
    testkit::recs(&testkit::run(t, periods))
}

/// A run on network A on `recs`, whose stamps rise, and table `t`; it fails.
fn failing(t: &Table, recs: &[Rec], says: Says, codes: &'static [(&'static str, usize)]) -> Shape {
    Shape {
        args: "--table t --capture c --net A",
        inputs: vec![
            ("t", testkit::encode(t)),
            ("c", testkit::marked_file(recs, &[])),
        ],
        status: 1,
        codes,
        says,
    }
}

/// Such a run on the frames of the kit's table with a VL sent every ms, each changed by `edit`: in
/// a period 128 of VL 17, one of VL 18 and two of VL 19 with a BAG of 64 ms.
fn one(
    count: usize,
    says: Says,
    codes: &'static [(&'static str, usize)],
    edit: impl Fn(&mut Rec),
) -> Shape {
    let t = testkit::sample_every_ms();
    let mut recs = sent(&t, count);
    recs.iter_mut().for_each(edit);
    recs.sort_by_key(|rec| rec.stamp_ns);
    failing(&t, &recs, says, codes)
}

fn right(count: usize) -> Shape {
    Shape {
        status: 0,
        ..one(count, Says::Fitting, &[], |_| {})
    }
}

/// Frames at twice the rate, each with another TTL. A placement fits: how fast the clock is only
/// the BAG tells.
fn too_close_with_a_wrong_header(count: usize) -> Shape {
    let codes = &[("IPV4-005", EACH), ("IPV4-010", EACH)];
    one(count, Says::Fitting, codes, |rec| {
        rec.stamp_ns = T0_NS + (rec.stamp_ns - T0_NS) / 2;
        rec.data[22] ^= 2;
    })
}

/// A clock that is 1 % slow from about the middle on, so that no placement fits, as one that is so
/// all the time would do; another number and another TTL in each frame.
fn without_a_fit(count: usize) -> Shape {
    // A little more than a frame a ms.
    let from_ns = T0_NS + i64::try_from(count / 2).unwrap() * 1_000_000;
    let codes = &[("IPV4-005", EACH), ("IPV4-010", EACH)];
    one(count, Says::Untold, codes, |rec| {
        rec.stamp_ns += (rec.stamp_ns - from_ns).max(0) / 100;
        rec.data[22] ^= 2;
        *rec.data.last_mut().unwrap() ^= 0x55;
    })
}

/// How late a frame out of its range is, ns: less than half of the shortest BAG, 1 ms, so that no
/// frame comes behind the next one, and far more than Ls, 80 161 ns.
const LATE_NS: i64 = 400_000;

/// Every other frame of VL 17 is late: of any 263 successive frames, those of two periods and one
/// more, 128 or 129 are out of range, and a placement is told as long as they are at most 131.
fn told_with_half_out_of_range(count: usize) -> Shape {
    one(count, Says::Told, &[("TIME-015", 48)], |rec| {
        if rec.data[5] == 17 && (rec.stamp_ns - T0_NS) / 1_000_000 % 2 == 1 {
            rec.stamp_ns += LATE_NS;
        }
    })
}

/// Every frame has another TTL, and those of VL 17 come 0, 0.3 and 0.6 ms after their entries in
/// turn: a third of them at most is in range together.
fn wrong_from_the_first_to_the_last(count: usize) -> Shape {
    let codes = &[("IPV4-005", EACH), ("IPV4-010", EACH)];
    one(count, Says::Untold, codes, |rec| {
        if rec.data[5] == 17 {
            rec.stamp_ns += (rec.stamp_ns - T0_NS) / 1_000_000 % 3 * 300_000;
        }
        rec.data[22] ^= 2;
    })
}

/// VL 17 alone is sent, every ms, so every frame is a long one and m is 128. Of the first 257
/// frames one is 0.4 and one 0.7 ms late: with those in time there are offsets in each third of a
/// ms, so each of the three cuts lays the frames another way. The last 129 frames are late, the
/// least number of 257 with which none is told. Only the last 257 frames of the capture hold so
/// many.
fn broken_in_the_last_window(count: usize) -> Shape {
    let mut t = testkit::sample_every_ms();
    for vl in &mut t.vls[1..3] {
        vl.networks = NETWORK_B;
    }
    let mut recs = sent(&t, count);
    recs[10].stamp_ns += LATE_NS;
    recs[20].stamp_ns += 700_000;
    let in_time = recs.len() - 129;
    for rec in &mut recs[in_time..] {
        rec.stamp_ns += LATE_NS;
    }
    failing(&t, &recs, Says::Untold, &[])
}

/// The last frame, of VL 17, comes after a silence of 8 s, in which the clocks can drift by more
/// than its BAG of 1 ms. So VL 17 does not count, each of its frames is held against the four long
/// ones around it, and the last one alone can be at two places. The long frames, of VL 18 and 19,
/// have a BAG of 128 ms: of the first five one is 50 and one 90 ms late, so that each cut lays them
/// another way.
fn in_doubt_at_the_last_frame(count: usize) -> Shape {
    let mut t = testkit::sample_every_ms();
    t.vls[2].bag_ms = 128;
    let mut of_19 = 0;
    t.entries.retain(|entry| {
        of_19 += usize::from(entry.vl == 2);
        entry.vl != 2 || of_19 == 1
    });
    let mut recs = sent(&t, count);
    recs.last_mut().unwrap().stamp_ns += 8_000_000_000;
    let mut long = recs.iter_mut().filter(|rec| rec.data[5] != 17).skip(1);
    for late_ns in [50_000_000, 90_000_000] {
        long.next().unwrap().stamp_ns += late_ns;
    }
    recs.sort_by_key(|rec| rec.stamp_ns);
    failing(&t, &recs, Says::Untold, &[])
}

/// On a clock 1000 ppm slow, so that no placement is told, every third frame of each VL is late:
/// too close to both after it, though these are up to 256 us later by the clock.
fn many_too_close_in_every_vl(count: usize) -> Shape {
    one(count, Says::Untold, &[("TIME-020", 33)], |rec| {
        let bag_ns = match rec.data[5] {
            17 => 1_000_000,
            18 => 128_000_000,
            _ => 64_000_000,
        };
        let sent_ns = rec.stamp_ns - T0_NS;
        rec.stamp_ns += sent_ns / 1000;
        if sent_ns / bag_ns % 3 == 0 {
            rec.stamp_ns += LATE_NS;
        }
    })
}

/// A comparison of `count` frames of each network, those of B, `late_ns` later, changed by `edit`.
fn both(
    count: usize,
    codes: &'static [(&'static str, usize)],
    late_ns: i64,
    edit: impl Fn(&mut Vec<u8>),
) -> Shape {
    let [a, mut b] = Net::ALL.map(|net| recording(net, count, |_| true));
    for (at, data) in &mut b.frames {
        *at += late_ns;
        edit(data);
    }
    Shape {
        args: "--table t --capture-a a --capture-b b",
        inputs: vec![
            ("t", testkit::encode(&table_of_both())),
            ("a", a.capture().bytes()),
            ("b", b.capture().bytes()),
        ],
        status: 1,
        codes,
        says: Says::Nothing,
    }
}

/// The frames of B are too short for a number.
fn without_a_copy(count: usize) -> Shape {
    let codes = &[("DUAL-001", EACH), ("DUAL-002", EACH)];
    both(count, codes, 0, |data| {
        data.truncate(14);
    })
}

/// Each frame of B is a byte longer than its copy, has another byte and comes 0.6 ms later.
fn with_other_copies(count: usize) -> Shape {
    let codes = &[
        ("DUAL-005", EACH),
        ("DUAL-006", EACH),
        ("DUAL-007", EACH),
        ("DUAL-008", EACH),
    ];
    both(count, codes, 600_000, |data| {
        data[20] ^= 1;
        // The last byte is the number.
        data.push(data[data.len() - 1]);
    })
}

/// The name of a shape and what makes it with the frames per capture asked for.
type Named = (&'static str, fn(usize) -> Shape);

/// The shapes.
const SHAPES: [Named; 10] = [
    ("right", right),
    (
        "too close with a wrong header",
        too_close_with_a_wrong_header,
    ),
    ("without a fit", without_a_fit),
    ("told with half out of range", told_with_half_out_of_range),
    (
        "wrong from the first to the last",
        wrong_from_the_first_to_the_last,
    ),
    ("broken in the last window", broken_in_the_last_window),
    ("in doubt at the last frame", in_doubt_at_the_last_frame),
    ("many too close in every VL", many_too_close_in_every_vl),
    ("without a copy", without_a_copy),
    ("with other copies", with_other_copies),
];

impl Shape {
    /// Its arguments, with a result file when `with_file` says so.
    fn args(&self, with_file: bool) -> Vec<OsString> {
        let result = ["--result", "r"].into_iter().filter(|_| with_file);
        let args = self.args.split(' ').chain(result);
        args.map(OsString::from).collect()
    }
}

/// The files of a timed run: the result file is counted, not kept.
struct Counted<'a> {
    inputs: &'a [(&'static str, Vec<u8>)],
    written: Rc<Cell<[usize; 2]>>,
}

/// A file that counts its bytes and its lines.
struct Count(Rc<Cell<[usize; 2]>>);

impl Files for Counted<'_> {
    type New = Count;

    fn read(&mut self, path: &Path) -> io::Result<Vec<u8>> {
        let mut inputs = self.inputs.iter();
        let input = inputs.find(|(name, _)| path == Path::new(name));
        Ok(input.unwrap().1.clone())
    }

    fn create(&mut self, _: &Path) -> io::Result<Count> {
        Ok(Count(Rc::clone(&self.written)))
    }

    fn remove(&mut self, _: &Path) -> io::Result<()> {
        panic!("nothing fails here")
    }
}

impl Write for Count {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let [bytes, lines] = self.0.get();
        let ends = buf.iter().map(|&b| usize::from(b == b'\n')).sum::<usize>();
        self.0.set([bytes + buf.len(), lines + ends]);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl NewFile for Count {
    fn sync(&mut self) -> io::Result<()> {
        Ok(())
    }

    fn clear(&mut self) -> io::Result<()> {
        panic!("nothing fails here")
    }
}

/// The run on `shape`, its time, the most memory it held where the system tells it, and the bytes
/// and lines of its result file.
fn measured(
    what: &str,
    shape: &Shape,
    with_file: bool,
) -> (Report, Duration, Option<u64>, [usize; 2]) {
    let written = Rc::default();
    let files = Counted {
        inputs: &shape.inputs,
        written: Rc::clone(&written),
    };
    let args = shape.args(with_file);
    memory_kb();
    let (report, took) = timed(what, || run(&args, files));
    let most = memory_kb().map(|(_, most)| most);
    (report, took, most, written.get())
}

/// The least number of `frames` times the reasons of `shape` for 100 of them.
fn least_reasons(shape: &Shape, frames: usize) -> usize {
    let of_100: usize = shape.codes.iter().map(|code| code.1).sum();
    frames * of_100 / 100
}

/// Verifies TOR-TXCAP-141, 142, 144: the frames of a shape have the reasons of its codes, and its
/// file says of the placement what it is made for.
#[test]
fn the_shapes_of_the_timing_test_have_their_reasons() {
    for (what, shape) in SHAPES {
        let shape = shape(FEW_FRAMES);
        let inputs = shape.inputs.iter();
        let files = Memory {
            inputs: inputs
                .map(|(p, bytes)| ((*p).to_owned(), bytes.clone()))
                .collect(),
            ..Memory::default()
        };
        let made = Rc::clone(&files.seen);
        let report = run(&shape.args(true), files);
        assert_eq!(report.status(), shape.status, "{what}");
        let file = String::from_utf8(made.borrow_mut().file.take().unwrap()).unwrap();
        let (detail, reasons) = form::read(&file, &testkit::text(&report));
        let mut found: BTreeMap<&str, usize> = BTreeMap::new();
        for reason in &reasons {
            *found.entry(reason.code).or_default() += 1;
        }
        assert_eq!(reasons.is_empty(), shape.status == 0, "{what}: {found:?}");
        assert_eq!(Says::of(&detail), shape.says, "{what}: {found:?}");
        for &(code, of_100) in shape.codes {
            let count = found.get(code).copied().unwrap_or(0);
            assert!(count >= FEW_FRAMES * of_100 / 100, "{what}: {found:?}");
        }
    }
}

/// Verifies TOR-TXCAP-146, 147: under every cut each frame is held against those around it before
/// the share in range turns out to be too small or the last frame to be in doubt. A placement that
/// is told needs the first cut alone.
#[test]
fn what_is_broken_at_the_end_is_found_under_every_cut() {
    let cuts = |shape: Shape| {
        let before = cuts_counted();
        let inputs = &shape.inputs;
        let written = Rc::default();
        run(&shape.args(true), Counted { inputs, written });
        cuts_counted() - before
    };
    assert_eq!(cuts(broken_in_the_last_window(FEW_FRAMES)), 3);
    assert_eq!(cuts(in_doubt_at_the_last_frame(FEW_FRAMES)), 3);
    assert_eq!(cuts(told_with_half_out_of_range(FEW_FRAMES)), 1);
}

#[test]
#[ignore = "timing, in release"]
fn a_million_frames_with_a_result_file() {
    for (what, shape) in SHAPES {
        let shape = shape(FRAMES);
        let (report, before, less_kb, _) = measured(what, &shape, false);
        assert_eq!(report.status(), shape.status, "{what}");
        drop(report);
        let (report, after, more_kb, [bytes, lines]) =
            measured("  with a result file", &shape, true);
        assert_eq!(report.status(), shape.status, "{what}");
        let least = least_reasons(&shape, FRAMES).max(FRAMES * 9 / 10);
        assert!(lines > least, "{what}: {lines}");
        eprintln!("  the file: {bytes} bytes, {lines} lines");
        if let (Some(less), Some(more)) = (less_kb, more_kb) {
            eprintln!("  memory: {less} kB at most, {more} kB with the file");
            assert!(more <= less + MORE_KB, "{what}: {less} kB, {more} kB");
        }
        assert!(after <= before + LONGER, "{what}: {before:?}, {after:?}");
    }
}
