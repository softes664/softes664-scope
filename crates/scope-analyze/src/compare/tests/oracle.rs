// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Whole comparisons against an oracle: TOR-TXCAP-117 to 133 written once more from their texts,
//! with every frame against every frame and every gap. It shares no function with the code it
//! judges, reads no file (it takes what [`cases`] put into the captures) and is far too slow for a
//! real recording.
//!
//! The detail lines of the result file (140, 142, 143, 158, 160) come from the texts too, those of
//! a refused clock block excepted.
//!
//! The free text of a failure line and of an `ERROR` line is not compared, nor which of several
//! input errors of one requirement is named.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::rc::Rc;

use scope_decode::table::{DIR_TX, Table};

use super::CompareError;
use crate::checks::testkit;
use crate::cli::Role;
use crate::form;
use crate::inputs::{self, InputError};
use crate::pcapng::PcapngErrorKind;
use crate::result::file::tests::Memory;
use crate::run::run;
use cases::{Case, File, Reading, case};

mod cases;

/// The pairs of captures compared.
const SEEDS: u64 = 2000;

/// 0.5 ms by the slowest and the fastest clock a host may have, ns.
const SURELY_RIGHT_NS: i128 = 499_975;
const SURELY_WRONG_NS: i128 = 500_025;

/// How a run ends.
#[derive(Debug, PartialEq, Eq)]
enum End {
    /// In an input error of the clock blocks of the capture of this role (128, 131).
    Clocks(Role),
    /// In one of the comparison, by its requirement: 118, 125 or 127.
    NoVerdict(u16),
    /// In a verdict: the failure lines up to their free text, in the order of their letters, and
    /// the value lines.
    Verdict(Vec<String>, Vec<String>),
}

/// What the cases reached, each name once per seed.
type Seen = BTreeSet<&'static str>;

/// The two ends of an interval in host time, ns.
#[derive(Debug, Clone, Copy)]
struct Span {
    low: i128,
    high: i128,
}

/// A frame to compare.
struct Compared {
    /// The index of its record.
    record: usize,
    vl: usize,
    number: Option<u8>,
    span: Span,
    judged: bool,
}

/// A gap with its link lost: the records around it with their intervals.
struct Gap {
    before: Option<(usize, Span)>,
    after: Option<(usize, Span)>,
    losses: u64,
}

/// One capture, as the comparison takes it.
struct Side {
    skipped: usize,
    frames: Vec<Compared>,
    gaps: Vec<Gap>,
}

/// e(d) of 128: the least whole number with e x (10^9 - t) not below d x (t + 50000), which its
/// products prove whatever the first guess was.
fn error_ns(d: i128, t_ppb: i128) -> i128 {
    let (over, under) = (d * (t_ppb + 50_000), 1_000_000_000 - t_ppb);
    let mut e = over / under;
    while e * under < over {
        e += 1;
    }
    assert!(e == 0 || (e - 1) * under < over);
    e
}

/// 131 and 128: the clock blocks of `file` rise, are of one boot, lie behind no record too early
/// for them, and any two of them agree.
fn clocks_hold(file: &File) -> bool {
    let (acc, t) = (file.acc_ns, i128::from(file.t_ppb));
    file.readings.iter().enumerate().all(|(j, later)| {
        let behind = &file.records[later.before_record..];
        let agrees = |earlier: &Reading| {
            let [c1, p1, q1] = earlier.times();
            let [c2, p2, q2] = later.times();
            let d = c2 - c1;
            let e = error_ns(d.max(0), t);
            d > 0 && earlier.boot == later.boot && q2 - p1 >= d - e && p2 - q1 <= d + e
        };
        behind.iter().all(|r| r.stamp_ns >= later.card_ns - acc)
            && file.readings[..j].iter().all(agrees)
    })
}

