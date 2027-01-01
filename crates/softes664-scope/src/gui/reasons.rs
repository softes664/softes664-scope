// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The reasons of the analyzer as a list: a line per kind of fault, the most frequent first, its places
//! below it when it is opened, or the faults alone in the order of time; and the texts of a place and of the values. A row is made when it is
//! asked for, so a long list costs nothing to draw. No painting.

use std::cmp::Reverse;
use std::collections::BTreeSet;
use std::ops::Range;

use scope_core::frame::fmt_vl;
use scope_core::judgement::{Dictionary, Form, Kind, Place, Reason, Reasons, class_of};
use scope_core::model::{FrameKind, Net, Run};
use scope_core::query::Target;
use scope_core::text::{self, fmt_diff};
use scope_file::results::{Bound, Results, Slot};

use super::axis::fixed_ms;
use super::judge::{role, slot_name};

/// The field whose value is the number of a VL.
const VL_FIELD: &str = "eth.dst.vl";
/// The heading of the faults that name no frame, below those in the order of time.
const NO_TIME: &str = "Faults without a time";

/// The order of the faults in the list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Order {
    /// Below a line per kind of fault, the most frequent first.
    Count,
    /// The same below headings of the classes.
    Class,
    /// A line per fault, by the time of its frame.
    Time,
}

/// Which reasons the list has, and in which order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Choice {
    pub order: Order,
    /// Those of one run alone.
    pub only: Option<Slot>,
}

/// A reason: its result, and its index there.
pub type Entry = (Slot, u32);

/// What entries that lie together have in common.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Of {
    /// Faults in the order of time, with a time and without one.
    Timed,
    Untimed,
    /// One code.
    Code,
}

/// A code with its places, or the faults in the order of time.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Code {
    of: Of,
    kind: Kind,
    /// An entry of each code that the faults in the order of time have.
    samples: Vec<usize>,
    /// Its reasons in [`List::entries`].
    entries: Range<usize>,
    open: bool,
}

/// Rows of the list that lie together.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Block {
    /// The line above the reasons of a kind that is not the only one.
    Kind(Kind),
    /// The heading of the class of an entry.
    Class(usize),
    /// The heading of the faults without a time.
    Untimed,
    /// The line of a code, by its index in [`List::codes`].
    Code(usize),
    /// A row for each of these entries.
    Entries(Range<usize>),
}

/// What a click opens and closes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fold {
    /// The codes of a kind.
    Kind(Kind),
    /// The places of a code, by its number in the list.
    Code(usize),
}

/// A row of the list.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Row<'a> {
    /// The line above the reasons of a kind: how many there are, and whether they are shown.
    Kind { kind: Kind, n: usize, open: bool },
    /// The heading of a class, or of the faults without a time.
    Heading(&'a str),
    /// A code with the number of its places.
    Code {
        fold: Fold,
        said: Said<'a>,
        places: usize,
        open: bool,
    },
    /// A reason at its place, by its number in the list; `alone` when no line above it says what is wrong.
    Reason {
        entry: usize,
        said: Said<'a>,
        alone: bool,
    },
}

/// A reason with the result it stands in.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Said<'a> {
    pub slot: Slot,
    pub bound: &'a Bound,
    pub reasons: &'a Reasons,
    pub reason: &'a Reason,
}

