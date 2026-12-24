// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Search queries over a run: the text the viewer's search bar, its warning chips, `view --find`
//! and `info --find` take, parsed by [`parse`] into a [`Query`], whose matches [`find`] lists.
//!
//! A query is whitespace-separated terms, all of which a match meets: `vl 17,18`, `net A`,
//! `sn 5` / `sn 3..7`, `t 10ms` / `t 10..20ms`, `len >100` / `len 60..120`, `warn` /
//! `warn late,missing`, and the traffic words `arp`, `icmp`, `tcp`, `udp`, `tftp`, `other`,
//! `unparsed`, `vlframes`, `host`, which together form one OR group. Keywords are
//! case-insensitive; a keyword given twice is an error.

use std::fmt;
use std::iter::Peekable;
use std::str::SplitWhitespace;

use crate::frame::Net;
use crate::model::WarningKind;
use crate::pick::{is_digits, parse_ms, split_decimal};

mod find;

pub use find::{FindError, Target, find, first_from, first_from_wrapping, next};

/// A parsed query: the terms a match meets. The default has none and matches every frame.
///
/// `Display` gives the normalised text (lower-case keywords, one space, the grammar's order but
/// a bare `warn` last, times in ms), which parses back to the same query.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Query {
    /// VLs, ascending, no duplicates.
    vl: Option<Vec<u16>>,
    net: Option<Net>,
    /// Inclusive SN range.
    sn: Option<(u8, u8)>,
    t: Option<Time>,
    len: Option<Len>,
    /// Frame or slot warnings in [`FRAME_WARNINGS`] order; empty: any of them.
    warn: Option<Vec<WarningKind>>,
    /// The OR group of traffic words, in the grammar's order.
    traffic: Vec<Traffic>,
}

/// Why a query does not parse: the term at fault and what it takes.
///
/// `Display` is `<term>: <hint>`, e.g. `vl: a VL number, e.g. vl 17`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueryError {
    /// The keyword or word at fault, as a keyword in lower case or the unknown word as given.
    pub term: String,
    /// What the term takes, or why it is refused.
    pub hint: String,
}

impl fmt::Display for QueryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.term, self.hint)
    }
}

impl std::error::Error for QueryError {}

/// A `t` term: a time inside the frame, or an inclusive range of start times.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Time {
    At(i64),
    Range(i64, i64),
}

/// A `len` term over the captured bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Len {
    Eq(u32),
    Gt(u32),
    Lt(u32),
    Ge(u32),
    Le(u32),
    Range(u32, u32),
}

impl Len {
    fn contains(self, n: u32) -> bool {
        match self {
            Self::Eq(v) => n == v,
            Self::Gt(v) => n > v,
            Self::Lt(v) => n < v,
            Self::Ge(v) => n >= v,
            Self::Le(v) => n <= v,
            Self::Range(a, b) => (a..=b).contains(&n),
        }
    }
}

/// A traffic word; the order is the grammar's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Traffic {
    Arp,
    Icmp,
    Tcp,
    Udp,
    Tftp,
    Other,
    Unparsed,
    VlFrames,
    Host,
}

const TRAFFIC: [(&str, Traffic); 9] = [
    ("arp", Traffic::Arp),
    ("icmp", Traffic::Icmp),
    ("tcp", Traffic::Tcp),
    ("udp", Traffic::Udp),
    ("tftp", Traffic::Tftp),
    ("other", Traffic::Other),
    ("unparsed", Traffic::Unparsed),
    ("vlframes", Traffic::VlFrames),
    ("host", Traffic::Host),
];

const KEYWORDS: [&str; 6] = ["vl", "net", "sn", "t", "len", "warn"];

/// The warnings that name a frame or a slot ([`WarningKind::names_target`]), the keys `warn`
/// takes, in the order a query and its errors list them.
const FRAME_WARNINGS: [WarningKind; 21] = [
    WarningKind::Late,
    WarningKind::Unmatched,
    WarningKind::Missing,
    WarningKind::CopyMissing,
    WarningKind::CopySkew,
    WarningKind::CopySnDiffers,
    WarningKind::SnRejected { psn: 0 },
    WarningKind::SnRestart,
    WarningKind::FrameShort,
    WarningKind::FrameLong { lmax: 0 },
    WarningKind::SourceMac { mac: [0; 6] },
    WarningKind::IpChecksum {
        found: 0,
        expected: 0,
    },
    WarningKind::IpLength { total: 0, room: 0 },
    WarningKind::IpDestination { addr: [0; 4] },
    WarningKind::UdpPorts,
    WarningKind::Unparsed,
    WarningKind::IncompleteMessage,
    WarningKind::Other,
    WarningKind::HostFrame,
    WarningKind::NetworkFromInterface,
    WarningKind::NetworksMixed { frames: 0 },
];