/// 117: low(x) and high(x) for the card time `x`.
fn host_time(file: &File, x: i128) -> Span {
    let times = || file.readings.iter().map(Reading::times);
    let error = |d| error_ns(d, i128::from(file.t_ppb));
    let former = times().rfind(|[c, ..]| *c <= x).map(|[c, p, q]| {
        let d = x - c;
        (p + d - error(d), q + d + error(d))
    });
    let latter = times().find(|[c, ..]| *c > x).map(|[c, p, q]| {
        let d = c - x;
        (p - d - error(d), q - d + error(d))
    });
    let ends = || former.iter().chain(&latter);
    Span {
        low: ends().map(|(low, _)| *low).max().unwrap(),
        high: ends().map(|(_, high)| *high).min().unwrap(),
    }
}

/// 117: the interval of record `record`.
fn span(file: &File, record: usize) -> Span {
    let (stamp, acc) = (file.records[record].stamp_ns, file.acc_ns);
    Span {
        low: host_time(file, (stamp - acc).into()).low,
        high: host_time(file, (stamp + acc).into()).high,
    }
}

/// 118, 130: the transmit VLs of `table` on both networks.
fn vls_of_both(table: &Table) -> Vec<usize> {
    let of_both = |vl: &usize| table.vls[*vl].dir == DIR_TX && table.vls[*vl].networks == 3;
    (0..table.vls.len()).filter(of_both).collect()
}

/// 130: the records of `file` the End System sent on the network whose addresses end in
/// `interface`.
fn sent(table: &Table, file: &File, interface: u8) -> Vec<usize> {
    let [user_high, user_low] = table.user_id.to_be_bytes();
    let source = [2, 0, 0, user_high, user_low, interface];
    let is_sent = |r: &usize| file.records[*r].data.get(6..12) == Some(&source[..]);
    (0..file.records.len()).filter(is_sent).collect()
}

/// 130: the frames to compare among the records `sent` of `file`, each with its VL.
fn to_compare(table: &Table, file: &File, sent: &[usize]) -> Vec<(usize, usize)> {
    let vl_of = |record: &usize| {
        let data = &file.records[*record].data;
        let destination = |vl: &usize| {
            let id = table.vls[*vl].vl_id.to_be_bytes();
            data[..4] == table.mac_const && data[4..6] == id
        };
        let vl = vls_of_both(table).into_iter().find(destination)?;
        Some((*record, vl))
    };
    sent.iter().filter_map(vl_of).collect()
}

/// 158, 160: the detail lines of two captures that 118 refuses.
fn not_compared(case: &Case) -> Vec<String> {
    let Case { table, files } = case;
    let mut lines = Vec::new();
    for ((net, interface), file) in [("A", 0x20), ("B", 0x40)].into_iter().zip(files) {
        let frames = to_compare(table, file, &sent(table, file, interface));
        lines.extend(
            frames
                .iter()
                .map(|(r, _)| format!("unjudged {net} {}", r + 1)),
        );
    }
    let [a, b] = files.each_ref().map(|f| f.readings.first().map(|r| r.boot));
    let causes = [
        (a.is_none(), "DUAL-009"),
        (b.is_none(), "DUAL-010"),
        (a.is_some() && b.is_some() && a != b, "DUAL-011"),
        (vls_of_both(table).is_empty(), "DUAL-012"),
    ];
    let causes = causes.iter().filter(|(holds, _)| *holds);
    lines.extend(causes.map(|(_, code)| format!("reason not-judged {code} TOR-TXCAP-118 run")));
    lines
}