impl<'a> Said<'a> {
    /// Its code.
    #[must_use]
    pub fn code(&self) -> &'a str {
        self.reasons.code(self.reason)
    }

    /// The description of its code; `None` for one that is not in the viewer's dictionary.
    #[must_use]
    pub fn description(&self) -> Option<&'static str> {
        let entry = Dictionary::embedded().code(self.code())?;
        Some(&entry.description)
    }

    /// What its line does not say of its code: the requirement, and why there is no description.
    #[must_use]
    pub fn hint(&self) -> String {
        let requirement = self.reasons.requirement(self.reason);
        match self.description() {
            Some(_) => requirement.to_owned(),
            None => format!(
                "not in the viewer's table of reasons, version {}; the file was written with \
                 version {}\n{requirement}",
                Dictionary::embedded().version(),
                self.bound.judgement.dictionary_version
            ),
        }
    }

    /// What is wrong, in words.
    #[must_use]
    pub fn words(&self) -> &'static str {
        let unknown = "a reason that this viewer does not know";
        self.description().unwrap_or(unknown)
    }

    /// What is wrong with the values and the code, for the details of a frame.
    #[must_use]
    pub fn text(&self, run: &Run, results: &Results) -> String {
        let values = self.values(run, results);
        let gap = if values.is_empty() { "" } else { ": " };
        format!("{}{gap}{values} ({})", self.words(), self.code())
    }

    /// Its values: `found 64, expected 1`.
    #[must_use]
    pub fn values(&self, run: &Run, results: &Results) -> String {
        let entry = Dictionary::embedded().code(self.code());
        let of_vl = entry.is_some_and(|e| e.fields == [VL_FIELD]);
        let form = |key: &str| {
            let forms = &entry?.values;
            forms.iter().find(|(k, _)| k == key).map(|(_, f)| *f)
        };
        // what the place says already
        let slot = self.slot(results);
        let of_place = |key: &str| match self.reason.place {
            Place::Frame { .. } => key == "vl",
            Place::Entry { .. } => slot.is_some() && matches!(key, "vl" | "at"),
            _ => false,
        };
        let values = self.reasons.values(self.reason);
        let values = values.filter(|(key, _)| !of_place(key));
        let texts = values.map(|(key, value)| {
            let shown = match form(key) {
                Some(Form::Number) => value.replace('-', text::sign(true)),
                Some(Form::Ns) => value.parse().map_or_else(|_| value.into(), fmt_diff),
                Some(Form::Vl) => vl(value),
                Some(Form::Hex4) if of_vl => vl(value),
                Some(Form::Record) => self.record(run, results, key, value),
                _ => value.to_owned(),
            };
            format!("{} {shown}", key.replace('_', " "))
        });
        texts.collect::<Vec<_>>().join(", ")
    }

    /// The frame that the value `record` of `key` names: in the recording of its place, `copy` and
    /// `other` of a comparison in the other one.
    fn record(&self, run: &Run, results: &Results, key: &str, record: &str) -> String {
        let net = match self.reason.place {
            Place::Frame { net, .. } => net,
            _ => None,
        };
        let net = net.map(|net| match (key, net) {
            ("copy" | "other", Net::A) => Net::B,
            ("copy" | "other", Net::B) => Net::A,
            _ => net,
        });
        let Ok(number) = record.parse() else {
            return record.to_owned();
        };
        let at = results.frame_of(self.bound, net, number);
        let (name, time) = frame(run, at, number, " ");
        time.map_or(name.clone(), |time| format!("{name} at {time}"))
    }

    /// Where it holds: `Network A, VL 17, SN 5, at 42.000 ms`.
    #[must_use]
    pub fn place(&self, run: &Run, results: &Results) -> String {
        let (place, time) = self.place_and_time(run, results);
        time.map_or(place.clone(), |time| format!("{place}, at {time}"))
    }

    /// `Network A, VL 17, SN 5` and `42.000 ms`; a time for a frame and for a slot.
    #[must_use]
    pub fn place_and_time(&self, run: &Run, results: &Results) -> (String, Option<String>) {
        let mut of = slot_name(self.slot);
        let mut time = None;
        let place = match self.reason.place {
            Place::Frame { net, record } => {
                of = match net {
                    Some(Net::A) => slot_name(Slot::A),
                    Some(Net::B) => slot_name(Slot::B),
                    None => of,
                };
                let at = results.frame_of(self.bound, net, record);
                let (name, start) = frame(run, at, record, ", ");
                time = start;
                name
            }
            Place::Entry { period, entry, .. } => match self.slot(results) {
                Some(slot) => {
                    time = Some(time_text(slot.t_ns()));
                    let vl = self.reasons.value(self.reason, "vl");
                    vl.map_or_else(|| format!("period {period}, entry {entry}"), self::vl)
                }
                None => format!("period {period}, entry {entry}"),
            },
            Place::Vl(id) => fmt_vl(id),
            Place::Run => "whole run".to_owned(),
            Place::File(file) => role(file).to_owned(),
        };
        (format!("{of}, {place}"), time)
    }

    /// The slot of its place, an entry of the schedule that the result lays over the recording.
    fn slot(&self, results: &Results) -> Option<Target> {
        let Place::Entry { period, entry, .. } = self.reason.place else {
            return None;
        };
        let channel = self.bound.channel(None)?;
        let (row, index) = results.entry(channel, period, entry)?;
        Some(Target::Slot {
            channel,
            vl_row: u16::try_from(row).ok()?,
            slot: u32::try_from(index).ok()?,
            t_ns: results.layer(channel)?.row(row).get(index)?.t_ns,
        })
    }

    /// What a click on it shows.
    #[must_use]
    pub fn target(&self, run: &Run, results: &Results) -> Option<Shown> {
        match self.reason.place {
            Place::Frame { net, record } => {
                let (channel, frame) = results.frame_of(self.bound, net, record)?;
                Some(Shown::Frame(channel, frame))
            }
            Place::Vl(id) => {
                let one = self.bound.channel(None);
                let of_run = |c: &usize| one.is_none_or(|one| one == *c);
                (0..run.channels.len()).filter(of_run).find_map(|c| {
                    let row = run.channels[c].vls.iter().position(|v| v.vl_id == id)?;
                    Some(Shown::Vl(c, row))
                })
            }
            Place::Entry { .. } => self.slot(results).map(Shown::Slot),
            Place::Run | Place::File(_) => None,
        }
    }
}

