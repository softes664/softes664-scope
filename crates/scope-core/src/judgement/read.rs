// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The strict reader of a result file: a file that is not whole or has a line of no known form gives
//! nothing.

use std::collections::BTreeSet;
use std::fmt;
use std::str;

use super::dictionary::Dictionary;
use super::lines::{self, Detail, option_net, roles, whole};
use super::placement::{Fits, Pair, Placement};
use super::{FORM, Judgement, Kind, Place, Reasons, Role, RunKind, Verdict};

/// Why a file is no result to show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadError {
    /// It does not begin as a result file.
    NotAResult,
    /// It does not end with a verdict: it was not written to its end.
    Cut,
    /// The line of this number, from 1, is not of the form, or does not belong there.
    Line(usize),
}

impl fmt::Display for ReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotAResult => write!(f, "is no result file of the analyzer"),
            Self::Cut => write!(f, "has no last line: it was not written to its end"),
            Self::Line(n) => write!(f, "line {n} is not of the form"),
        }
    }
}

impl std::error::Error for ReadError {}

/// Reads the result file `text`; its codes are looked up in `dictionary`.
///
/// Of a file with a higher form number than [`FORM`] only the first line, the sums, the network and the
/// last line are read.
///
/// # Errors
/// [`ReadError`]: nothing of the file is to be used.
pub fn read(text: &[u8], dictionary: &Dictionary) -> Result<Judgement, ReadError> {
    let (first, rest) = split_line(text).ok_or(ReadError::NotAResult)?;
    let (form, dictionary_version) = first_line(first).ok_or(ReadError::NotAResult)?;
    let (rest, last) = split_last(rest).ok_or(ReadError::Cut)?;
    let verdict = verdict(last).ok_or(ReadError::Cut)?;
    if String::from_utf8_lossy(last).chars().any(char::is_control) {
        return Err(ReadError::Line(text.split(|&b| b == b'\n').count() - 1));
    }
    let mut lines = Lines { rest, n: 1 };
    let (run, sums) = sums(&mut lines)?;
    let mut judgement = Judgement {
        form,
        dictionary_version,
        run,
        net: None,
        tool: None,
        sums,
        verdict,
        reasons: None,
        placement: None,
        pairs: Vec::new(),
    };
    if form == FORM {
        body(&mut lines, dictionary, &mut judgement)?;
    } else if run == RunKind::OneCapture {
        judgement.net = net_of_higher_form(lines.rest);
    }
    Ok(judgement)
}

/// The first line of `text` without its line feed, and what follows; `None` without a line feed.
fn split_line(text: &[u8]) -> Option<(&[u8], &[u8])> {
    let at = text.iter().position(|&b| b == b'\n')?;
    Some((text.get(..at)?, text.get(at + 1..)?))
}

/// What stands before the last line of `text`, and that line without its line feed.
fn split_last(text: &[u8]) -> Option<(&[u8], &[u8])> {
    let text = text.strip_suffix(b"\n")?;
    let at = text.iter().rposition(|&b| b == b'\n').map_or(0, |i| i + 1);
    Some(text.split_at(at))
}

/// Number of the form and version of the dictionary of the first line `line`.
fn first_line(line: &[u8]) -> Option<(u32, u32)> {
    let numbers = str::from_utf8(line).ok()?;
    let numbers = numbers.strip_prefix("softes664-result/")?;
    let (form, version) = numbers.split_once(" reasons=")?;
    let positive = |w| whole(w).filter(|&n| n > 0);
    positive(form).zip(positive(version))
}

fn verdict(line: &[u8]) -> Option<Verdict> {
    let line = str::from_utf8(line).ok()?;
    match line {
        "PASS" => Some(Verdict::Pass),
        "FAIL" => Some(Verdict::Fail),
        _ => {
            let cause = line.strip_prefix("ERROR ").filter(|c| !c.is_empty())?;
            Some(Verdict::Error(cause.to_owned()))
        }
    }
}

/// The lines between the first and the last one, with the number of the one read last.
struct Lines<'a> {
    rest: &'a [u8],
    n: usize,
}

impl<'a> Lines<'a> {
    /// The next line: UTF-8 without a control character.
    fn next(&mut self) -> Result<Option<&'a str>, ReadError> {
        if self.rest.is_empty() {
            return Ok(None);
        }
        self.n += 1;
        let (line, rest) = split_line(self.rest).ok_or(self.wrong())?;
        self.rest = rest;
        let line = str::from_utf8(line).map_err(|_| self.wrong())?;
        if line.chars().any(char::is_control) {
            return Err(self.wrong());
        }
        Ok(Some(line))
    }

    /// The line read last is wrong.
    fn wrong(&self) -> ReadError {
        ReadError::Line(self.n)
    }
}