/// 140: the lines of the pairs, the excused and the unjudged frames of `sides`, whose frames have
/// the copies `copies`.
fn places(sides: &[Side; 2], copies: &[Vec<Option<usize>>; 2]) -> Vec<String> {
    let copy = |i: usize, k: usize| copies[i][k].map(|at| &sides[1 - i].frames[at]);
    let is_paired = |i, k| {
        let other = copy(i, k);
        other.is_some_and(|g| g.judged || sides[i].frames[k].judged)
    };
    let mut lines = Vec::new();
    for (k, f) in sides[0].frames.iter().enumerate() {
        if is_paired(0, k) {
            let g = copy(0, k).unwrap();
            let (low, high) = skew(f, g);
            lines.push(format!(
                "pair {} {} {low} {high}",
                f.record + 1,
                g.record + 1
            ));
        }
    }
    let nets = [(0, "A"), (1, "B")];
    for (i, net) in nets {
        for (k, f) in sides[i].frames.iter().enumerate() {
            let mut gaps = sides[1 - i].gaps.iter();
            if f.judged
                && copy(i, k).is_none()
                && gaps.any(|gap| is_beside(f, gap, &mut Seen::new()))
            {
                lines.push(format!("excused {net} {}", f.record + 1));
            }
        }
    }
    for (i, net) in nets {
        for (k, f) in sides[i].frames.iter().enumerate() {
            if !f.judged && !is_paired(i, k) {
                lines.push(format!("unjudged {net} {}", f.record + 1));
            }
        }
    }
    lines
}

/// 121, 142: why frame `i` of `own`, which holds the bytes `data`, has no copy among `others`: the
/// code and its values.
fn why_none(
    (own, i): (&[Compared], usize),
    data: &[u8],
    others: &[Compared],
    bag_ms: u8,
) -> String {
    let (f, seen) = (&own[i], &mut Seen::new());
    let Some(number) = f.number else {
        return format!("DUAL-001 length={}", data.len());
    };
    let Some(g) = nearest(f, others, bag_ms, seen).map(|at| &others[at]) else {
        return format!("DUAL-002 number={number}");
    };
    let other = g.record + 1;
    let nearer = nearest(g, own, bag_ms, seen).unwrap();
    if nearer != i {
        let nearer = own[nearer].record + 1;
        return format!("DUAL-003 number={number} other={other} nearer={nearer}");
    }
    let (low, high) = skew(f, g);
    format!("DUAL-004 number={number} other={other} low={low} high={high}")
}

/// 123, 124, 125, 142, 143: what is wrong with `f`, which holds the bytes `data`, and its copy `g`
/// of the bytes `copy`, or cannot be told: the requirement, the code and its values.
fn wrong_with((f, data): (&Compared, &[u8]), (g, copy): (&Compared, &[u8])) -> Vec<(u16, String)> {
    let mut found = Vec::new();
    let record = g.record + 1;
    if data.len() != copy.len() {
        let lengths = format!("length={} copy_length={}", data.len(), copy.len());
        found.push((123, format!("DUAL-005 copy={record} {lengths}")));
    }
    let of_both = (0..data.len().min(copy.len())).filter(|at| !(6..12).contains(at));
    let other: Vec<usize> = of_both.filter(|at| data[*at] != copy[*at]).collect();
    if let Some(first) = other.first() {
        let bytes = other.len();
        found.push((
            123,
            format!("DUAL-006 copy={record} offset={first} bytes={bytes}"),
        ));
    }
    let (low, high) = skew(f, g);
    let values = format!("copy={record} low={low} high={high}");
    if low > SURELY_WRONG_NS {
        found.push((124, format!("DUAL-007 {values}")));
    } else if high < -SURELY_WRONG_NS {
        found.push((124, format!("DUAL-008 {values}")));
    } else if [low, high].iter().any(|ns| ns.abs() > SURELY_RIGHT_NS) {
        found.push((125, format!("DUAL-013 {values}")));
    }
    found
}

/// The reason line of requirement `uid` at `place`, `reason` its code and its values.
fn reason_line(uid: u16, place: &str, reason: &str) -> String {
    let kind = if uid < 125 { "failure" } else { "not-judged" };
    let (code, values) = reason.split_once(' ').unwrap_or((reason, ""));
    let line = format!("reason {kind} {code} TOR-TXCAP-{uid} {place} {values}");
    line.trim_end().to_owned()
}

