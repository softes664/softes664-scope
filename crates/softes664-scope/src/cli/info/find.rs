// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! `info --find`: the matches of a query, one line each or as JSON (`docs/info-json.md`).

use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::Path;
use std::process::ExitCode;

use scope_core::frame::{FrameKind, fmt_vl};
use scope_core::model::{Run, WarningKind};
use scope_core::query::{self, Query, Target};
use serde::Serialize;

use super::{SCHEMA, ms, print_out};

/// The matches of a query in a run (`info --find --json`, schema 1).
#[derive(Debug, Serialize)]
struct Found {
    schema: u32,
    file: String,
    query: String,
    count: usize,
    matches: Vec<Match>,
}

/// One match: a frame or an empty slot.
#[derive(Debug, Serialize)]
struct Match {
    t_ns: i64,
    net: &'static str,
    channel: usize,
    kind: Kind,
    frame: Option<u32>,
    slot: Option<(u16, u32)>,
    vl: Option<u16>,
    sn: Option<u8>,
    len: Option<u16>,
    proto: Option<String>,
    warnings: Vec<&'static str>,
}

/// What a match is; serialized in lower case (`"vl"`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
enum Kind {
    /// A VL frame.
    Vl,
    /// Other traffic.
    Other,
    /// A frame that could not be parsed.
    Unparsed,
    /// An empty slot.
    Slot,
}

/// What a warning names: a frame or a slot of a channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum On {
    Frame(usize, u32),
    Slot(usize, (u16, u32)),
}

/// Prints the matches of `text` in the capture at `path`, as JSON when `json` is set. A query
/// that does not parse, or names a VL or network the run lacks, exits 2; a file that cannot be
/// opened exits 1; no match is a success.
pub(super) fn run(path: &Path, json: bool, text: &str) -> ExitCode {
    let q = match query::parse(text) {
        Ok(q) => q,
        Err(e) => return usage(&e),
    };
    let run = match scope_file::open(path) {
        Ok(run) => run,
        Err(e) => {
            eprintln!("softes664-scope info: {e}");
            return ExitCode::FAILURE;
        }
    };
    let m = match Found::of(path, &run, &q) {
        Ok(m) => m,
        Err(e) => return usage(&e),
    };
    let text = if json {
        serde_json::to_string_pretty(&m).expect("matches serialize") + "\n"
    } else {
        lines(&m.matches)
    };
    print_out(&text)
}

fn usage(e: &dyn std::fmt::Display) -> ExitCode {
    eprintln!("softes664-scope info: {e}");
    ExitCode::from(crate::EXIT_USAGE)
}

impl Found {
    /// The matches of `q` in `run`, read from `path`.
    fn of(path: &Path, run: &Run, q: &Query) -> Result<Self, query::FindError> {
        let targets = query::find(run, q)?;
        let warned = warnings_by_target(run);
        let matches: Vec<Match> = targets.iter().map(|t| Match::of(run, t, &warned)).collect();
        Ok(Self {
            schema: SCHEMA,
            file: path.display().to_string(),
            query: q.to_string(),
            count: matches.len(),
            matches,
        })
    }
}

/// The frame and slot warning keys per frame or slot, in [`WarningKind::ALL`] order.
fn warnings_by_target(run: &Run) -> HashMap<On, Vec<&'static str>> {
    let mut by: HashMap<On, Vec<&'static str>> = HashMap::new();
    for w in &run.warnings {
        let Some(c) = w.channel else { continue };
        if !w.kind.names_target() {
            continue;
        }
        let on = match (w.frame, w.slot) {
            (Some(f), _) => On::Frame(c, f),
            (None, Some(s)) => On::Slot(c, s),
            (None, None) => continue,
        };
        let keys = by.entry(on).or_default();
        if !keys.contains(&w.kind.key()) {
            keys.push(w.kind.key());
        }
    }
    by.into_iter()
        .map(|(on, keys)| {
            let keys = WarningKind::ALL
                .iter()
                .map(|k| k.key())
                .filter(|k| keys.contains(k))
                .collect();
            (on, keys)
        })
        .collect()
}

impl Match {
    fn of(run: &Run, t: &Target, warned: &HashMap<On, Vec<&'static str>>) -> Self {
        let ch = &run.channels[t.channel()];
        let mut m = Self {
            t_ns: t.t_ns(),
            net: ch.net.name(),
            channel: t.channel(),
            kind: Kind::Slot,
            frame: None,
            slot: None,
            vl: None,
            sn: None,
            len: None,
            proto: None,
            warnings: Vec::new(),
        };
        let on = match *t {
            Target::Frame { channel, frame, .. } => {
                let f = &ch.frames[frame as usize];
                m.frame = Some(frame);
                m.slot = f.slot;
                m.len = Some(f.captured);
                match f.kind {
                    FrameKind::Data => {
                        m.kind = Kind::Vl;
                        m.vl = Some(f.vl);
                        m.sn = Some(f.sn);
                    }
                    FrameKind::Other(p) => {
                        m.kind = Kind::Other;
                        m.proto = Some(p.name());
                    }
                    FrameKind::Unparsed(_) => m.kind = Kind::Unparsed,
                }
                On::Frame(channel, frame)
            }
            Target::Slot {
                channel,
                vl_row,
                slot,
                ..
            } => {
                m.slot = Some((vl_row, slot));
                m.vl = Some(ch.vls[usize::from(vl_row)].vl_id);
                On::Slot(channel, (vl_row, slot))
            }
        };
        m.warnings = warned.get(&on).cloned().unwrap_or_default();
        m
    }