/// What a place leads to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shown {
    /// A frame of a channel.
    Frame(usize, u32),
    /// A slot of a VL row.
    Slot(Target),
    /// A VL row of a channel.
    Vl(usize, usize),
}

/// `VL 4660` for `0x1234`.
fn vl(value: &str) -> String {
    let id = value.strip_prefix("0x").map(|v| u16::from_str_radix(v, 16));
    id.and_then(Result::ok)
        .map_or_else(|| value.to_owned(), fmt_vl)
}

/// The frame `at`, that of the record `record`, with `gap` before its number, and its time.
fn frame(run: &Run, at: Option<(usize, u32)>, record: u32, gap: &str) -> (String, Option<String>) {
    let found = at.and_then(|(c, i)| run.channels.get(c)?.frames.get(i as usize));
    let Some(f) = found else {
        return (format!("record {record}, not read by the viewer"), None);
    };
    let name = match f.kind {
        FrameKind::Data => format!("{}{gap}SN {}", fmt_vl(f.vl), f.sn),
        _ => format!("record {record}"),
    };
    (name, Some(time_text(f.t_ns)))
}

/// `42.000 ms`.
fn time_text(t_ns: i64) -> String {
    format!("{} ms", fixed_ms(t_ns, 3))
}

/// The place of the reasons of `kind` in the list: what was not judged comes last.
fn order(kind: Kind) -> usize {
    match kind {
        Kind::Failure => 0,
        Kind::InputError => 1,
        Kind::NotJudged => 2,
    }
}

/// How many places of a long code are measured at each end for the height of all of them.
const MEASURED: usize = 100;

/// What was opened in an order of the list, for the next time that this order is chosen.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Opened {
    /// Whether each kind was open, by [`order`], in a list without a fault and in one with a fault: they
    /// begin differently.
    kinds: [[Option<bool>; 3]; 2],
    codes: BTreeSet<String>,
}

/// The reasons of the open capture as the panel lists them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct List {
    choice: Choice,
    entries: Vec<Entry>,
    /// In the order of the list.
    codes: Vec<Code>,
    /// Whether the codes of a kind are shown, by [`order`].
    open: [bool; 3],
    /// The blocks, each with the number of its first row.
    blocks: Vec<(usize, Block)>,
    rows: usize,
}