/// 130, 119, 122: the capture `file` of the network whose addresses end in `interface`, the common
/// time from `t0` to `t1`.
fn side(
    table: &Table,
    file: &File,
    interface: u8,
    (t0, t1): (i128, i128),
    seen: &mut Seen,
) -> Side {
    let sent = sent(table, file, interface);

    let mut frames = Vec::new();
    for (record, vl) in to_compare(table, file, &sent) {
        let data = &file.records[record].data;
        let span = span(file, record);
        let (after_start, before_end) = (span.low - SURELY_WRONG_NS - t0, t1 - span.high - 500_025);
        if after_start == 0 || before_end == 0 {
            seen.insert("119 at a limit");
        }
        frames.push(Compared {
            record,
            vl,
            number: data.last().copied().filter(|_| data.len() >= 15),
            span,
            judged: after_start >= 0 && before_end >= 0,
        });
    }

    let losses = |records: &[cases::Record]| records.iter().map(|r| u64::from(r.losses)).sum();
    let mut gaps = Vec::new();
    for at in 0..=sent.len() {
        let before = at.checked_sub(1).map(|i| sent[i]);
        let after = sent.get(at).copied();
        let from = before.map_or(0, |g| g + 1);
        let losses: u64 = match after {
            Some(h) => losses(&file.records[from..=h]),
            None => u64::from(file.losses()) - losses(&file.records[..from]),
        };
        let down_at_start = before.is_none() && !file.readings[0].link_up;
        if losses == 0 && !down_at_start {
            continue;
        }
        let place = |r: usize| (r, span(file, r));
        seen.insert(match (before, after) {
            (None, None) => "a gap without an ES frame",
            (None, _) => "a gap at the start",
            (_, None) => "a gap at the end",
            _ => "a gap between two frames",
        });
        gaps.push(Gap {
            before: before.map(place),
            after: after.map(place),
            losses,
        });
    }
    Side {
        skipped: file.records.len() - sent.len(),
        frames,
        gaps,
    }
}

/// 132: whether `f` is beside `gap`, one of the other capture.
fn is_beside(f: &Compared, gap: &Gap, seen: &mut Seen) -> bool {
    // How far it is inside each limit; a missing frame sets none.
    let after = gap
        .before
        .map(|(_, g)| f.span.high - (g.low - SURELY_WRONG_NS));
    let before = gap
        .after
        .map(|(_, h)| h.high + SURELY_WRONG_NS - f.span.low);
    let inside = [after, before];
    if inside.contains(&Some(0)) {
        seen.insert("132 at a limit");
    }
    inside.iter().flatten().all(|&ns| ns >= 0)
}

/// 120: the index of the frame of `others` nearest to `x`.
fn nearest(x: &Compared, others: &[Compared], bag_ms: u8, seen: &mut Seen) -> Option<usize> {
    x.number?;
    let mut best: Option<(i128, usize)> = None;
    for (i, y) in others.iter().enumerate() {
        if (y.vl, y.number) != (x.vl, x.number) {
            continue;
        }
        let apart = ((x.span.low + x.span.high) - (y.span.low + y.span.high)).abs();
        if best.is_some_and(|(least, _)| apart == least) {
            seen.insert("120 two as near");
        }
        if best.is_none_or(|(least, _)| apart < least) {
            best = Some((apart, i));
        }
    }
    let (apart, i) = best?;
    let bound = 2 * 127 * i128::from(bag_ms) * 1_000_000;
    if apart >= bound {
        seen.insert("120 none in the bound");
    }
    (apart < bound).then_some(i)
}

/// The least and the greatest time from `f` to `g` their intervals allow.
fn skew(f: &Compared, g: &Compared) -> (i128, i128) {
    (g.span.low - f.span.high, g.span.high - f.span.low)
}

/// 124: whether `f` and `g` lie too far apart for certain.
fn is_surely_wrong(f: &Compared, g: &Compared) -> bool {
    let (least, most) = skew(f, g);
    least > SURELY_WRONG_NS || most < -SURELY_WRONG_NS
}

