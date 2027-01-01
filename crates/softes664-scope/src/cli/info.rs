// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! `info`: what a capture holds (End System, speed, the board's own values, drops, clocks, channels,
//! VLs with frame counts, other traffic, facts) and the verdicts of the analyzer's results beside it, on stdout as text or as
//! JSON (`docs/info-json.md`); with `--find`, the matches of a query instead. It judges nothing.

use std::fmt::Write as _;
use std::io::{self, Write as _};
use std::path::Path;
use std::process::ExitCode;

use scope_core::frame::{fmt_vl, net_name};
use scope_core::judgement::{Kind, Verdict};
use scope_core::model::{Aligned, BoardTime, Channel, Fact, FactKind, LbSource, Net, Run};
use scope_core::text::sign;
use scope_file::results::{self, Bound, Results, Slot};
use serde::Serialize;

use crate::verdict::{self, NEWER, not_made};

mod find;

/// Prints the summary of the capture at `path`, as JSON when `json` is set; fails when the file
/// cannot be opened, and never because of a verdict. With `find`, prints the matches of that query
/// instead (`info --find`).
pub fn run(path: &Path, json: bool, find: Option<&str>) -> ExitCode {
    if let Some(text) = find {
        return find::run(path, json, text);
    }
    match scope_file::open(path) {
        Ok(run) => {
            let results = results::find(&run);
            let text = if json {
                let s = Summary::of(path, &run, &results);
                serde_json::to_string_pretty(&s).expect("summary serializes") + "\n"
            } else {
                summary(path, &run, &results)
            };
            print_out(&text)
        }
        Err(e) => {
            eprintln!("softes664-scope info: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Writes `text` to stdout. A reader that closed the pipe early (`info FILE | head`) is a success;
/// any other write error is reported and fails.
fn print_out(text: &str) -> ExitCode {
    let mut out = io::stdout().lock();
    match out.write_all(text.as_bytes()).and_then(|()| out.flush()) {
        Err(e) if e.kind() != io::ErrorKind::BrokenPipe => {
            eprintln!("softes664-scope info: {e}");
            ExitCode::FAILURE
        }
        _ => ExitCode::SUCCESS,
    }
}

/// Version of the JSON schema; bumped when a field is renamed or removed.
const SCHEMA: u32 = 2;

/// What the text and the JSON summary say of a run (`docs/info-json.md`).
#[derive(Debug, Serialize)]
struct Summary {
    schema: u32,
    file: String,
    board: Option<String>,
    speed_mbps: Option<u32>,
    timer_ticks_per_ms: Option<u32>,
    periods: Option<u32>,
    lb_ns: PerNet,
    lb_source: Option<&'static str>,
    late_max_ns: PerNet,
    drops: Option<Vec<IfaceDrops>>,
    clocks: Option<ClocksSummary>,
    channels: Vec<ChannelSummary>,
    facts: Vec<FactSummary>,
    results: Vec<ResultSummary>,
}

/// A value per network, `null` when unknown.
#[derive(Debug, Serialize)]
struct PerNet {
    #[serde(rename = "A")]
    a: Option<i64>,
    #[serde(rename = "B")]
    b: Option<i64>,
}

impl PerNet {
    fn of(value: impl Fn(Net) -> Option<BoardTime>) -> Self {
        let ns = |net| value(net).and_then(BoardTime::ns);
        Self {
            a: ns(Net::A),
            b: ns(Net::B),
        }
    }
}

/// The clocks of A and B, put on one ([`Aligned`]).
#[derive(Debug, Serialize)]
struct ClocksSummary {
    error_ns: Option<i64>,
}

/// Frames one capture interface recorded and dropped, the losses of its link and the frames damaged
/// at them.
#[derive(Debug, Serialize)]
struct IfaceDrops {
    iface: String,
    net: Option<&'static str>,
    frames: Option<u64>,
    drops: Option<u64>,
    link_losses: Option<u64>,
    damaged: Option<u64>,
}

/// One channel: its frames, VL rows and the counts of other frames.
#[derive(Debug, Serialize)]
struct ChannelSummary {
    net: Option<&'static str>,
    iface: String,
    frames: usize,
    vls: Vec<VlSummary>,
    other: Vec<OtherSummary>,
    unparsed: usize,
    host_frames: usize,
}

/// The frames of one protocol that are no VL frames.
#[derive(Debug, Serialize)]
struct OtherSummary {
    proto: String,
    frames: usize,
}

/// One VL row; the fields of the table are `null` for a VL not in it.
#[derive(Debug, Serialize)]
struct VlSummary {
    vl: u16,
    frames: usize,
    bag_ns: Option<i64>,
    lmax: Option<u16>,
}

/// One fact ([`Run::shown_facts`]).
#[derive(Debug, Serialize)]
struct FactSummary {
    key: &'static str,
    net: Option<&'static str>,
    text: String,
}

/// One result of the open files; the counts are `null` when its form is not known.
#[derive(Debug, Serialize)]
struct ResultSummary {
    net: &'static str,
    verdict: &'static str,
    error: Option<String>,
    faults: Option<usize>,
    checks_not_made: Option<usize>,
    file: String,
}

impl Summary {
    /// What is said of `run`, read from `path`, and of its `results`.
    fn of(path: &Path, run: &Run, results: &Results) -> Self {
        let m = &run.meta;
        Self {
            schema: SCHEMA,
            file: path.display().to_string(),
            board: m.board.clone(),
            speed_mbps: run.speed_mbps(),
            timer_ticks_per_ms: m.tpm,
            periods: m.periods,
            lb_ns: PerNet::of(|net| m.lb(net)),
            lb_source: m.lb_source.map(|l| match l {
                LbSource::Console => "console",
                LbSource::Manual => "manual",
            }),
            late_max_ns: PerNet::of(|net| m.late_max(net)),
            drops: run.stats.as_ref().map(|st| {
                st.ifaces
                    .iter()
                    .map(|i| IfaceDrops {
                        iface: i.iface.clone(),
                        net: i.net.map(Net::name),
                        frames: i.frames,
                        drops: i.drops,
                        link_losses: i.link_losses,
                        damaged: i.damaged,
                    })
                    .collect()
            }),
            clocks: run
                .aligned
                .map(|Aligned { error_ns }| ClocksSummary { error_ns }),
            channels: run.channels.iter().map(ChannelSummary::of).collect(),
            facts: (run.shown_facts().iter())
                .map(|fact| FactSummary::of(run, fact))
                .collect(),
            results: results
                .shown()
                .map(|(slot, bound)| ResultSummary::of(slot, bound))
                .collect(),
        }
    }
}

impl ChannelSummary {
    fn of(ch: &Channel) -> Self {
        Self {
            net: ch.net.map(Net::name),
            iface: ch.iface.clone(),
            frames: ch.frames.len(),
            vls: ch
                .vls
                .iter()
                .map(|r| VlSummary {
                    vl: r.vl_id,
                    frames: r.frames.len(),
                    bag_ns: r.bag_ns,
                    lmax: r.lmax,
                })
                .collect(),
            other: ch
                .other_counts()
                .into_iter()
                .map(|(proto, frames)| OtherSummary {
                    proto: proto.name(),
                    frames,
                })
                .collect(),
            unparsed: ch.unparsed_frames(),
            host_frames: ch.host_frames(),
        }
    }
}

impl FactSummary {
    fn of(run: &Run, fact: &Fact) -> Self {
        let mut text = fact.text();
        if let (FactKind::TableUnusable(_), Some(file)) = (fact.kind, &run.table_file) {
            let _ = write!(text, " ({})", file.display());
        }
        Self {
            key: fact.key(),
            net: fact.net.map(Net::name),
            text,
        }
    }
}

impl ResultSummary {
    fn of(slot: Slot, bound: &Bound) -> Self {
        let (verdict, error) = match &bound.judgement.verdict {
            Verdict::Pass => ("PASS", None),
            Verdict::Fail => ("FAIL", None),
            Verdict::Error(cause) => ("ERROR", Some(cause.clone())),
        };
        Self {
            net: slot_net(slot),
            verdict,
            error,
            faults: verdict::count(bound, Kind::Failure),
            checks_not_made: verdict::count(bound, Kind::NotJudged),
            file: file_name(bound),
        }
    }
}

/// The networks that the run of `slot` judged.
fn slot_net(slot: Slot) -> &'static str {
    match slot {
        Slot::A => "A",
        Slot::B => "B",
        Slot::Ab => "AB",
    }
}

/// The name of the file of `bound`.
fn file_name(bound: &Bound) -> String {
    let name = bound.path.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

/// `t` ns as ms with 6 decimals (`−0.001570 ms`).
fn ms(t: i64) -> String {
    let a = t.unsigned_abs();
    format!("{}{}.{:06} ms", sign(t < 0), a / 1_000_000, a % 1_000_000)
}

/// `t` ns with its unit, `−160 ns`.
fn ns(t: i64) -> String {
    format!("{}{} ns", sign(t < 0), t.unsigned_abs())
}

/// `A x ns, B y ns`, `-` where the file has no value, `-` alone when it has none.
fn per_net(a: Option<BoardTime>, b: Option<BoardTime>) -> String {
    if a.is_none() && b.is_none() {
        return "-".into();
    }
    let v = |x: Option<BoardTime>| x.map_or_else(|| "-".into(), |t| t.text(ns));
    format!("A {}, B {}", v(a), v(b))
}

fn or_dash<T: ToString>(v: Option<T>) -> String {
    v.map_or_else(|| "-".into(), |v| v.to_string())
}

/// The head lines of the text summary: file, run values, drops and losses of the link and the clocks
/// (the run's own text of them, as the viewer shows it).
fn head_lines(s: &mut String, sm: &Summary, run: &Run) {
    let _ = writeln!(s, "file: {}", sm.file);
    let _ = writeln!(s, "end system: {}", sm.board.as_deref().unwrap_or("-"));
    let _ = writeln!(
        s,
        "speed: {}",
        sm.speed_mbps
            .map_or_else(|| "-".into(), |v| format!("{v} Mb/s"))
    );
    let _ = writeln!(
        s,
        "timer: {}",
        sm.timer_ticks_per_ms
            .map_or_else(|| "-".into(), |v| format!("{v} ticks/ms"))
    );
    let _ = writeln!(s, "periods: {}", or_dash(sm.periods));
    let m = &run.meta;
    let lb = per_net(m.lb(Net::A), m.lb(Net::B));
    let _ = writeln!(s, "{}: {lb}", m.lb_name());
    let late_max = per_net(m.late_max(Net::A), m.late_max(Net::B));
    let _ = writeln!(s, "late_max (board): {late_max}");
    if let Some(st) = &run.stats {
        let _ = writeln!(s, "drops: {}", st.drops_text(", "));
        if let Some(losses) = st.link_text(", ") {
            let _ = writeln!(s, "link lost: {losses}");
        }
    }
    if let Some(aligned) = run.aligned {
        let _ = writeln!(s, "clocks of A and B: {aligned}");
    }
}

/// The lines of one channel: frames, VL rows, and the other traffic, the frames not parsed and those of
/// the host where there are any.
fn channel_lines(s: &mut String, ch: &ChannelSummary) {
    let net = ch.net.unwrap_or(net_name(None));
    let _ = writeln!(s, "channel {net} ({}): {} frames", ch.iface, ch.frames);
    for r in &ch.vls {
        let _ = write!(s, "  {}: {} frames", fmt_vl(r.vl), r.frames);
        if let (Some(bag), Some(lmax)) = (r.bag_ns, r.lmax) {
            let _ = write!(s, ", BAG {} ms, Lmax {lmax}", bag / 1_000_000);
        }
        s.push('\n');
    }
    if !ch.other.is_empty() {
        let total: usize = ch.other.iter().map(|o| o.frames).sum();
        let list = ch.other.iter().map(|o| format!("{} {}", o.proto, o.frames));
        let list: Vec<String> = list.collect();
        let _ = writeln!(s, "  other traffic: {total} frames ({})", list.join(", "));
    }
    if ch.unparsed > 0 {
        let _ = writeln!(s, "  not parsed: {} frames", ch.unparsed);
    }
    if ch.host_frames > 0 {
        let _ = writeln!(s, "  sent by the capture host: {} frames", ch.host_frames);
    }
}

/// `result A: FAIL, 3 faults, 1 check not made (NAME-A.result.txt)`.
fn result_line(slot: Slot, bound: &Bound) -> String {
    let mut text = verdict::text(bound);
    let not_judged = verdict::count(bound, Kind::NotJudged);
    match &bound.judgement.verdict {
        // the cause tells which check
        Verdict::Error(cause) => {
            let _ = write!(text, ", ERROR {cause}");
        }
        _ => {
            if let Some(n @ 1..) = not_judged {
                let _ = write!(text, ", {}", not_made(n));
            }
        }
    }
    if not_judged.is_none() {
        let _ = write!(text, ", {NEWER}");
    }
    format!("result {}: {text} ({})", slot_net(slot), file_name(bound))
}

/// The summary printed by `info`.
fn summary(path: &Path, run: &Run, results: &Results) -> String {
    let sm = Summary::of(path, run, results);
    let mut s = String::new();
    head_lines(&mut s, &sm, run);
    for ch in &sm.channels {
        channel_lines(&mut s, ch);
    }
    for fact in &sm.facts {
        let net = fact.net.map_or_else(String::new, |net| format!("{net}: "));
        let _ = writeln!(s, "fact: {net}{}", fact.text);
    }
    for (slot, bound) in results.shown() {
        let _ = writeln!(s, "{}", result_line(slot, bound));
    }
    s
}

#[cfg(test)]
mod tests;
