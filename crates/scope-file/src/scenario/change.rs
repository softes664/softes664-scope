// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The scenario file of the traffic generator: [`Changes::read`] takes one, [`generate`] makes the
//! traffic of a table with its changes and the list of the frames they changed.
//!
//! ```toml
//! format = 1
//! title = "Copy on B 3 ms late"  # may be left out
//!
//! [[change]]
//! kind = "shift"
//! net = "B"          # "A", "B" or "both"
//! vl = 17            # vl_id of the table
//! nth = 20           # place among the frames of the VL on that network, from 0
//! count = 1          # 1 when left out; "rest": to the last frame of the VL
//! ns = 3_000_000
//! ```
//!
//! `nth` and every time in the file mean the traffic without the changes. A frame is named by one
//! change alone, but for the pairs whose order does not matter ([`go_together`]).

use std::collections::BTreeMap;
use std::fmt;
use std::ops::Range;

use scope_core::frame::Net;
use scope_core::table::{DIR_TX, Table};

use super::faults::{self, Nets};
use super::{Cause, Change, Named, Planned, ScenarioError, Touched, Work, moves, vl_index};
use crate::synth::{Data, next_sn};
use crate::traffic;

mod read;

/// The latest time of a frame, ns.
const LATEST_NS: i64 = traffic::LATEST_NS.cast_signed();

/// Why a scenario file is refused, or gives no traffic for a table; its text is one line, which
/// begins with `change N: ` when a change is at fault.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangeError {
    /// Place of the change in the file, from 1; `None` for the file itself and for a fault of the
    /// traffic that no change brought in.
    pub change: Option<usize>,
    /// What is wrong.
    text: String,
}

impl ChangeError {
    /// An error of no change.
    fn of_file(text: impl fmt::Display) -> Self {
        Self {
            change: None,
            text: text.to_string(),
        }
    }

    /// An error of the change at `index`, from 0.
    fn of_change(index: usize, text: impl fmt::Display) -> Self {
        Self {
            change: Some(index + 1),
            ..Self::of_file(text)
        }
    }
}

impl From<ScenarioError> for ChangeError {
    fn from(e: ScenarioError) -> Self {
        match e {
            ScenarioError::Fault { fault, cause } => Self::of_change(fault, cause),
            e => Self::of_file(e),
        }
    }
}

impl fmt::Display for ChangeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(n) = self.change {
            write!(f, "change {n}: ")?;
        }
        // a message of the TOML reader may have several lines
        f.write_str(&self.text.replace(char::is_control, " "))
    }
}

impl std::error::Error for ChangeError {}

/// The changes of a scenario file, in the order of the file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Changes(Vec<Edit>);

/// One change.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Edit {
    /// Its kind, as the file names it.
    kind: String,
    what: What,
}

/// What a change names, and what it does to it.
#[derive(Debug, Clone, PartialEq, Eq)]
enum What {
    /// Frames of a VL.
    Frames(Place, How),
    /// Leaves out the frames of a time.
    Silent { net: Nets, from_ns: i64, to_ns: i64 },
    /// The End System restarts.
    Restart {
        at_ns: i64,
        gap_ns: i64,
        /// `lost_net` and `lost`.
        lost: (Option<Net>, Option<u32>),
    },
}

impl What {
    /// Whether it puts a frame at another time.
    fn moves(&self) -> bool {
        matches!(self, Self::Frames(_, How::Shift(_) | How::Repeat(_)))
    }
}

/// Frames of a VL on its networks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Place {
    net: Nets,
    vl: u16,
    nth: u32,
    /// `None` is `"rest"`.
    count: Option<u32>,
}

/// What is done to the frames of a VL.
#[derive(Debug, Clone, PartialEq, Eq)]
enum How {
    Drop,
    /// Later by these ns.
    Shift(i64),
    /// A second time, these ns later.
    Repeat(i64),
    /// This number and counting on.
    Sn(u8),
    Bytes {
        /// As many places as `hex` has bytes.
        places: Range<usize>,
        hex: Vec<u8>,
        keep_checksum: bool,
    },
    /// To these bytes without FCS.
    Length(u16),
    FcsBad,
    /// The messages get these bytes.
    Message(u16),
}