/// 120: the copy of each frame of `sides[own]`, an index into the frames of the other side.
fn copies(table: &Table, sides: &[Side; 2], own: usize, seen: &mut Seen) -> Vec<Option<usize>> {
    let (own, other) = (&sides[own], &sides[1 - own]);
    let mut copies = Vec::new();
    for (i, x) in own.frames.iter().enumerate() {
        let bag_ms = table.vls[x.vl].bag_ms;
        let copy = nearest(x, &other.frames, bag_ms, seen).filter(|&k| {
            let y = &other.frames[k];
            if nearest(y, &own.frames, bag_ms, seen) != Some(i) {
                seen.insert("120 nearer to another");
                return false;
            }
            let is_refused = is_surely_wrong(x, y)
                && (other.gaps.iter().any(|gap| is_beside(x, gap, seen))
                    || own.gaps.iter().any(|gap| is_beside(y, gap, seen)));
            if is_refused {
                seen.insert("120 a pair refused beside a gap");
            }
            !is_refused
        });
        copies.push(copy);
    }
    copies
}

/// 121, 123, 124: the start of each failure line of the frames `own` of the capture `file` of
/// `net`, and how many frames each gap of `other` excuses; the reasons go into `reasons`.
fn judge(
    table: &Table,
    (net, own, file): (&str, &Side, &File),
    (other, other_file): (&Side, &File),
    copies: &[Option<usize>],
    (lines, reasons): (&mut Vec<String>, &mut Vec<String>),
    seen: &mut Seen,
) -> Vec<usize> {
    let mut excused = vec![0; other.gaps.len()];
    let frames = own.frames.iter().zip(copies).enumerate();
    for (i, (f, copy)) in frames.filter(|(_, (f, _))| f.judged) {
        let record = &file.records[f.record];
        let (s, ns) = (
            record.stamp_ns / 1_000_000_000,
            record.stamp_ns % 1_000_000_000,
        );
        let mut fail = |uid: u16| {
            let place = format!("frame {net} {} {s}.{ns:09}", f.record + 1);
            lines.push(format!("FAIL TOR-TXCAP-{uid} {place}"));
        };
        let place = format!("frame {net} {}", f.record + 1);
        let Some(copy) = copy else {
            let gap = other.gaps.iter().position(|gap| is_beside(f, gap, seen));
            if let Some(first) = gap {
                excused[first] += 1;
                continue;
            }
            fail(121);
            let bag_ms = table.vls[f.vl].bag_ms;
            let why = why_none((&own.frames, i), &record.data, &other.frames, bag_ms);
            reasons.push(reason_line(121, &place, &why));
            continue;
        };
        let g = &other.frames[*copy];
        let (own, copy) = (&record.data, &other_file.records[g.record].data);
        for (uid, why) in wrong_with((f, own), (g, copy)) {
            reasons.push(reason_line(uid, &place, &why));
        }
        let differs = |at: usize| !(6..12).contains(&at) && own[at] != copy[at];
        if own.len() != copy.len() || (0..own.len()).any(differs) {
            fail(123);
        }
        if is_surely_wrong(f, g) {
            fail(124);
        }
    }
    excused
}

/// 126, 133: the value line of `gap` of the capture of `net`, which excuses `no_copy` frames.
fn gap_line(net: &str, gap: &Gap, (t0, t1): (i128, i128), no_copy: usize) -> String {
    let sum = |(_, span): (usize, Span)| span.low + span.high;
    let from = gap.before.map_or(2 * t0, sum);
    let to = gap.after.map_or(2 * t1, sum);
    let record = |end: Option<(usize, Span)>, none: &str| {
        end.map_or(none.to_owned(), |(r, _)| (r + 1).to_string())
    };
    format!(
        "value gap net={net} before={} after={} losses={} length_ns={} no_copy={no_copy}",
        record(gap.before, "start"),
        record(gap.after, "end"),
        gap.losses,
        (to - from).max(0) / 2,
    )
}