impl List {
    /// Those of `results` that `choice` takes, every code closed. What is no fault is one closed line,
    /// unless there is no fault to show.
    #[must_use]
    pub fn new(run: &Run, results: &Results, choice: Choice) -> Self {
        let mut entries: Vec<Entry> = Vec::new();
        for (slot, bound) in results.shown() {
            let wanted = choice.only.is_none_or(|only| only == slot);
            let list = bound.reasons().map_or_default(Reasons::list);
            entries.extend((0..).zip(list).filter(|_| wanted).map(|(i, _)| (slot, i)));
        }
        let mut list = Self {
            choice,
            entries,
            codes: Vec::new(),
            open: [true; 3],
            blocks: Vec::new(),
            rows: 0,
        };
        list.group(run, results);
        if list.has(Kind::Failure) {
            list.open = [true, false, false];
        }
        list.lay_out(results);
        list
    }

    /// Sorts the entries, finds those that lie together and puts these in their order.
    fn group(&mut self, run: &Run, results: &Results) {
        let by_time = self.choice.order == Order::Time;
        let key_of = |entry: &Entry| {
            let said = said(results, *entry)?;
            let kind = order(said.reason.kind);
            if !by_time || said.reason.kind != Kind::Failure {
                return Some((kind, Of::Code, said.code(), 0, (0, 0)));
            }
            Some(match said.target(run, results) {
                Some(Shown::Frame(c, i)) => {
                    let start = run.channels[c].frames[i as usize].t_ns;
                    (kind, Of::Timed, "", start, (c, i))
                }
                Some(Shown::Slot(slot)) => (kind, Of::Timed, "", slot.t_ns(), (slot.channel(), 0)),
                _ => (kind, Of::Untimed, "", 0, (0, 0)),
            })
        };
        // stable: what has the same key stays in the order of the files
        self.entries.sort_by_cached_key(key_of);
        let together = |entry: &Entry| key_of(entry).map(|(kind, of, code, ..)| (kind, of, code));
        let mut from = 0;
        let same = |a: &Entry, b: &Entry| together(a) == together(b);
        for same in self.entries.chunk_by(same) {
            let to = from + same.len();
            if let (Some(said), Some((_, of, _))) = (said(results, same[0]), together(&same[0])) {
                let samples = if of == Of::Code {
                    Vec::new()
                } else {
                    a_place_of_each(results, same, from)
                };
                self.codes.push(Code {
                    of,
                    kind: said.reason.kind,
                    samples,
                    entries: from..to,
                    open: of != Of::Code,
                });
            }
            from = to;
        }
        let entries = &self.entries;
        let by_class = self.choice.order == Order::Class;
        self.codes.sort_by_cached_key(|code| {
            let said = said(results, entries[code.entries.start]);
            let class = said.filter(|_| by_class).map(|s| class_of(s.code()));
            // a class that is not known after the others, by its word
            let class = class.map(|class| (rank(class), class));
            let n = Reverse(code.entries.len());
            (order(code.kind), code.of, class, n)
        });
    }

    /// Makes the blocks.
    fn lay_out(&mut self, results: &Results) {
        let mut blocks = Vec::new();
        let mut before: Option<(Kind, &str)> = None;
        let one_kind = self.codes.first().map(|c| c.kind) == self.codes.last().map(|c| c.kind);
        for (i, code) in self.codes.iter().enumerate() {
            let first = code.entries.start;
            let Some(said) = self.said(results, first) else {
                continue;
            };
            let class = class_of(said.code());
            let headed = one_kind || code.kind == Kind::Failure;
            if !headed && before.is_none_or(|b| b.0 != code.kind) {
                blocks.push(Block::Kind(code.kind));
            }
            let same = before == Some((code.kind, class));
            before = Some((code.kind, class));
            if !headed && !self.open[order(code.kind)] {
                continue;
            }
            if self.choice.order == Order::Class && !same {
                blocks.push(Block::Class(first));
            }
            match code.of {
                Of::Timed => {}
                Of::Untimed => blocks.push(Block::Untimed),
                Of::Code => blocks.push(Block::Code(i)),
            }
            if code.open {
                blocks.push(Block::Entries(code.entries.clone()));
            }
        }
        self.blocks.clear();
        self.rows = 0;
        for block in blocks {
            let rows = match &block {
                Block::Entries(entries) => entries.len(),
                _ => 1,
            };
            self.blocks.push((self.rows, block));
            self.rows += rows;
        }
    }