    /// The text line without the time: `A  VL 17  SN 5  120 B  late`.
    fn line(&self) -> String {
        let mut s = String::from(self.net);
        let len = |n: Option<u16>| n.map_or_else(String::new, |n| format!("{n} B"));
        let what = match self.kind {
            Kind::Vl => format!(
                "{}  SN {}  {}",
                fmt_vl(self.vl.unwrap_or_default()),
                self.sn.unwrap_or_default(),
                len(self.len)
            ),
            Kind::Other => format!(
                "{}  {}",
                self.proto.as_deref().unwrap_or("-"),
                len(self.len)
            ),
            Kind::Unparsed => format!("unparsed  {}", len(self.len)),
            Kind::Slot => format!(
                "{}  slot {} empty",
                fmt_vl(self.vl.unwrap_or_default()),
                self.slot.map_or(0, |(_, i)| i)
            ),
        };
        let _ = write!(s, "  {what}");
        if !self.warnings.is_empty() {
            let _ = write!(s, "  {}", self.warnings.join(" "));
        }
        s
    }
}

/// One line per match, the times right-aligned: `10.250000 ms  A  VL 17  SN 5  120 B  late`.
fn lines(matches: &[Match]) -> String {
    let times: Vec<String> = matches.iter().map(|m| ms(m.t_ns)).collect();
    let w = times.iter().map(|t| t.chars().count()).max().unwrap_or(0);
    let mut s = String::new();
    for (t, m) in times.iter().zip(matches) {
        let pad = w - t.chars().count();
        let _ = writeln!(s, "{:pad$}{t}  {}", "", m.line());
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame_match(kind: Kind, t_ns: i64) -> Match {
        Match {
            t_ns,
            net: "A",
            channel: 0,
            kind,
            frame: Some(0),
            slot: None,
            vl: None,
            sn: None,
            len: Some(60),
            proto: None,
            warnings: Vec::new(),
        }
    }

    #[test]
    fn text_lines_align_the_times_and_name_each_kind() {
        let vl = Match {
            vl: Some(17),
            sn: Some(5),
            len: Some(120),
            warnings: vec!["late"],
            ..frame_match(Kind::Vl, 10_250_000)
        };
        let slot = Match {
            frame: None,
            slot: Some((0, 13)),
            vl: Some(17),
            len: None,
            warnings: vec!["missing"],
            ..frame_match(Kind::Slot, 12_000_000)
        };
        let arp = Match {
            proto: Some("ARP".into()),
            warnings: vec!["other", "host_frame"],
            ..frame_match(Kind::Other, 3_104_000)
        };
        let bad = Match {
            len: Some(64),
            ..frame_match(Kind::Unparsed, -5_000_000)
        };
        assert_eq!(
            lines(&[vl, slot, arp, bad]),
            "10.250000 ms  A  VL 17  SN 5  120 B  late\n\
             12.000000 ms  A  VL 17  slot 13 empty  missing\n \
             3.104000 ms  A  ARP  60 B  other host_frame\n\
             \u{2212}5.000000 ms  A  unparsed  64 B\n"
        );
    }

    #[test]
    fn warnings_of_a_target_follow_the_kind_order() {
        use scope_core::model::{Meta, RawChannel, Warning};
        let mut run = Run::build(Meta::default(), None, Vec::<RawChannel>::new());
        let on = |kind| Warning {
            channel: Some(0),
            frame: Some(3),
            ..Warning::run(kind)
        };
        run.warnings = vec![
            on(WarningKind::HostFrame),
            on(WarningKind::Other),
            on(WarningKind::Other),
            Warning::run(WarningKind::NoTable),
        ];
        let by = warnings_by_target(&run);
        assert_eq!(by.len(), 1);
        assert_eq!(by[&On::Frame(0, 3)], vec!["other", "host_frame"]);
    }

    #[test]
    fn warnings_with_a_payload_are_named_by_their_key() {
        use scope_core::model::{Meta, RawChannel, Warning};
        let mut run = Run::build(Meta::default(), None, Vec::<RawChannel>::new());
        let on = |kind, frame| Warning {
            channel: Some(0),
            frame: Some(frame),
            ..Warning::run(kind)
        };
        run.warnings = vec![
            on(WarningKind::SnRejected { psn: 20 }, 3),
            on(WarningKind::Late, 3),
            on(WarningKind::NetworksMixed { frames: 2 }, 4),
        ];
        let by = warnings_by_target(&run);
        assert_eq!(by[&On::Frame(0, 3)], vec!["sn_rejected", "late"]);
        assert_eq!(by[&On::Frame(0, 4)], vec!["networks_mixed"]);
    }
}