/// How the run on `case` ends by the texts, and the detail lines of its result file, none where the
/// clock blocks are refused.
fn expected(case: &Case, seen: &mut Seen) -> (End, Vec<String>) {
    let Case { table, files } = case;
    for (file, role) in files.iter().zip([Role::CaptureA, Role::CaptureB]) {
        if !clocks_hold(file) {
            return (End::Clocks(role), Vec::new());
        }
    }
    let vls = vls_of_both(table);
    let [Some(a), Some(b)] = files.each_ref().map(|f| f.readings.first()) else {
        return (End::NoVerdict(118), not_compared(case));
    };
    if a.boot != b.boot || vls.is_empty() {
        return (End::NoVerdict(118), not_compared(case));
    }
    let last = files.each_ref().map(|f| f.readings.last().unwrap().p_ns);
    let common = (a.q_ns.max(b.q_ns).into(), last[0].min(last[1]).into());
    let sides = [(0, 0x20), (1, 0x40)].map(|(i, byte)| side(table, &files[i], byte, common, seen));
    let copies = [0, 1].map(|own| copies(table, &sides, own, seen));

    let mut detail = places(&sides, &copies);
    let mut lines = Vec::new();
    let excused = [("A", 0), ("B", 1)].map(|(net, i)| {
        let other = (&sides[1 - i], &files[1 - i]);
        judge(
            table,
            (net, &sides[i], &files[i]),
            other,
            &copies[i],
            (&mut lines, &mut detail),
            seen,
        )
    });
    lines.sort_unstable();
    if excused.iter().flatten().any(|&n| n > 0) {
        seen.insert("an excused frame");
    }

    // The pairs with a judged frame, by the frame of A.
    let [side_a, side_b] = &sides;
    let of_a = side_a.frames.iter().zip(&copies[0]);
    let pairs = of_a.filter_map(|(f, copy)| Some((f, &side_b.frames[(*copy)?])));
    let pairs: Vec<_> = pairs.filter(|(f, g)| f.judged || g.judged).collect();
    for (f, g) in &pairs {
        let (least, most) = skew(f, g);
        if least == SURELY_WRONG_NS || most == -SURELY_WRONG_NS {
            seen.insert("124 at a limit");
        }
        if least == -SURELY_RIGHT_NS || most == SURELY_RIGHT_NS {
            seen.insert("125 at a limit");
        }
    }
    let of_vl = |vl: usize| pairs.iter().filter(move |(f, _)| f.vl == vl);
    for vl in vls.iter().filter(|vl| of_vl(**vl).next().is_none()) {
        let place = format!("vl 0x{:04x}", table.vls[*vl].vl_id);
        detail.push(reason_line(127, &place, "DUAL-014"));
    }
    if lines.is_empty() {
        let is_right = |(f, g): &(&Compared, &Compared)| {
            let (least, most) = skew(f, g);
            least >= -SURELY_RIGHT_NS && most <= SURELY_RIGHT_NS
        };
        if !pairs.iter().all(is_right) {
            return (End::NoVerdict(125), detail);
        }
        if vls.iter().any(|vl| of_vl(*vl).next().is_none()) {
            return (End::NoVerdict(127), detail);
        }
    }

    let mut values = Vec::new();
    let nets = ["A", "B"];
    for (net, file) in nets.iter().zip(files) {
        values.push(format!("value setup net={net} {}", file.setup_fields()));
    }
    for (net, (file, side)) in nets.iter().zip(files.iter().zip(&sides)) {
        values.push(format!(
            "value file net={net} skipped={} frames={} judged={} readings={} losses={} damaged={}",
            side.skipped,
            side.frames.len(),
            side.frames.iter().filter(|f| f.judged).count(),
            file.readings.len(),
            file.losses(),
            file.damaged,
        ));
    }
    values.push(format!("value common_ns={}", common.1 - common.0));
    for i in [0, 1] {
        // The frames a gap excuses are of the other capture.
        let gaps = sides[i].gaps.iter().zip(&excused[1 - i]);
        values.extend(gaps.map(|(gap, n)| gap_line(nets[i], gap, common, *n)));
    }
    for vl in vls {
        let skews = || of_vl(vl).map(|(f, g)| skew(f, g));
        let least = skews().map(|(least, _)| least).min();
        let most = skews().map(|(_, most)| most).max();
        let or_none = |ns: Option<i128>| ns.map_or("none".to_owned(), |ns| ns.to_string());
        values.push(format!(
            "value copy vl_id=0x{:04x} pairs={} skew_min_ns={} skew_max_ns={}",
            table.vls[vl].vl_id,
            skews().count(),
            or_none(least),
            or_none(most),
        ));
    }
    (End::Verdict(lines, values), detail)
}