const VL_HINT: &str = "a VL number, e.g. vl 17";
const NET_HINT: &str = "A or B";
const SN_HINT: &str = "an SN 0\u{2013}255 or a range, e.g. sn 5 or sn 3..7";
const T_HINT: &str = "a time like 10ms or 10..20ms";
const LEN_HINT: &str = "a length in bytes, e.g. len 100, len >100 or len 60..120";

type Tokens<'a> = Peekable<SplitWhitespace<'a>>;

fn error(term: &str, hint: impl Into<String>) -> QueryError {
    QueryError {
        term: term.to_owned(),
        hint: hint.into(),
    }
}

/// Parses a query text into a [`Query`].
///
/// # Errors
///
/// A [`QueryError`] naming the first term that is unknown, malformed or given twice.
pub fn parse(s: &str) -> Result<Query, QueryError> {
    let mut q = Query::default();
    let mut toks = s.split_whitespace().peekable();
    while let Some(tok) = toks.next() {
        let word = tok.to_ascii_lowercase();
        if let Some(&(_, t)) = TRAFFIC.iter().find(|(w, _)| *w == word) {
            add_traffic(&mut q.traffic, &word, t)?;
        } else {
            keyword(&mut q, tok, &word, &mut toks)?;
        }
    }
    Ok(q)
}

fn add_traffic(group: &mut Vec<Traffic>, word: &str, t: Traffic) -> Result<(), QueryError> {
    match group.binary_search(&t) {
        Ok(_) => Err(error(word, "given twice")),
        Err(i) => {
            group.insert(i, t);
            Ok(())
        }
    }
}

/// Sets `slot` to the value `make` reads, or fails when `term` was already given (before reading).
fn once<T>(
    slot: &mut Option<T>,
    term: &str,
    make: impl FnOnce() -> Result<T, QueryError>,
) -> Result<(), QueryError> {
    if slot.is_some() {
        return Err(error(term, "given twice"));
    }
    *slot = Some(make()?);
    Ok(())
}

/// The value after `term`, or the hint when there is none.
fn value<'a>(toks: &mut Tokens<'a>, term: &str, hint: &str) -> Result<&'a str, QueryError> {
    toks.next().ok_or_else(|| error(term, hint))
}

/// Parses keyword `word` (given as `tok`) and its value into `q`.
fn keyword(q: &mut Query, tok: &str, word: &str, toks: &mut Tokens) -> Result<(), QueryError> {
    match word {
        "vl" => once(&mut q.vl, word, || vls(value(toks, word, VL_HINT)?)),
        "net" => once(&mut q.net, word, || net(value(toks, word, NET_HINT)?)),
        "sn" => once(&mut q.sn, word, || sn(value(toks, word, SN_HINT)?)),
        "t" => once(&mut q.t, word, || time(value(toks, word, T_HINT)?)),
        "len" => once(&mut q.len, word, || len(toks)),
        "warn" => once(&mut q.warn, word, || warn(toks)),
        _ => {
            let words: Vec<&str> = KEYWORDS
                .iter()
                .copied()
                .chain(TRAFFIC.iter().map(|(w, _)| *w))
                .collect();
            Err(error(
                tok,
                format!("unknown word; words: {}", words.join(", ")),
            ))
        }
    }
}

/// A decimal number of digits only (no sign, no `0x`).
fn num<T: std::str::FromStr>(s: &str) -> Option<T> {
    if !is_digits(s) {
        return None;
    }
    s.parse().ok()
}

fn vls(v: &str) -> Result<Vec<u16>, QueryError> {
    let mut out: Vec<u16> = v
        .split(',')
        .map(num)
        .collect::<Option<_>>()
        .ok_or_else(|| error("vl", VL_HINT))?;
    out.sort_unstable();
    out.dedup();
    Ok(out)
}

fn net(v: &str) -> Result<Net, QueryError> {
    v.parse().map_err(|_| error("net", NET_HINT))
}

