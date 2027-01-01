// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! `info --find`: the matches of a query, one line each or as JSON (`docs/info-json.md`).

use std::fmt::Write as _;
use std::path::Path;
use std::process::ExitCode;

use scope_core::frame::{FrameKind, fmt_vl, net_name};
use scope_core::model::{Net, Run};
use scope_core::query::{self, Query, Target};
use serde::Serialize;

use super::{SCHEMA, ms, print_out};

/// The matches of a query in a run (`info --find --json`).
#[derive(Debug, Serialize)]
struct Found {
    schema: u32,
    file: String,
    query: String,
    count: usize,
    matches: Vec<Match>,
}

/// One match, a frame.
#[derive(Debug, Serialize)]
struct Match {
    t_ns: i64,
    net: Option<&'static str>,
    channel: usize,
    kind: Kind,
    frame: u32,
    vl: Option<u16>,
    sn: Option<u8>,
    len: u16,
    proto: Option<String>,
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
        let matches: Vec<Match> = targets.iter().filter_map(|t| Match::of(run, t)).collect();
        Ok(Self {
            schema: SCHEMA,
            file: path.display().to_string(),
            query: q.to_string(),
            count: matches.len(),
            matches,
        })
    }
}

impl Match {
    /// `None` for an entry of the schedule: a query matches frames only.
    fn of(run: &Run, t: &Target) -> Option<Self> {
        let Target::Frame {
            channel,
            frame,
            t_ns,
        } = *t
        else {
            return None;
        };
        let ch = &run.channels[channel];
        let f = &ch.frames[frame as usize];
        let (kind, vl, sn, proto) = match f.kind {
            FrameKind::Data => (Kind::Vl, Some(f.vl), Some(f.sn), None),
            FrameKind::Other(p) => (Kind::Other, None, None, Some(p.name())),
            FrameKind::Unparsed(_) => (Kind::Unparsed, None, None, None),
        };
        Some(Self {
            t_ns,
            net: ch.net.map(Net::name),
            channel,
            kind,
            frame,
            vl,
            sn,
            len: f.captured,
            proto,
        })
    }

    /// The text line without the time: `A  VL 17  SN 5  120 B`.
    fn line(&self) -> String {
        let what = match self.kind {
            Kind::Vl => format!(
                "{}  SN {}",
                fmt_vl(self.vl.unwrap_or_default()),
                self.sn.unwrap_or_default()
            ),
            Kind::Other => self.proto.clone().unwrap_or_else(|| "-".to_owned()),
            Kind::Unparsed => "unparsed".to_owned(),
        };
        let net = self.net.unwrap_or(net_name(None));
        format!("{net}  {what}  {} B", self.len)
    }
}

/// One line per match, the times right-aligned: `10.250000 ms  A  VL 17  SN 5  120 B`.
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
            net: Some("A"),
            channel: 0,
            kind,
            frame: 0,
            vl: None,
            sn: None,
            len: 60,
            proto: None,
        }
    }

    #[test]
    fn text_lines_align_the_times_and_name_each_kind() {
        let vl = Match {
            vl: Some(17),
            sn: Some(5),
            len: 120,
            ..frame_match(Kind::Vl, 10_250_000)
        };
        let arp = Match {
            proto: Some("ARP".into()),
            ..frame_match(Kind::Other, 3_104_000)
        };
        let bad = Match {
            len: 64,
            ..frame_match(Kind::Unparsed, -5_000_000)
        };
        assert_eq!(
            lines(&[vl, arp, bad]),
            "10.250000 ms  A  VL 17  SN 5  120 B\n \
             3.104000 ms  A  ARP  60 B\n\
             \u{2212}5.000000 ms  A  unparsed  64 B\n"
        );
    }
}
