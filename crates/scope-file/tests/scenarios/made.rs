// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Result files made by the tests, in the form of the analyzer: what a run would say with given reasons.

use scope_core::judgement::{Dictionary, Form, Role};
use scope_core::table;
use scope_core::table::PERIOD_NS;

use super::*;

/// A reason to be written: its code and its place.
pub(super) type Said = (&'static str, Place);

/// The record of the frame `nth` of VL `vl` in the recording of `file`.
fn record(lined: &Lined<'_>, file: Net, vl: u16, nth: u32) -> u32 {
    let mut sent = lined.sent(file).iter();
    let found = sent.find(|(_, p)| (p.vl, p.nth) == (vl, Some(nth)));
    found.expect("a frame of the recording").0.record
}

/// The place of the frame `nth` of VL `vl` in the run on the recording of `file`.
pub(super) fn frame(lined: &Lined<'_>, file: Net, vl: u16, nth: u32) -> Place {
    let record = record(lined, file, vl, nth);
    Place::Frame { net: None, record }
}

/// The same frame in the comparison.
pub(super) fn compared(lined: &Lined<'_>, file: Net, vl: u16, nth: u32) -> Place {
    let record = record(lined, file, vl, nth);
    Place::Frame {
        net: Some(file),
        record,
    }
}

/// The place of the entry of VL `vl` at the planned time `due_ns`.
pub(super) fn entry(lined: &Lined<'_>, vl: u16, due_ns: i64) -> Place {
    let table = table::parse(&lined.frames.table).expect("the table of the scenario");
    let is_it = |e: &table::Entry| {
        table.vls[usize::from(e.vl)].vl_id == vl
            && i64::from(e.time_us) * 1000 == due_ns % PERIOD_NS
    };
    let (entry, _) = table
        .tx_entries()
        .find(|(_, e)| is_it(e))
        .expect("an entry");
    Place::Entry {
        part: 1,
        period: u32::try_from(due_ns / PERIOD_NS).expect("a period"),
        entry: u32::try_from(entry).expect("an index"),
    }
}

/// What the analyzer says of the scenarios the tests use, in the run `slot`: `FS-01` right, `FS-02` with a
/// frame missing on B, `FS-14` with the ports swapped, and any with frames that a card dropped.
pub(super) fn said(e: &Entry, lined: &Lined<'_>, slot: Slot) -> Vec<Said> {
    let files = analyzer::recordings(slot);
    if let Some(&(_, role)) = files.iter().find(|(net, _)| drops(lined, *net) > 0) {
        return vec![("CAP-044", Place::File(role))];
    }
    match (e.id.as_str(), slot) {
        ("FS-02", Slot::B) => vec![
            ("SEQ-001", frame(lined, Net::B, 17, 21)),
            ("TIME-016", entry(lined, 17, 162_000_000)),
            ("TIME-013", Place::Run),
        ],
        ("FS-02", Slot::Ab) => vec![("DUAL-002", compared(lined, Net::A, 17, 20))],
        ("FS-14", Slot::Ab) => [17, 18, 19].map(|vl| ("DUAL-014", Place::Vl(vl))).into(),
        ("FS-14", _) => {
            let records = lined.sent(files[0].0).iter().map(|(f, _)| f.record);
            records
                .map(|record| ("ETH-001", Place::Frame { net: None, record }))
                .collect()
        }
        _ => Vec::new(),
    }
}

/// How many frames the card dropped at the port of `file`.
fn drops(lined: &Lined<'_>, file: Net) -> u64 {
    let channel = line_up::channel_of(&lined.run, file).expect("its recording");
    let iface = &lined.run.channels[channel].iface;
    let ports = lined.run.stats.iter().flat_map(|s| &s.ifaces);
    let mut of_file = ports.filter(|p| p.iface == *iface);
    of_file.next().and_then(|p| p.drops).unwrap_or(0)
}

/// A [`analyzer::Judge`] that says what [`said`] gives.
#[expect(
    clippy::unnecessary_wraps,
    reason = "the form of a judge, and the analyzer can fail"
)]
pub(super) fn judge(e: &Entry, lined: &Lined<'_>, slot: Slot) -> Result<Vec<u8>, String> {
    Ok(result(lined, slot, said(e, lined, slot)))
}