/// How the run of the analyzer on `case` ends. Its output has to be the identification and nothing
/// but what the [`End`] holds, its last line and its exit status those of that end. The detail
/// lines of its result file come with it, none where the clock blocks are refused.
fn ended(case: &Case) -> (End, Vec<String>) {
    let table = testkit::encode(&case.table);
    let [a, b] = case.files.each_ref().map(|f| f.capture().bytes());
    let args = "--capture-b b --table t --result r --capture-a a".split(' ');
    let args: Vec<OsString> = args.map(OsString::from).collect();
    let inputs = [("t", &table), ("a", &a), ("b", &b)];
    let files = Memory {
        inputs: BTreeMap::from(inputs.map(|(path, bytes)| (path.to_owned(), bytes.clone()))),
        ..Memory::default()
    };
    let made = Rc::clone(&files.seen);
    let report = run(&args, files);
    let text = testkit::text(&report);
    let file = String::from_utf8(made.borrow_mut().file.take().unwrap()).unwrap();
    let detail = form::read(&file, &text).0;
    let detail: Vec<String> = detail.into_iter().map(str::to_owned).collect();
    assert!(text.ends_with('\n') && !text.contains('\r'), "{text:?}");
    let lines: Vec<&str> = text.lines().collect();
    let tool = format!("tool {}", env!("CARGO_PKG_VERSION"));
    let files = ["input table t", "input capture-a a", "input capture-b b"];
    assert_eq!(lines[0], tool);
    assert_eq!(lines[1..4], files);
    let (last, body) = lines[4..].split_last().unwrap();
    if last.starts_with("ERROR ") {
        assert_eq!((body.len(), report.status()), (0, 2), "{text}");
        let end = refusal(&table, &a, &b);
        let detail = match end {
            End::Clocks(_) => Vec::new(),
            _ => detail,
        };
        return (end, detail);
    }
    let (fails, values): (Vec<&str>, Vec<&str>) = body.iter().partition(|l| l.starts_with("FAIL "));
    let verdict = if fails.is_empty() {
        ("PASS", 0)
    } else {
        ("FAIL", 1)
    };
    assert_eq!((*last, report.status()), verdict, "{text}");
    let start = |line: &&str| line.split(' ').take(6).collect::<Vec<_>>().join(" ");
    let mut fails: Vec<String> = fails.iter().map(start).collect();
    fails.sort_unstable();
    let values = values.into_iter().map(str::to_owned).collect();
    (End::Verdict(fails, values), detail)
}