/// An inclusive range `A..B` with `A <= B`, or one value as `(v, v)`.
fn range<T: std::str::FromStr + PartialOrd + Copy>(v: &str) -> Option<(T, T)> {
    match v.split_once("..") {
        Some((a, b)) => {
            let (a, b) = (num(a)?, num(b)?);
            (a <= b).then_some((a, b))
        }
        None => num(v).map(|n| (n, n)),
    }
}

fn sn(v: &str) -> Result<(u8, u8), QueryError> {
    range(v).ok_or_else(|| error("sn", SN_HINT))
}

/// A constructor of a `len` comparison.
type MakeLen = fn(u32) -> Len;

fn len(toks: &mut Tokens) -> Result<Len, QueryError> {
    let bad = || error("len", LEN_HINT);
    let first = value(toks, "len", LEN_HINT)?;
    let joined;
    let v = if matches!(first, ">" | "<" | ">=" | "<=") {
        joined = format!("{first}{}", value(toks, "len", LEN_HINT)?);
        joined.as_str()
    } else {
        first
    };
    let ops: [(&str, MakeLen); 4] = [
        (">=", Len::Ge),
        ("<=", Len::Le),
        (">", Len::Gt),
        ("<", Len::Lt),
    ];
    for (op, make) in ops {
        if let Some(n) = v.strip_prefix(op) {
            return num(n).map(make).ok_or_else(bad);
        }
    }
    match range(v).ok_or_else(bad)? {
        (a, b) if a == b && !v.contains("..") => Ok(Len::Eq(a)),
        (a, b) => Ok(Len::Range(a, b)),
    }
}

/// The keys after `warn`, or none when the next token is another term.
fn warn(toks: &mut Tokens) -> Result<Vec<WarningKind>, QueryError> {
    let Some(next) = toks.peek() else {
        return Ok(Vec::new());
    };
    let lower = next.to_ascii_lowercase();
    let is_key = |w: &str| FRAME_WARNINGS.iter().any(|k| k.key() == w);
    let other_term = KEYWORDS.contains(&lower.as_str())
        || TRAFFIC.iter().any(|(w, _)| *w == lower && !is_key(w));
    if other_term {
        return Ok(Vec::new());
    }
    toks.next();
    let mut out = Vec::new();
    for key in lower.split(',') {
        let Some(&k) = FRAME_WARNINGS.iter().find(|k| k.key() == key) else {
            let why = if WarningKind::ALL.iter().any(|k| k.key() == key) {
                format!("no frame carries {key}")
            } else {
                format!("unknown key {key}")
            };
            let keys: Vec<&str> = FRAME_WARNINGS.iter().map(|k| k.key()).collect();
            return Err(error(
                "warn",
                format!("{why}; frame warnings: {}", keys.join(", ")),
            ));
        };
        if !out.contains(&k) {
            out.push(k);
        }
    }
    out.sort_by_key(|k| FRAME_WARNINGS.iter().position(|f| f == k));
    Ok(out)
}

/// The text of a time without its unit, and the unit (`""` when none).
fn split_unit(s: &str) -> (&str, &str) {
    for u in ["ns", "us", "ms", "s"] {
        if let Some(n) = s.strip_suffix(u) {
            return (n, u);
        }
    }
    (s, "")
}

fn time(v: &str) -> Result<Time, QueryError> {
    let bad = |_| error("t", T_HINT);
    match v.split_once("..") {
        Some((a, b)) => {
            let shared;
            let a = match (split_unit(a).1, split_unit(b).1) {
                ("", u) if !u.is_empty() => {
                    shared = format!("{a}{u}");
                    shared.as_str()
                }
                _ => a,
            };
            let (a, b) = (parse_time(a).map_err(bad)?, parse_time(b).map_err(bad)?);
            if a > b {
                return Err(error("t", T_HINT));
            }
            Ok(Time::Range(a, b))
        }
        None => parse_time(v).map(Time::At).map_err(bad),
    }
}