type Sums = Vec<(Role, Option<[u8; 32]>)>;

/// The lines `sha256`: the roles of one kind of run, each once and in order.
fn sums(lines: &mut Lines) -> Result<(RunKind, Sums), ReadError> {
    let mut out: Sums = Vec::new();
    let mut run = RunKind::OneCapture;
    loop {
        let line = lines.next()?.ok_or(ReadError::Line(lines.n + 1))?;
        let (role, sum) = sum_line(line).ok_or(lines.wrong())?;
        if role == Role::CaptureA {
            run = RunKind::Comparison;
        }
        if roles(run).get(out.len()) != Some(&role) {
            return Err(lines.wrong());
        }
        out.push((role, sum));
        if out.len() == roles(run).len() {
            return Ok((run, out));
        }
    }
}

fn sum_line(line: &str) -> Option<(Role, Option<[u8; 32]>)> {
    let (role, sum) = line.strip_prefix("sha256 ")?.split_once(' ')?;
    let role = Role::of(role)?;
    if sum == "none" {
        return Some((role, None));
    }
    let mut out = [0; 32];
    let bytes = sum.as_bytes();
    let digit = |b: u8| match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        _ => None,
    };
    if bytes.len() != 64 {
        return None;
    }
    let (pairs, _) = bytes.as_chunks::<2>();
    for (byte, &[high, low]) in out.iter_mut().zip(pairs) {
        *byte = digit(high)? << 4 | digit(low)?;
    }
    Some((role, Some(out)))
}

/// The network that the lines `rest` of a file of a higher form name: by one line `option net=`.
fn net_of_higher_form(rest: &[u8]) -> Option<crate::frame::Net> {
    let mut nets = rest
        .split(|&b| b == b'\n')
        .filter(|l| l.starts_with(b"option net="));
    let net = option_net(str::from_utf8(nets.next()?).ok()?)?;
    nets.next().is_none().then_some(net)
}

/// Reads the text answer and the detail lines of a file of [`FORM`] into `judgement`.
fn body(
    lines: &mut Lines,
    dictionary: &Dictionary,
    judgement: &mut Judgement,
) -> Result<(), ReadError> {
    let first = lines.next()?.ok_or(ReadError::Line(lines.n + 1))?;
    let tool = first.strip_prefix("tool ").ok_or(lines.wrong())?;
    judgement.tool = Some(tool.to_owned());
    let mut line = lines.next()?;
    while let Some(text) = line.filter(|l| is_text(l)) {
        if text.starts_with("option net=") {
            let net = option_net(text).filter(|_| judgement.run == RunKind::OneCapture);
            if net.is_none() || judgement.net.is_some() {
                return Err(lines.wrong());
            }
            judgement.net = net;
        }
        line = lines.next()?;
    }
    if judgement.run == RunKind::OneCapture && judgement.net.is_none() {
        // the first line that is no text line, or the last line of the file
        return Err(ReadError::Line(lines.n + usize::from(line.is_none())));
    }
    let mut details = Details::new(judgement.run);
    while let Some(text) = line {
        details
            .take(text, lines.n, dictionary)
            .ok_or(lines.wrong())?;
        line = lines.next()?;
    }
    details.check_end(&judgement.verdict, lines.n + 1)?;
    judgement.reasons = Some(details.reasons);
    judgement.placement = details.placement;
    judgement.pairs = details.pairs;
    Ok(())
}

/// Whether `line` is one of the text answer behind its first line.
fn is_text(line: &str) -> bool {
    let word = line.split_once(' ').map(|(word, _)| word);
    matches!(word, Some("option" | "input" | "FAIL" | "value"))
}

/// A detail line that another one asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Due {
    Part,
    Section,
}

/// The detail lines as they are read.
struct Details {
    run: RunKind,
    /// How many there are.
    n: usize,
    /// What the next one has to be: a `part` behind the placement that has one, a `section` behind a part.
    due: Option<Due>,
    /// Lines `frame` and `stray` that the last part still has to have; `None` before the first part.
    frames_due: Option<u32>,
    /// As in [`Judgement`].
    placement: Option<Placement>,
    pairs: Vec<Pair>,
    reasons: Reasons,
    /// The VLs of the reasons, to find one that comes twice.
    vls: BTreeSet<u16>,
    /// The line of the first reason of each kind.
    kinds: [Option<usize>; 3],
}

impl Details {
    fn new(run: RunKind) -> Self {
        Self {
            run,
            n: 0,
            due: None,
            frames_due: None,
            placement: None,
            pairs: Vec::new(),
            reasons: Reasons::default(),
            vls: BTreeSet::new(),
            kinds: [None; 3],
        }
    }