impl Changes {
    /// Reads the bytes of a scenario file: its form and the ranges of its values, without a table.
    ///
    /// # Errors
    /// A [`ChangeError`] for a file that is no TOML (it names the line), another `format`, a key or
    /// kind that the file cannot have, a value missing or out of its range, a file without a change
    /// and a `restart` beside another change.
    pub fn read(file: &[u8]) -> Result<Self, ChangeError> {
        let text = std::str::from_utf8(file)
            .map_err(|_| ChangeError::of_file("the scenario file is no UTF-8 text"))?;
        let fields: toml::Table = toml::from_str(text).map_err(|e| {
            let before = e.span().and_then(|span| text.get(..span.start));
            let line = before.map_or(1, |b| b.split('\n').count());
            ChangeError::of_file(format!("line {line}: {}", e.message()))
        })?;
        let list = read::changes_of(read::Fields(fields)).map_err(ChangeError::of_file)?;
        let mut edits = Vec::with_capacity(list.len());
        for (i, v) in list.into_iter().enumerate() {
            edits.push(read::edit(v).map_err(|text| ChangeError::of_change(i, text))?);
        }
        let is_restart = |e: &Edit| matches!(e.what, What::Restart { .. });
        if edits.len() > 1
            && let Some(i) = edits.iter().position(is_restart)
        {
            let other = if i == 0 { 2 } else { 1 };
            let text = format!("a restart goes with no other change, and change {other} is one");
            return Err(ChangeError::of_change(i, text));
        }
        Ok(Self(edits))
    }
}

/// The traffic of a table, with or without changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Generated {
    /// The frames of network A in the order they are sent, then those of B; no time is below 0 or
    /// above [`traffic::LATEST_NS`].
    pub planned: Vec<Planned>,
    /// The list of the changed frames, a line each: place of the change in the file, its kind, `net`,
    /// `vl`, `sn` and `t_ns`; empty without changes.
    pub list: String,
}

/// Makes the traffic of `periods` schedule periods of `table`, its messages numbered
/// ([`Data::Numbered`]), with `changes` applied to it.
///
/// `table` is one whose form and rules hold (`scope_decode::table::decode`,
/// `scope_decode::rules::rules`).
///
/// # Errors
/// A [`ChangeError`] for a change that does not fit the traffic: a VL, network or frame that is not
/// there, a value out of its range, no frame touched, two changes that do not go together on a frame,
/// a time above [`traffic::LATEST_NS`]; for frames that overlap on the wire; and for more `periods`
/// than its frames can be numbered in.
pub fn generate(
    table: &Table,
    periods: u32,
    changes: Option<&Changes>,
) -> Result<Generated, ChangeError> {
    let edits = changes.map_or(&[][..], |c| &c.0);
    // frames and messages are numbered in a `u32`, and a restart sends every period once more
    let twice = (table.tx_entries().count() as u64).saturating_mul(2);
    let most = u64::from(u32::MAX).checked_div(twice);
    if let Some(most) = most.filter(|&most| u64::from(periods) > most) {
        return Err(ChangeError::of_file(format!(
            "{periods} periods are too many for its schedule, at most {most}"
        )));
    }
    let mut w = Work::new(table.clone(), periods, Data::Numbered)?;
    // before any change, so that a fault of the table is told as one, whatever the changes do
    w.keep_apart()?;
    let mut lines = match edits {
        [] => Vec::new(),
        &[
            Edit {
                what:
                    What::Restart {
                        at_ns,
                        gap_ns,
                        lost,
                    },
                ..
            },
        ] => restart(&mut w, at_ns, gap_ns, lost)?,
        _ => change_frames(&mut w, edits)?,
    };
    w.put_in_order().map_err(|e| ChangeError {
        change: at_fault(&e, edits, &lines),
        ..ChangeError::of_file(e)
    })?;
    lines.sort_by_key(|l| (l.index, l.net, l.t_ns));
    Ok(Generated {
        planned: w.frames,
        list: lines.iter().map(|l| l.text(edits)).collect(),
    })
}