/// The input error of the comparison of these files, which it has.
fn refusal(table: &[u8], a: &[u8], b: &[u8]) -> End {
    let table = inputs::table(table).unwrap();
    let decoded = inputs::capture(a, Role::CaptureA, &table)
        .and_then(|a| Ok((a, inputs::capture(b, Role::CaptureB, &table)?)));
    let (a, b) = match decoded {
        Ok(decoded) => decoded,
        Err(InputError::Capture(role, error)) => {
            use PcapngErrorKind::{BehindClock, ClockBoot, ClockOrder, ClockRates};
            let of_clocks = matches!(
                error.kind,
                BehindClock(_) | ClockBoot | ClockOrder(_) | ClockRates
            );
            assert!(of_clocks, "{error:?}");
            return End::Clocks(role);
        }
        Err(error) => panic!("{error:?}"),
    };
    match super::compare(&table, &a, &b).unwrap_err() {
        CompareError::NoClock(_) | CompareError::Boots | CompareError::NoVl => End::NoVerdict(118),
        CompareError::Skew { .. } => End::NoVerdict(125),
        CompareError::NoPair(_) => End::NoVerdict(127),
    }
}

/// The codes of the comparison, each of which 15 seeds have to reach.
const CODES: [&str; 14] = [
    "DUAL-001", "DUAL-002", "DUAL-003", "DUAL-004", "DUAL-005", "DUAL-006", "DUAL-007", "DUAL-008",
    "DUAL-009", "DUAL-010", "DUAL-011", "DUAL-012", "DUAL-013", "DUAL-014",
];

/// What the seeds have to reach, each at least so often: every end, failures on either network (A,
/// B), and every rule of the copies and gaps with its limits.
const REACHED: [(&str, u32); 24] = [
    ("PASS", 200),
    ("121", 300),
    ("123", 50),
    ("124", 50),
    ("118", 50),
    ("125", 100),
    ("127", 150),
    ("128 or 131", 50),
    ("an excused frame", 100),
    ("PASS with an excused frame", 100),
    ("a gap at the start", 50),
    ("a gap at the end", 50),
    ("a gap between two frames", 50),
    ("a gap without an ES frame", 50),
    ("119 at a limit", 15),
    ("124 at a limit", 20),
    ("125 at a limit", 10),
    ("132 at a limit", 15),
    ("120 two as near", 15),
    ("120 nearer to another", 50),
    ("120 none in the bound", 25),
    ("120 a pair refused beside a gap", 35),
    ("A", 100),
    ("B", 100),
];

/// Verifies TOR-TXCAP-117 to 133 together: the whole output of each seeded pair of captures is that
/// of the oracle.
#[test]
fn tor_txcap_117_to_133_whole_comparisons_end_as_the_texts_say() {
    let mut counts: BTreeMap<&str, u32> = BTreeMap::new();
    for seed in 1..=SEEDS {
        let case = case(seed);
        let mut seen = Seen::new();
        let want = expected(&case, &mut seen);
        assert_eq!(ended(&case), want, "seed {seed}");
        let (want, detail) = want;
        let codes = detail.iter().filter_map(|line| line.split(' ').nth(2));
        for code in codes.filter(|word| word.starts_with("DUAL-")) {
            seen.extend(CODES.iter().find(|name| **name == code));
        }
        match &want {
            End::Clocks(_) => _ = seen.insert("128 or 131"),
            End::NoVerdict(118) => _ = seen.insert("118"),
            End::NoVerdict(125) => _ = seen.insert("125"),
            End::NoVerdict(_) => _ = seen.insert("127"),
            End::Verdict(lines, _) if lines.is_empty() => {
                seen.insert("PASS");
                if seen.contains("an excused frame") {
                    seen.insert("PASS with an excused frame");
                }
            }
            End::Verdict(lines, _) => {
                for name in ["121", "123", "124", "A", "B"] {
                    let is_in = |l: &String| l.split([' ', '-']).any(|word| word == name);
                    if lines.iter().any(is_in) {
                        seen.insert(name);
                    }
                }
            }
        }
        for name in seen {
            *counts.entry(name).or_default() += 1;
        }
    }
    eprintln!("{counts:#?}");
    for (name, least) in REACHED.into_iter().chain(CODES.map(|code| (code, 15))) {
        let count = counts.get(name).copied().unwrap_or(0);
        assert!(count >= least, "{name}: {count} of at least {least}");
    }
}