    /// Takes the line `text` of the number `line`; `None` when it is wrong or does not belong here.
    fn take(&mut self, text: &str, line: usize, dictionary: &Dictionary) -> Option<()> {
        self.n += 1;
        if text.starts_with("reason ") {
            return self.reason(text, line, dictionary);
        }
        let detail = lines::detail(text)?;
        let first = self.n == 1;
        let compared = matches!(detail, Detail::Pair(_) | Detail::Single);
        let of_run = compared == (self.run == RunKind::Comparison);
        let this = match detail {
            Detail::Part { .. } => Some(Due::Part),
            Detail::Section => Some(Due::Section),
            _ => None,
        };
        let asked = self.due.take().is_none_or(|due| this == Some(due));
        let in_order = match detail {
            Detail::Placement(fits) => {
                let part = matches!(fits, Fits::Yes | Fits::Several);
                self.due = part.then_some(Due::Part);
                first
            }
            Detail::Pair(_) | Detail::Single => true,
            Detail::Part { frames, .. } => {
                self.due = Some(Due::Section);
                let whole = self.frames_due.replace(frames).unwrap_or(0) == 0;
                whole && !first
            }
            Detail::Section => self.frames_due.is_some(),
            // before the first part it belongs to none
            Detail::Stray if self.frames_due.is_none() => !first,
            Detail::Frame(_) | Detail::Stray => {
                let left = self.frames_due.and_then(|n| n.checked_sub(1));
                self.frames_due = left;
                left.is_some()
            }
            Detail::Unplaced(_) | Detail::Lost => !first,
        };
        // the reasons come last
        (of_run && in_order && asked && self.reasons.list.is_empty()).then_some(())?;
        self.keep(detail);
        Some(())
    }

    /// Keeps what `detail`, a line in its place, tells of the frames.
    fn keep(&mut self, detail: Detail) {
        match detail {
            Detail::Placement(fits) => {
                self.placement = Some(Placement {
                    fits,
                    openings: None,
                    frames: Vec::new(),
                    unplaced: Vec::new(),
                });
            }
            // each part counts its periods from 0: the places of two do not go together
            Detail::Part { openings, .. } => {
                self.placement.take_if(|p| p.openings.is_some());
                if let Some(placement) = &mut self.placement {
                    placement.openings = Some(openings);
                }
            }
            Detail::Frame(frame) => {
                if let Some(placement) = &mut self.placement {
                    placement.frames.push(frame);
                }
            }
            Detail::Unplaced(record) => {
                if let Some(placement) = &mut self.placement {
                    placement.unplaced.push(record);
                }
            }
            Detail::Pair(pair) => self.pairs.push(pair),
            Detail::Section | Detail::Stray | Detail::Lost | Detail::Single => {}
        }
    }

    fn reason(&mut self, text: &str, line: usize, dictionary: &Dictionary) -> Option<()> {
        let reason = lines::reason(text, self.run, dictionary)?;
        // a run on one capture tells its placement first, unless a file has a defect
        let placed = self.run == RunKind::Comparison || self.n > 1;
        (placed || reason.kind == Kind::InputError).then_some(())?;
        if let Some(last) = self.reasons.list.last() {
            let code = self.reasons.code(last);
            let after = match (last.place, reason.place) {
                (a, b) if a == b => code < text.get(reason.code.clone())?,
                // in the order of the table, which this reader does not know
                (Place::Vl(_), Place::Vl(vl)) => !self.vls.contains(&vl),
                (a, b) => a < b,
            };
            after.then_some(())?;
        }
        if let Place::Vl(vl) = reason.place {
            self.vls.insert(vl);
        }
        self.kinds[reason.kind as usize].get_or_insert(line);
        self.reasons.push(text, &reason);
        Some(())
    }

    /// Whether all lines fit together and to `verdict`, which stands on the line `last`.
    fn check_end(&self, verdict: &Verdict, last: usize) -> Result<(), ReadError> {
        let [failure, not_judged, input_error] = self.kinds;
        let first_reason = [failure, not_judged, input_error]
            .into_iter()
            .flatten()
            .min();
        let wrong = match verdict {
            Verdict::Pass => first_reason,
            Verdict::Fail => input_error.or(failure.is_none().then_some(last)),
            Verdict::Error(_) => failure.or(first_reason.is_none().then_some(last)),
        };
        // a defect of a file is all there is to tell
        let alone = input_error.filter(|_| self.n > 1);
        let unfinished = self.due.is_some() || self.frames_due.is_some_and(|n| n > 0);
        let missing = unfinished || (self.run == RunKind::OneCapture && self.n == 0);
        match wrong.or(alone).or(missing.then_some(last)) {
            Some(line) => Err(ReadError::Line(line)),
            None => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests;