/// Parses a time on the viewer's axis to ns: a number with a unit `ns`, `us`, `ms` or `s`, or a
/// bare number in ms (`10.25ms`, `250us`, `-5`, `−0.25`).
///
/// The number is an optional minus (`-` or U+2212), digits, and optionally `.` and digits; it is
/// read with [`parse_ms`]'s rules after the decimal point is shifted to ms, so it never goes
/// through `f64` and a fraction of a ns rounds half away from zero.
///
/// # Errors
///
/// A text naming the value when it is not of that form or does not fit in `i64` ns.
pub fn parse_time(s: &str) -> Result<i64, String> {
    let bad = || format!("`{s}` is not a time (e.g. 10ms, 250us or 1.5s)");
    let (number, unit) = split_unit(s);
    let (neg, whole, frac) = split_decimal(number).ok_or_else(bad)?;
    let (whole, frac) = match unit {
        "s" => {
            let frac = format!("{frac:0<3}");
            let (moved, rest) = frac.split_at(3);
            (format!("{whole}{moved}"), rest.to_owned())
        }
        "us" | "ns" => {
            let k = if unit == "us" { 3 } else { 6 };
            let padded = format!("{}{whole}", "0".repeat(k));
            let (w, moved) = padded.split_at(padded.len() - k);
            (w.to_owned(), format!("{moved}{frac}"))
        }
        _ => (whole.to_owned(), frac.to_owned()),
    };
    let sign = if neg { "-" } else { "" };
    let ms = if frac.is_empty() {
        format!("{sign}{whole}")
    } else {
        format!("{sign}{whole}.{frac}")
    };
    parse_ms(&ms).map_err(|_| format!("`{s}` is out of range"))
}

impl Query {
    /// The query `vlframes`: every VL frame.
    #[must_use]
    pub fn vl_frames() -> Self {
        Self {
            traffic: vec![Traffic::VlFrames],
            ..Self::default()
        }
    }

    /// Adds the terms `vl N` and `net A|B` of `view --vl/--net`.
    ///
    /// # Errors
    ///
    /// `vl: given twice` / `net: given twice` when the query already has that term.
    pub fn add_terms(&mut self, vl: Option<u16>, net: Option<Net>) -> Result<(), QueryError> {
        if vl.is_some() && self.vl.is_some() {
            return Err(error("vl", "given twice"));
        }
        if net.is_some() && self.net.is_some() {
            return Err(error("net", "given twice"));
        }
        if let Some(v) = vl {
            self.vl = Some(vec![v]);
        }
        if net.is_some() {
            self.net = net;
        }
        Ok(())
    }
}

/// `ns` in ms with the decimals it needs, negative with U+2212: `10.25ms`, `−5ms`.
fn fmt_ms(ns: i64) -> String {
    let sign = crate::text::sign(ns < 0);
    let a = ns.unsigned_abs();
    let (whole, frac) = (a / 1_000_000, a % 1_000_000);
    if frac == 0 {
        return format!("{sign}{whole}ms");
    }
    let frac = format!("{frac:06}");
    format!("{sign}{whole}.{}ms", frac.trim_end_matches('0'))
}

impl fmt::Display for Query {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut terms: Vec<String> = Vec::new();
        if let Some(v) = &self.vl {
            let list: Vec<String> = v.iter().map(u16::to_string).collect();
            terms.push(format!("vl {}", list.join(",")));
        }
        if let Some(n) = self.net {
            terms.push(format!("net {}", n.name()));
        }
        match self.sn {
            Some((a, b)) if a == b => terms.push(format!("sn {a}")),
            Some((a, b)) => terms.push(format!("sn {a}..{b}")),
            None => {}
        }
        match self.t {
            Some(Time::At(t)) => terms.push(format!("t {}", fmt_ms(t))),
            Some(Time::Range(a, b)) => terms.push(format!("t {}..{}", fmt_ms(a), fmt_ms(b))),
            None => {}
        }
        if let Some(l) = self.len {
            terms.push(match l {
                Len::Eq(v) => format!("len {v}"),
                Len::Gt(v) => format!("len >{v}"),
                Len::Lt(v) => format!("len <{v}"),
                Len::Ge(v) => format!("len >={v}"),
                Len::Le(v) => format!("len <={v}"),
                Len::Range(a, b) => format!("len {a}..{b}"),
            });
        }
        let bare_warn = self.warn.as_ref().is_some_and(Vec::is_empty);
        if let Some(w) = self.warn.as_ref().filter(|w| !w.is_empty()) {
            let keys: Vec<&str> = w.iter().map(|k| k.key()).collect();
            terms.push(format!("warn {}", keys.join(",")));
        }
        for t in &self.traffic {
            if let Some((w, _)) = TRAFFIC.iter().find(|(_, x)| x == t) {
                terms.push((*w).to_owned());
            }
        }
        // last: a bare `warn` before `other` or `unparsed` would read them as its keys
        if bare_warn {
            terms.push("warn".into());
        }
        f.write_str(&terms.join(" "))
    }
}

#[cfg(test)]
mod tests;