    /// Writes to `opened` what is open; what this list does not have stays as it was.
    pub fn keep(&self, results: &Results, opened: &mut Opened) {
        for code in self.codes.iter().filter(|c| c.of == Of::Code) {
            let at = order(code.kind);
            opened.kinds[usize::from(self.has(Kind::Failure))][at] = Some(self.open[at]);
            let Some(said) = self.said(results, code.entries.start) else {
                continue;
            };
            if code.open {
                opened.codes.insert(said.code().to_owned());
            } else {
                opened.codes.remove(said.code());
            }
        }
    }

    /// Opens what `opened` has, in a list just made.
    pub fn open_again(&mut self, results: &Results, opened: &Opened) {
        let kinds = opened.kinds[usize::from(self.has(Kind::Failure))];
        let entries = &self.entries;
        for code in &mut self.codes {
            let said = said(results, entries[code.entries.start]);
            let kept = said.is_some_and(|s| opened.codes.contains(s.code()));
            code.open |= code.of == Of::Code && kept;
            if let Some(open) = kinds[order(code.kind)] {
                self.open[order(code.kind)] = open;
            }
        }
        self.lay_out(results);
    }

    /// The choice it was made with.
    #[must_use]
    pub fn choice(&self) -> Choice {
        self.choice
    }

    /// Whether it has a reason of `kind`.
    #[must_use]
    pub fn has(&self, kind: Kind) -> bool {
        self.codes.iter().any(|c| c.kind == kind)
    }

    /// The most places a code has.
    #[must_use]
    pub fn most(&self) -> usize {
        let codes = self.codes.iter().filter(|c| c.of == Of::Code);
        let places = codes.map(|c| c.entries.len());
        places.max().unwrap_or(0)
    }