/// A line of the list: a frame as it is in the end.
#[derive(Debug, Clone, Copy)]
struct Line {
    /// Index of the change.
    index: usize,
    net: Net,
    vl: u16,
    sn: u8,
    t_ns: i64,
    /// Whether the frame has more bytes than without the changes.
    longer: bool,
}

impl Line {
    /// The line of `p` for the change at `index`; `len` bytes has the frame without the changes.
    fn new(index: usize, p: &Planned, len: usize) -> Self {
        Self {
            index,
            net: p.net,
            vl: p.vl,
            sn: p.sn(),
            t_ns: p.t_ns,
            longer: p.bytes.len() > len,
        }
    }

    /// The line as the list has it, its line feed too.
    fn text(&self, edits: &[Edit]) -> String {
        let Self {
            index,
            net,
            vl,
            sn,
            t_ns,
            ..
        } = *self;
        let (n, kind, net) = (index + 1, &edits[index].kind, net.name());
        format!("{n} {kind} net={net} vl={vl} sn={sn} t_ns={t_ns}\n")
    }
}

/// The place in the file of the first change that brought in the overlap `e`: it moved or repeated one
/// of the two frames, or made the first one longer. `None` for another error.
fn at_fault(e: &ScenarioError, edits: &[Edit], lines: &[Line]) -> Option<usize> {
    let &ScenarioError::Overlap { net, first, next } = e else {
        return None;
    };
    if let [
        Edit {
            what: What::Restart { .. },
            ..
        },
    ] = edits
    {
        return Some(1);
    }
    let brings = |l: &&Line| {
        let of = |f: Named| (net, f.vl, f.t_ns) == (l.net, l.vl, l.t_ns);
        (edits[l.index].what.moves() && (of(first) || of(next))) || (l.longer && of(first))
    };
    lines.iter().filter(brings).map(|l| l.index + 1).min()
}

/// Applies a `restart`; the lines are of the frames left out.
fn restart(
    w: &mut Work,
    at_ns: i64,
    gap_ns: i64,
    lost: (Option<Net>, Option<u32>),
) -> Result<Vec<Line>, ChangeError> {
    moves::restart(w, at_ns, gap_ns, lost)?;
    if w.touched.iter().any(|t| t.t_ns > LATEST_NS) {
        return Err(ChangeError::of_change(0, too_late("gap_ns")));
    }
    let gone = w.touched.iter().filter(|t| t.change == Change::Removed);
    let line = |&Touched {
                    net, vl, sn, t_ns, ..
                }: &Touched| Line {
        index: 0,
        net,
        vl,
        sn,
        t_ns,
        longer: false,
    };
    Ok(gone.map(line).collect())
}

/// That `field` puts a frame past the latest time.
fn too_late(field: &str) -> String {
    format!("{field} puts a frame later than {LATEST_NS} ns")
}