/// The result file of the run `slot` on `lined` with the reasons `said`, whose verdict follows from them.
/// Every frame of the table is told on its own entry.
pub(super) fn result(lined: &Lined<'_>, slot: Slot, mut said: Vec<Said>) -> Vec<u8> {
    said.sort_by_key(|&(code, place)| (place, code));
    let kinds = |kind| said.iter().any(|(code, _)| meaning(code).kind == kind);
    let run = &lined.run;
    let sum_of = |net| {
        let channel = line_up::channel_of(run, net).expect("its recording");
        let file = run.channels[channel].file.as_ref();
        hex(&file.expect("a recording").sha256)
    };
    let version = Dictionary::embedded().version();
    let table = hex(&run.table_sha256.expect("a table"));
    let mut out = format!("softes664-result/1 reasons={version}\nsha256 table {table}\n");
    let file = match slot {
        Slot::A => Net::A,
        Slot::B => Net::B,
        Slot::Ab => {
            let (a, b) = (sum_of(Net::A), sum_of(Net::B));
            let _ = write!(out, "sha256 capture-a {a}\nsha256 capture-b {b}\ntool 0\n");
            return end(out, &said, &kinds);
        }
    };
    let _ = write!(
        out,
        "sha256 capture {}\ntool 0\noption net={}\n",
        sum_of(file),
        file.name()
    );
    if !kinds(Kind::InputError) {
        place(&mut out, lined, file);
    }
    end(out, &said, &kinds)
}

/// Adds the reasons and the verdict to `out`.
fn end(mut out: String, said: &[Said], kinds: &dyn Fn(Kind) -> bool) -> Vec<u8> {
    for &(code, place) in said {
        out.push_str(&reason(code, place));
    }
    out.push_str(if kinds(Kind::Failure) {
        "FAIL\n"
    } else if said.is_empty() {
        "PASS\n"
    } else {
        "ERROR made up\n"
    });
    out.into_bytes()
}

/// Adds the lines of the placement of the recording of `file` to `out`.
fn place(out: &mut String, lined: &Lined<'_>, file: Net) {
    let sent = lined.sent(file);
    let n = sent.len();
    let _ = write!(
        out,
        "placement fits=no\npart frames={n} openings=1\nsection frames={n} rate_ppb=0.00 spread_ns=0\n"
    );
    for (f, p) in sent {
        let due = p.due_ns.expect("a frame of the schedule");
        let Place::Entry { period, entry, .. } = entry(lined, p.vl, due) else {
            unreachable!("entry gives an entry");
        };
        let _ = writeln!(out, "frame {} {period} {entry} {}", f.record, p.t_ns - due);
    }
}

fn meaning(code: &str) -> &'static scope_core::judgement::CodeEntry {
    let meaning = Dictionary::embedded().code(code);
    meaning.unwrap_or_else(|| panic!("no code {code}"))
}

/// The line of the reason `code` at `place`, with some value for each key.
fn reason(code: &str, place: Place) -> String {
    let meaning = meaning(code);
    let kind = match meaning.kind {
        Kind::Failure => "failure",
        Kind::NotJudged => "not-judged",
        Kind::InputError => "input-error",
    };
    let place = match place {
        Place::Frame { net: None, record } => format!("frame {record}"),
        Place::Frame {
            net: Some(net),
            record,
        } => format!("frame {} {record}", net.name()),
        Place::Entry {
            part,
            period,
            entry,
        } => format!("entry {part} {period} {entry}"),
        Place::Vl(vl) => format!("vl {vl:#06x}"),
        Place::Run => "run".to_owned(),
        Place::File(Role::CaptureA) => "file capture-a".to_owned(),
        Place::File(Role::CaptureB) => "file capture-b".to_owned(),
        Place::File(Role::Capture) => "file capture".to_owned(),
        Place::File(Role::Table) => "file table".to_owned(),
    };
    let mut line = format!("reason {kind} {code} {} {place}", meaning.requirement);
    for (key, form) in &meaning.values {
        let value = match form {
            Form::Number | Form::Record | Form::Ns => "1",
            Form::Hex2 => "0x01",
            Form::Hex4 | Form::Vl => "0x0011",
            Form::Hex8 => "0x00000001",
            Form::Mac => "02:00:00:00:00:01",
            Form::Ip => "10.0.0.1",
            Form::Time => "none",
        };
        let _ = write!(line, " {key}={value}");
    }
    line.push('\n');
    line
}

fn hex(sum: &[u8; 32]) -> String {
    sum.iter().fold(String::new(), |mut out, b| {
        let _ = write!(out, "{b:02x}");
        out
    })
}