    /// The first and the last of the faults in the order of time.
    #[must_use]
    pub fn ends_in_time<'a>(&self, results: &'a Results) -> Vec<Said<'a>> {
        let timed = self.codes.iter().find(|c| c.of == Of::Timed);
        let ends = timed.map(|c| [c.entries.start, c.entries.end - 1]);
        let ends = ends.into_iter().flatten();
        ends.filter_map(|entry| self.said(results, entry)).collect()
    }

    /// Number of rows.
    #[must_use]
    pub fn row_count(&self) -> usize {
        self.rows
    }

    /// Row `i` from the top; `results` are those the list was made of.
    #[must_use]
    pub fn row<'a>(&self, results: &'a Results, i: usize) -> Option<Row<'a>> {
        if i >= self.rows {
            return None;
        }
        let at = self.blocks.partition_point(|(first, _)| *first <= i);
        let (first, block) = self.blocks.get(at.checked_sub(1)?)?;
        Some(match block {
            Block::Kind(kind) => {
                let of_kind = self.codes.iter().filter(|c| c.kind == *kind);
                Row::Kind {
                    kind: *kind,
                    n: of_kind.map(|c| c.entries.len()).sum(),
                    open: self.open[order(*kind)],
                }
            }
            Block::Class(entry) => {
                let class = class_of(self.said(results, *entry)?.code());
                let known = Dictionary::embedded().classes().iter();
                let mut names = known.filter(|c| c.word == class).map(|c| c.name.as_str());
                Row::Heading(names.next().unwrap_or(class))
            }
            Block::Untimed => Row::Heading(NO_TIME),
            Block::Code(code) => {
                let of = &self.codes[*code];
                Row::Code {
                    fold: Fold::Code(*code),
                    said: self.said(results, of.entries.start)?,
                    places: of.entries.len(),
                    open: of.open,
                }
            }
            Block::Entries(entries) => {
                let entry = entries.start + (i - first);
                let said = self.said(results, entry)?;
                Row::Reason {
                    entry,
                    said,
                    alone: self.choice.order == Order::Time && said.reason.kind == Kind::Failure,
                }
            }
        })
    }

    /// The upper edge of every row and the lower one of the last, in px from the top, by the `height`
    /// of a row. The places of a long code are all as high as the highest of the first and the last of
    /// them, and of one of each kind of fault.
    #[must_use]
    pub fn edges<'a>(
        &self,
        results: &'a Results,
        mut height: impl FnMut(&Row<'a>) -> u32,
    ) -> Vec<u32> {
        let mut out = Vec::with_capacity(self.rows + 1);
        let mut edge = 0_u32;
        out.push(edge);
        for (first, block) in &self.blocks {
            let n = match block {
                Block::Entries(entries) => entries.len(),
                _ => 1,
            };
            let mut height = |i| self.row(results, first + i).map_or(0, |row| height(&row));
            if n <= 2 * MEASURED {
                for i in 0..n {
                    edge = edge.saturating_add(height(i));
                    out.push(edge);
                }
                continue;
            }
            let code = self
                .codes
                .iter()
                .find(|c| *block == Block::Entries(c.entries.clone()));
            let samples = code
                .iter()
                .flat_map(|c| c.samples.iter().map(|s| s - c.entries.start));
            let measured = (0..MEASURED).chain(n - MEASURED..n).chain(samples);
            let highest = measured.map(&mut height).max().unwrap_or(0);
            for _ in 0..n {
                edge = edge.saturating_add(highest);
                out.push(edge);
            }
        }
        out
    }

    /// Number of faults: the lines that [`Self::fault`] counts.
    #[must_use]
    pub fn faults(&self) -> usize {
        let faults = self.codes.iter().filter(|c| c.kind == Kind::Failure);
        faults.map(|c| c.entries.len()).sum()
    }

    /// The entry of the fault `n`, from 0: from the top as with every code open.
    #[must_use]
    pub fn fault(&self, mut n: usize) -> Option<usize> {
        let faults = self.codes.iter().filter(|c| c.kind == Kind::Failure);
        for Range { start, end } in faults.map(|c| c.entries.clone()) {
            if n < end - start {
                return Some(start + n);
            }
            n -= end - start;
        }
        None
    }

    /// Which fault `entry` is, as [`Self::fault`] counts them; `None` for another kind of reason.
    #[must_use]
    pub fn number(&self, entry: usize) -> Option<usize> {
        let mut before = 0;
        for code in self.codes.iter().filter(|c| c.kind == Kind::Failure) {
            if code.entries.contains(&entry) {
                return Some(before + (entry - code.entries.start));
            }
            before += code.entries.len();
        }
        None
    }

    /// The reason of `entry`, whatever the list: [`Self::find`] finds it in another one.
    #[must_use]
    pub fn reason(&self, entry: usize) -> Option<Entry> {
        self.entries.get(entry).copied()
    }

    /// The entry of `reason`, if the list has it.
    #[must_use]
    pub fn find(&self, reason: Entry) -> Option<usize> {
        self.entries.iter().position(|e| *e == reason)
    }

    /// The entry of a reason of `frame`, a channel and an index there: one whose row is shown before
    /// the others, then the first from the top.
    #[must_use]
    pub fn of_frame(&self, run: &Run, results: &Results, frame: (usize, u32)) -> Option<usize> {
        let wanted: Vec<&Reason> = of_frame(run, results, frame).map(|s| s.reason).collect();
        if wanted.is_empty() {
            return None;
        }
        let is_wanted = |entry: &usize| {
            let said = self.said(results, *entry);
            said.is_some_and(|s| wanted.iter().any(|w| std::ptr::eq(*w, s.reason)))
        };
        let codes = self.codes.iter();
        let found: Vec<usize> = codes
            .filter_map(|c| c.entries.clone().find(is_wanted))
            .collect();
        let shown = found.iter().find(|entry| self.row_of(**entry).is_some());
        shown.or(found.first()).copied()
    }

    /// Opens what hides `entry`; the row it has then.
    pub fn show(&mut self, results: &Results, entry: usize) -> Option<usize> {
        if self.row_of(entry).is_none() {
            let mut codes = self.codes.iter_mut();
            let code = codes.find(|c| c.entries.contains(&entry))?;
            code.open = true;
            self.open[order(code.kind)] = true;
            self.lay_out(results);
        }
        self.row_of(entry)
    }

    /// The row of `entry`; `None` while it is hidden.
    fn row_of(&self, entry: usize) -> Option<usize> {
        self.blocks.iter().find_map(|(first, block)| match block {
            Block::Entries(e) if e.contains(&entry) => Some(first + (entry - e.start)),
            _ => None,
        })
    }

    /// Opens or closes `fold`.
    pub fn toggle(&mut self, results: &Results, fold: Fold) {
        let open = match fold {
            Fold::Kind(kind) => self.open.get_mut(order(kind)),
            Fold::Code(code) => self.codes.get_mut(code).map(|c| &mut c.open),
        };
        if let Some(open) = open {
            *open = !*open;
            self.lay_out(results);
        }
    }

    /// What the reason `entry` leads to.
    #[must_use]
    pub fn target(&self, run: &Run, results: &Results, entry: usize) -> Option<Shown> {
        self.said(results, entry)?.target(run, results)
    }

    fn said<'a>(&self, results: &'a Results, entry: usize) -> Option<Said<'a>> {
        said(results, *self.entries.get(entry)?)
    }
}