/// Applies `edits`, none of them a `restart`: finds the frames of each, judges the pairs, changes the
/// frames and takes out those left out. The lines are not in order yet.
fn change_frames(w: &mut Work, edits: &[Edit]) -> Result<Vec<Line>, ChangeError> {
    let named = named_frames(w, edits)?;
    let mut gone = vec![false; w.frames.len()];
    let lens: Vec<usize> = w.frames.iter().map(|p| p.bytes.len()).collect();
    let mut told = Vec::with_capacity(edits.len());
    for (i, (edit, frames)) in edits.iter().zip(named).enumerate() {
        let applied = apply(w, &edit.what, frames, &mut gone);
        told.push(applied.map_err(|text| ChangeError::of_change(i, text))?);
    }
    let of_edit = |(i, frames): (usize, &Vec<usize>)| -> Vec<Line> {
        let frames = frames.iter();
        frames
            .map(|&frame| {
                let p = &w.frames[frame];
                // the second frame of a `repeat` is as long as the first
                Line::new(i, p, lens.get(frame).copied().unwrap_or(p.bytes.len()))
            })
            .collect()
    };
    let lines: Vec<Line> = told.iter().enumerate().flat_map(of_edit).collect();
    none_moved_into_silence(edits, &lines)?;
    // the second frames of a `repeat` lie behind those that may be left out
    let mut gone = gone.into_iter();
    w.frames.retain(|_| gone.next() != Some(true));
    Ok(lines)
}

/// The indices in `w.frames` of the frames that each of `edits` names, all before any is changed.
/// Two changes that do not go together on a frame are an error.
fn named_frames(w: &Work, edits: &[Edit]) -> Result<Vec<Vec<usize>>, ChangeError> {
    let index = Index::new(w);
    // the changes that name each frame
    let mut on: Vec<Vec<usize>> = vec![Vec::new(); w.frames.len()];
    let mut out = Vec::with_capacity(edits.len());
    for (i, edit) in edits.iter().enumerate() {
        let refuse = |text| ChangeError::of_change(i, text);
        let frames = index.named_by(&edit.what).map_err(refuse)?;
        for &frame in &frames {
            let mut others = on[frame].iter();
            if let Some(&other) = others.find(|&&o| !go_together(&edits[o].what, &edit.what)) {
                let p = &w.frames[frame];
                return Err(refuse(format!(
                    "{} does not go together with {} of change {} on network {}, {}",
                    edit.kind,
                    edits[other].kind,
                    other + 1,
                    p.net.name(),
                    Named::from(p)
                )));
            }
            on[frame].push(i);
        }
        out.push(frames);
    }
    Ok(out)
}

/// Whether two changes may name one frame: one moves it and the other changes what is in it, or both
/// write bytes, in other places and with the same `keep_checksum`. Their order does not matter then.
fn go_together(a: &What, b: &What) -> bool {
    let (What::Frames(_, a), What::Frames(_, b)) = (a, b) else {
        return false;
    };
    let is_inside = |h: &How| !matches!(h, How::Drop | How::Shift(_) | How::Repeat(_));
    match (a, b) {
        (How::Shift(_), other) | (other, How::Shift(_)) => is_inside(other),
        (
            How::Bytes {
                places: a,
                keep_checksum: keep_a,
                ..
            },
            How::Bytes {
                places: b,
                keep_checksum: keep_b,
                ..
            },
        ) => keep_a == keep_b && (a.end <= b.start || b.end <= a.start),
        _ => false,
    }
}

/// The frames of the traffic without the changes, by what a change names.
struct Index<'a> {
    w: &'a Work,
    /// The frames of a VL on a network, by their `nth`.
    of_vl: BTreeMap<(Net, u16), Vec<usize>>,
    /// The frames of a message on a network, by its VL, its port and its number.
    of_message: BTreeMap<(Net, u16, Option<usize>, u32), Vec<usize>>,
}

impl<'a> Index<'a> {
    /// The frames of `w`, a schedule nothing was changed in.
    fn new(w: &'a Work) -> Self {
        let mut of_vl: BTreeMap<_, Vec<usize>> = BTreeMap::new();
        let mut of_message: BTreeMap<_, Vec<usize>> = BTreeMap::new();
        for (i, p) in w.frames.iter().enumerate() {
            of_vl.entry((p.net, p.vl)).or_default().push(i);
            let message = (p.net, p.vl, p.message.port, p.message.n);
            of_message.entry(message).or_default().push(i);
        }
        Self {
            w,
            of_vl,
            of_message,
        }
    }

    /// The indices of the frames that `what` names, one at least.
    fn named_by(&self, what: &What) -> Result<Vec<usize>, String> {
        match *what {
            What::Frames(place, How::Message(len)) => self.messages(place, len),
            What::Frames(place, _) => self.range(place),
            What::Silent {
                net,
                from_ns,
                to_ns,
            } => self.in_time(net, from_ns, to_ns),
            // it stands alone and is not resolved here
            What::Restart { .. } => Ok(Vec::new()),
        }
    }

    /// The frames of `place` on each of its networks.
    fn range(&self, place: Place) -> Result<Vec<usize>, String> {
        let Place {
            net,
            vl,
            nth,
            count,
        } = place;
        let mut vls = self.w.parsed.vls.iter();
        let networks = vls
            .find(|v| v.vl_id == vl && v.dir == DIR_TX)
            .map(|v| v.networks)
            .ok_or_else(|| format!("VL {vl} is no transmit VL of the table"))?;
        let mut out = Vec::new();
        for &net in net.list() {
            if networks & net.bit() == 0 {
                return Err(format!("VL {vl} is not sent on network {}", net.name()));
            }
            let of_vl = self.of_vl.get(&(net, vl)).map_or(&[][..], Vec::as_slice);
            let first = nth as usize;
            let end = match count {
                Some(count) => first.saturating_add(count as usize),
                None => of_vl.len().max(first.saturating_add(1)),
            };
            let frames = of_vl.get(first..end).ok_or_else(|| {
                let nth = u32::try_from(of_vl.len()).map_or(nth, |n| n.max(nth));
                Cause::NoFrame { net, vl, nth }.to_string()
            })?;
            out.extend(frames);
        }
        Ok(out)
    }

    /// The frames of the messages that begin in `place`, which are to have `len` bytes.
    fn messages(&self, place: Place, len: u16) -> Result<Vec<usize>, String> {
        let (frames, table) = (&self.w.frames, &self.w.parsed);
        let range = self.range(place)?;
        let Place { net, vl, nth, .. } = place;
        let vl_index = vl_index(table, vl).ok_or_else(|| Cause::NoVl { vl }.to_string())?;
        let mut others = [Net::A, Net::B].iter().filter(|n| !net.list().contains(n));
        if others.any(|n| self.of_vl.contains_key(&(*n, vl))) {
            return Err(format!(
                "a message is changed on every network of its VL: VL {vl} needs net = \"both\""
            ));
        }
        let mut out = Vec::new();
        for p in range.iter().map(|&i| &frames[i]) {
            if p.message.at != 0 {
                if p.nth == Some(nth) {
                    return Err(Cause::NoMessage {
                        net: p.net,
                        vl,
                        nth,
                    }
                    .to_string());
                }
                continue;
            }
            faults::same_frames(table, vl_index, p.message.port, len).map_err(|c| c.to_string())?;
            let message = (p.net, vl, p.message.port, p.message.n);
            out.extend(self.of_message.get(&message).into_iter().flatten());
        }
        Ok(out)
    }

    /// The frames of `nets` that start at or after `from_ns` and before `to_ns`.
    fn in_time(&self, nets: Nets, from_ns: i64, to_ns: i64) -> Result<Vec<usize>, String> {
        let vls = &self.w.parsed.vls;
        let mut nets_named = nets.list().iter();
        if let Some(net) = nets_named.find(|n| !vls.iter().any(|v| v.transmits_on(n.bit()))) {
            return Err(format!("no VL is sent on network {}", net.name()));
        }
        let end_ns = self.w.end_ns;
        if to_ns > end_ns {
            return Err(format!(
                "to_ns = {to_ns}, expected at most {end_ns}, the end of the last period"
            ));
        }
        // nothing was moved, so the frames of both networks are in the order of their times
        let before = |t_ns| self.w.frames.partition_point(|p| p.t_ns < t_ns);
        let in_time = before(from_ns)..before(to_ns);
        let of_nets = |&i: &usize| nets.list().contains(&self.w.frames[i].net);
        let out: Vec<usize> = in_time.filter(of_nets).collect();
        if out.is_empty() {
            return Err("no frame starts in its time".into());
        }
        Ok(out)
    }
}