/// One of the entries `same` for each code they have; `from` is the number of the first in the list.
fn a_place_of_each(results: &Results, same: &[Entry], from: usize) -> Vec<usize> {
    let mut found = BTreeSet::new();
    let entries = (from..).zip(same);
    let first =
        entries.filter(|(_, entry)| said(results, **entry).is_some_and(|s| found.insert(s.code())));
    first.map(|(i, _)| i).collect()
}

/// The place of `class` among the known ones, after them for another.
fn rank(class: &str) -> usize {
    let classes = Dictionary::embedded().classes();
    let at = classes.iter().position(|c| c.word == class);
    at.unwrap_or(classes.len())
}

/// The reason of `entry`.
fn said(results: &Results, (slot, i): Entry) -> Option<Said<'_>> {
    let (_, bound) = results.shown().find(|(s, _)| *s == slot)?;
    let reasons = bound.reasons()?;
    Some(Said {
        slot,
        bound,
        reasons,
        reason: reasons.list().get(i as usize)?,
    })
}

/// The first fault in time at a frame or a slot.
pub fn first_fault(run: &Run, results: &Results) -> Option<Target> {
    let shown = results.shown();
    let faults = shown.filter_map(|(slot, bound)| {
        let reasons = bound.reasons()?;
        let of = move |reason| Said {
            slot,
            bound,
            reasons,
            reason,
        };
        Some(reasons.list().iter().map(of))
    });
    let faults = faults.flatten().filter(|s| s.reason.kind == Kind::Failure);
    let places = faults.filter_map(|said| match said.target(run, results)? {
        Shown::Frame(channel, frame) => Target::frame(run, channel, frame),
        Shown::Slot(slot) => Some(slot),
        Shown::Vl(..) => None,
    });
    places.min_by_key(Target::t_ns)
}

/// The reasons of the frame `i` of `channel`.
pub fn of_frame<'a>(
    run: &Run,
    results: &'a Results,
    (channel, i): (usize, u32),
) -> impl Iterator<Item = Said<'a>> + use<'a> {
    let channels = run.channels.get(channel);
    let record = channels
        .and_then(|c| c.frames.get(i as usize))
        .map_or(0, |f| f.record);
    results
        .reasons_of(channel, record)
        .filter_map(|(slot, bound, reason)| {
            Some(Said {
                slot,
                bound,
                reasons: bound.reasons()?,
                reason,
            })
        })
}

#[cfg(test)]
mod tests;