/// Does `what` to `frames`, the ones it names, and marks in `gone` those it leaves out. Gives the
/// frames that the list tells: these, or the second ones of a `repeat`.
fn apply(
    w: &mut Work,
    what: &What,
    frames: Vec<usize>,
    gone: &mut [bool],
) -> Result<Vec<usize>, String> {
    let What::Frames(place, how) = what else {
        for &i in &frames {
            gone[i] = true;
        }
        return Ok(frames);
    };
    let vl = place.vl;
    let vl_index = vl_index(&w.parsed, vl).ok_or_else(|| Cause::NoVl { vl }.to_string())?;
    let first_second = w.frames.len();
    // the network of the frame before and its new number
    let mut before: Option<(Net, u8)> = None;
    for &i in &frames {
        let p = &mut w.frames[i];
        let done = match how {
            How::Drop => {
                gone[i] = true;
                Ok(())
            }
            How::Shift(ns) => {
                p.t_ns = later(p.t_ns, *ns)?;
                Ok(())
            }
            How::Repeat(ns) => {
                let second = Planned {
                    t_ns: later(p.t_ns, *ns)?,
                    nth: None,
                    due_ns: None,
                    ..p.clone()
                };
                w.frames.push(second);
                Ok(())
            }
            How::Sn(value) => {
                let sn = match before {
                    Some((net, sn)) if net == p.net => next_sn(sn),
                    _ => *value,
                };
                faults::set_sn(p, sn);
                before = Some((p.net, sn));
                Ok(())
            }
            How::Bytes {
                places,
                hex,
                keep_checksum,
            } => faults::write_bytes(p, places, hex, *keep_checksum),
            How::Length(len) => {
                // The catalogue leaves the old number among the bytes added, as its frames were
                // played on the bench; here all of them are zero.
                let sn = p.sn();
                faults::set_sn(p, 0);
                let done = faults::set_length(p, *len);
                faults::set_sn(p, sn);
                done
            }
            How::FcsBad => {
                p.bad_fcs = true;
                Ok(())
            }
            How::Message(len) => {
                faults::set_message(p, &w.parsed, vl_index, *len, w.data);
                Ok(())
            }
        };
        done.map_err(|cause: Cause| cause.to_string())?;
    }
    if matches!(how, How::Repeat(_)) {
        return Ok((first_second..w.frames.len()).collect());
    }
    Ok(frames)
}

/// The time `ns` after `t_ns`.
fn later(t_ns: i64, ns: i64) -> Result<i64, String> {
    let t_ns = t_ns.saturating_add(ns);
    if t_ns > LATEST_NS {
        return Err(too_late("ns"));
    }
    Ok(t_ns)
}

/// Checks that no `shift` or `repeat` of `edits` put a frame, by its line, into the time of a `silent`.
fn none_moved_into_silence(edits: &[Edit], lines: &[Line]) -> Result<(), ChangeError> {
    let moved = lines.iter().filter(|l| edits[l.index].what.moves());
    let moved: Vec<&Line> = moved.collect();
    for (silent, edit) in edits.iter().enumerate() {
        let What::Silent {
            net,
            from_ns,
            to_ns,
        } = edit.what
        else {
            continue;
        };
        for l in &moved {
            if net.list().contains(&l.net) && (from_ns..to_ns).contains(&l.t_ns) {
                let kind = &edits[l.index].kind;
                let text = format!(
                    "{kind} puts a frame of VL {} on network {} at {} ns, into the time of change {}, \
                     silent",
                    l.vl,
                    l.net.name(),
                    l.t_ns,
                    silent + 1
                );
                return Err(ChangeError::of_change(l.index, text));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
