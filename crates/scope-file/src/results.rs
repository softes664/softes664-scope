// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The results of the analyzer that lie beside a capture: `NAME-A.result.txt` for the recording of
//! network A, `NAME-B.result.txt` for that of B, `NAME-AB.result.txt` for their comparison. One is shown
//! only when it judges the very files that are open, by their sums, and when it is what its name says.

use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use scope_core::judgement::{
    self, Dictionary, Judgement, Place, ReadError, Reason, Reasons, Role, RunKind,
};
use scope_core::layer::{Layer, Line, Missed};
use scope_core::model::{Channel, Net, Run};

use crate::capture::name_of;

/// Which result of a capture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Slot {
    /// That of the recording of A.
    A,
    /// That of the recording of B.
    B,
    /// That of the comparison of both.
    Ab,
}

impl Slot {
    /// All of them, in the order in which they are shown.
    pub const ALL: [Self; 3] = [Self::A, Self::B, Self::Ab];

    /// The slot of a run on the capture of `net`.
    #[must_use]
    pub fn of(net: Net) -> Self {
        match net {
            Net::A => Self::A,
            Net::B => Self::B,
        }
    }

    /// What the name of its file ends in.
    fn suffix(self) -> &'static str {
        match self {
            Self::A => "-A.result.txt",
            Self::B => "-B.result.txt",
            Self::Ab => "-AB.result.txt",
        }
    }
}

/// The path of the result `slot` of the capture that `recording` belongs to.
#[must_use]
pub fn result_path(recording: &Path, slot: Slot) -> PathBuf {
    let (_, name) = name_of(recording);
    recording.with_file_name(format!("{name}{}", slot.suffix()))
}

/// What is under the name of a result.
#[derive(Debug, Clone, PartialEq)]
#[expect(
    clippy::large_enum_variant,
    reason = "a run has at most three, one per result file"
)]
pub enum Outcome {
    /// A result of the open files.
    Shown(Bound),
    /// It was not written to its end.
    Cut,
    /// The line of this number is not of the form.
    Damaged(usize),
    /// No result file.
    NotAResult,
    /// It cannot be read, for the reason given.
    Unreadable(String),
    /// The result of other files.
    OtherFiles {
        /// The inputs that are not those that are open.
        differ: Vec<Role>,
        /// The inputs that the analyzer could not read.
        unread: Vec<Role>,
    },
    /// The result of another run on the same files.
    AnotherRun(Slot),
    /// A file of this form, higher than the one known, that does not tell the network.
    Newer(u32),
}

/// A result of the open files.
#[derive(Debug, Clone, PartialEq)]
pub struct Bound {
    /// What it says.
    pub judgement: Judgement,
    /// Its file.
    pub path: PathBuf,
    /// Index in [`Run::channels`] of the recording judged, in a comparison of that of A and that of B.
    channels: Vec<usize>,
}

impl Bound {
    /// Its reasons; `None` in a file of a higher form.
    #[must_use]
    pub fn reasons(&self) -> Option<&Reasons> {
        self.judgement.reasons.as_ref()
    }

    /// The channel in which a place of `net` is ([`Place::Frame`]); `None` for the place of a
    /// comparison that names no network.
    #[must_use]
    pub fn channel(&self, net: Option<Net>) -> Option<usize> {
        match (net, self.channels.as_slice()) {
            (None, &[channel]) | (Some(Net::A), &[channel, _]) | (Some(Net::B), &[_, channel]) => {
                Some(channel)
            }
            _ => None,
        }
    }

    /// The reasons at `place`.
    fn reasons_at(&self, place: Place) -> &[Reason] {
        let Some(reasons) = self.reasons() else {
            return &[];
        };
        reasons.list().get(reasons.at(place)).unwrap_or_default()
    }

    /// The reasons at the frame `record` of `channel`; none for a channel that was not judged.
    fn reasons_of(&self, channel: usize, record: u32) -> &[Reason] {
        let Some(at) = self.channels.iter().position(|&c| c == channel) else {
            return &[];
        };
        // only a comparison tells the network of a place
        let net = (self.judgement.run == RunKind::Comparison).then_some([Net::A, Net::B][at]);
        self.reasons_at(Place::Frame { net, record })
    }
}

/// The part of the places that [`Judgement::placement`] tells: it is the only one.
const PART: u32 = 1;

// The codes known here by name, and no others: the line of a frame names its entry also when the frame is
// not in range of it, and the line of an entry without a frame gives only the first of several. Which these
// are, their reasons alone say. The words of every code come from the dictionary.
/// Entries without a frame, their number in the value `count`.
const MISSED: &str = "TIME-016";
/// A frame that came too early or too late for the entry named for it.
const OUT_OF_RANGE: [&str; 2] = ["TIME-014", "TIME-015"];

/// What a result says of the frames of the open run, by their indices; empty without a result to show.
#[derive(Debug, Clone, Default, PartialEq)]
struct Marks {
    /// The schedule over the recording judged.
    layer: Option<Arc<Layer>>,
    /// The frames that came too early or too late for the entry named for them, sorted.
    out_of_range: Vec<u32>,
    /// The frames without a determined place, sorted.
    unplaced: Vec<u32>,
    /// Frame, period and entry of the frames whose place is told without a delay, sorted.
    untimed: Vec<(u32, u32, u32)>,
    /// The result has the times of the schedule, but they cannot be right for this recording: there is no
    /// layer.
    refused: bool,
    /// Per recording of a comparison, for each frame the index of its pair in [`Judgement::pairs`], or
    /// [`NO_FRAME`].
    pairs: Vec<Vec<u32>>,
}

impl Marks {
    /// What `bound` says of `run`, whose frames have the `records` of [`Results`].
    fn of(run: &Run, records: &[Vec<u32>], bound: &Bound) -> Self {
        let Some(channel) = bound.channel(None) else {
            return Self {
                pairs: pairs(run, records, bound).unwrap_or_default(),
                ..Self::default()
            };
        };
        let sorted = |of: &[u32]| {
            let frames = of.iter().filter_map(|&r| frame_at(records, channel, r));
            let mut frames: Vec<u32> = frames.collect();
            frames.sort_unstable();
            frames
        };
        let placement = bound.judgement.placement.as_ref();
        let out_of_range = sorted(&out_of_range(bound));
        let frames = placement.map_or(&[][..], |p| &p.frames);
        let untimed = frames.iter().filter(|f| f.delay_ns.is_none());
        let untimed = untimed.filter_map(|f| {
            let frame = frame_at(records, channel, f.record)?;
            Some((frame, f.period, f.entry))
        });
        let mut untimed: Vec<_> = untimed.collect();
        untimed.sort_unstable();
        let layer = layer(run, records, bound, channel, &out_of_range).map(Arc::new);
        let timed = frames.iter().any(|f| f.delay_ns.is_some());
        Self {
            refused: layer.is_none() && timed,
            layer,
            unplaced: placement.map_or_default(|p| sorted(&p.unplaced)),
            out_of_range,
            untimed,
            pairs: Vec::new(),
        }
    }

    /// The entry of `frame`, when what is said at the entry holds for it: one out of range has a reason
    /// of its own.
    fn entry_of(&self, frame: u32) -> Option<Place> {
        let (due, _) = self.layer.as_ref()?.place(frame)?;
        let in_range = self.out_of_range.binary_search(&frame).is_err();
        in_range.then_some(Place::Entry {
            part: PART,
            period: due.period,
            entry: due.entry,
        })
    }

    /// Channel and index of the frames in range on the entry `place` of `bound`, whose words these are.
    fn on_entry(
        &self,
        bound: &Bound,
        place: Place,
    ) -> Option<impl Iterator<Item = (usize, u32)> + use<'_>> {
        let Place::Entry {
            part: PART,
            period,
            entry,
        } = place
        else {
            return None;
        };
        let channel = bound.channel(None)?;
        let layer = self.layer.as_ref()?;
        let (row, index) = layer.find(period, entry)?;
        let on_it = layer.frames_on(row, index);
        let in_range = on_it.filter(|f| self.out_of_range.binary_search(f).is_err());
        Some(in_range.map(move |f| (channel, f)))
    }
}

/// The records of the frames that `bound` calls out of range.
fn out_of_range(bound: &Bound) -> Vec<u32> {
    let Some(reasons) = bound.reasons() else {
        return Vec::new();
    };
    let list = reasons.list().iter();
    let record = |r: &Reason| match r.place {
        Place::Frame { record, .. } if OUT_OF_RANGE.contains(&reasons.code(r)) => Some(record),
        _ => None,
    };
    list.filter_map(record).collect()
}

/// The entries without a frame that `bound` calls a fault; `None` when one has no number of them.
fn missed(bound: &Bound) -> Option<Vec<Missed>> {
    let reasons = bound.reasons()?;
    let of = |reason: &Reason| match reason.place {
        Place::Entry {
            part: PART,
            period,
            entry,
        } if reasons.code(reason) == MISSED => {
            let count = reasons.value(reason, "count");
            Some(count.and_then(|n| n.parse().ok()).map(|count| Missed {
                period,
                entry,
                count,
            }))
        }
        _ => None,
    };
    reasons.list().iter().filter_map(of).collect()
}

/// The layer of `bound`, a result of the recording `channel` with these frames `out_of_range`; `None`
/// when it tells no places, or none that can be right.
fn layer(
    run: &Run,
    records: &[Vec<u32>],
    bound: &Bound,
    channel: usize,
    out_of_range: &[u32],
) -> Option<Layer> {
    let judgement = &bound.judgement;
    let missed = missed(bound)?;
    let line = |f: &judgement::PlacedFrame| {
        let frame = frame_at(records, channel, f.record)?;
        Some(Line {
            frame,
            period: f.period,
            entry: f.entry,
            delay_ns: f.delay_ns,
            in_range: out_of_range.binary_search(&frame).is_err(),
        })
    };
    let lines = judgement.placement.as_ref()?.frames.iter().map(line);
    let lines = lines.collect::<Option<Vec<_>>>()?;
    let table = run.table.as_ref()?;
    Layer::of(
        run.channels.get(channel)?,
        table,
        judgement.net?,
        &lines,
        &missed,
    )
}

/// [`Marks::pairs`] of the comparison `bound`; `None` when a pair names a frame that was not read, or one
/// that another pair has.
fn pairs(run: &Run, records: &[Vec<u32>], bound: &Bound) -> Option<Vec<Vec<u32>>> {
    let &[a, b] = bound.channels.as_slice() else {
        return None;
    };
    let empty = |c: usize| Some(vec![NO_FRAME; run.channels.get(c)?.frames.len()]);
    let mut out = vec![empty(a)?, empty(b)?];
    for (i, pair) in (0..).zip(&bound.judgement.pairs) {
        for (side, channel, record) in [(0, a, pair.a), (1, b, pair.b)] {
            let frame = frame_at(records, channel, record)?;
            let of_frame = out[side].get_mut(frame as usize)?;
            if std::mem::replace(of_frame, i) != NO_FRAME {
                return None;
            }
        }
    }
    Some(out)
}

/// The results of an open capture.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Results {
    /// The slots the capture can have, each with what was found.
    slots: Vec<(Slot, Option<Outcome>)>,
    /// One of the recordings; empty without one.
    recording: PathBuf,
    /// Index of the frame of each record, from record 1 on, per channel; `u32::MAX` for a record that is
    /// not among the frames. Empty without a result to show.
    records: Vec<Vec<u32>>,
    /// Per slot what its result says of the frames.
    marks: Vec<Marks>,
}

/// No frame has the record, or no pair the frame.
const NO_FRAME: u32 = u32::MAX;

/// Index of the frame `record` of `channel` by the `records` of [`Results`].
fn frame_at(records: &[Vec<u32>], channel: usize, record: u32) -> Option<u32> {
    let at = (record as usize).checked_sub(1)?;
    let &frame = records.get(channel)?.get(at)?;
    (frame != NO_FRAME).then_some(frame)
}

impl Results {
    /// The slots the capture can have, A and B for its recordings and the comparison with both, each with
    /// what lies under its name; `None` for one without a file.
    #[must_use]
    pub fn slots(&self) -> &[(Slot, Option<Outcome>)] {
        &self.slots
    }

    /// The name of the file of `slot`.
    #[must_use]
    pub fn file_name(&self, slot: Slot) -> String {
        let path = result_path(&self.recording, slot);
        let name = path.file_name().unwrap_or_default();
        name.to_string_lossy().into_owned()
    }

    /// Whether one of the slots has a result of the open files.
    #[must_use]
    pub fn any(&self) -> bool {
        self.shown().next().is_some()
    }

    /// The slots without a result of the open files, in their order.
    #[must_use]
    pub fn lacking(&self) -> Vec<Slot> {
        let lacking = |o: &Option<Outcome>| !matches!(o, Some(Outcome::Shown(_)));
        let slots = self.slots.iter().filter(|(_, o)| lacking(o));
        slots.map(|(slot, _)| *slot).collect()
    }

    /// Puts `outcome` in the place of what `slot` has; nothing for a slot that the capture `run`, the one
    /// these results are of, cannot have.
    pub fn set(&mut self, run: &Run, slot: Slot, outcome: Option<Outcome>) {
        let Some(at) = self.slots.iter().position(|(s, _)| *s == slot) else {
            return;
        };
        self.slots[at].1 = outcome;
        if self.records.is_empty() && self.any() {
            self.records = run.channels.iter().map(by_record).collect();
        }
        self.marks[at] = match &self.slots[at].1 {
            Some(Outcome::Shown(bound)) => Marks::of(run, &self.records, bound),
            _ => Marks::default(),
        };
    }

    /// The results of the open files.
    pub fn shown(&self) -> impl Iterator<Item = (Slot, &Bound)> {
        self.with_marks().map(|(slot, bound, _)| (slot, bound))
    }

    /// [`Self::shown`], each with what it says of the frames.
    fn with_marks(&self) -> impl Iterator<Item = (Slot, &Bound, &Marks)> {
        let slots = self.slots.iter().zip(&self.marks);
        slots.filter_map(|((slot, o), marks)| match o {
            Some(Outcome::Shown(bound)) => Some((*slot, bound, marks)),
            _ => None,
        })
    }

    /// What the result of the recording `channel` alone says of its frames.
    fn marks_of(&self, channel: usize) -> Option<&Marks> {
        let mut marks = self.with_marks();
        let found = marks.find(|(_, bound, _)| bound.channel(None) == Some(channel));
        found.map(|(.., marks)| marks)
    }

    /// The schedule over `channel` as its result places the frames; `None` without a result that tells
    /// their places.
    #[must_use]
    pub fn layer(&self, channel: usize) -> Option<&Arc<Layer>> {
        self.marks_of(channel)?.layer.as_ref()
    }

    /// The slots whose result tells the times of the schedule, but none that can be right for the
    /// recording: they have no [`Self::layer`].
    pub fn without_schedule(&self) -> impl Iterator<Item = Slot> {
        let refused = self.with_marks().filter(|(.., marks)| marks.refused);
        refused.map(|(slot, ..)| slot)
    }

    /// Whether the result of `channel` says that the place of its frame `frame` is not determined.
    #[must_use]
    pub fn is_unplaced(&self, channel: usize, frame: u32) -> bool {
        let marks = self.marks_of(channel);
        marks.is_some_and(|s| s.unplaced.binary_search(&frame).is_ok())
    }

    /// Period and entry that the result of `channel` gives its frame `frame` without a delay: of several
    /// placements that fit, which all agree on the place of this frame but not on the times. Such a
    /// result has no [`Self::layer`].
    #[must_use]
    pub fn untimed_place(&self, channel: usize, frame: u32) -> Option<(u32, u32)> {
        let untimed = &self.marks_of(channel)?.untimed;
        let at = untimed.binary_search_by_key(&frame, |&(f, ..)| f).ok()?;
        let (_, period, entry) = untimed[at];
        Some((period, entry))
    }

    /// The least and the greatest time from the copy on A to that on B, ns, for the frame `frame` of
    /// `channel`; `None` for one without a copy in the comparison.
    #[must_use]
    pub fn skew(&self, channel: usize, frame: u32) -> Option<(i64, i64)> {
        self.with_marks().find_map(|(_, bound, marks)| {
            let side = bound.channels.iter().position(|&c| c == channel)?;
            let &pair = marks.pairs.get(side)?.get(frame as usize)?;
            let pair = bound.judgement.pairs.get(pair as usize)?;
            Some((pair.low_ns, pair.high_ns))
        })
    }

    /// VL row and index in [`Layer::row`] of the entry `entry` in `period` of `channel`, the place of a
    /// reason ([`Place::Entry`]).
    #[must_use]
    pub fn entry(&self, channel: usize, period: u32, entry: u32) -> Option<(usize, usize)> {
        self.layer(channel)?.find(period, entry)
    }

    /// Channel and index of the frame `record` of the recording that `net` names in `bound`; `None` for a
    /// record that was not read.
    #[must_use]
    pub fn frame_of(&self, bound: &Bound, net: Option<Net>, record: u32) -> Option<(usize, u32)> {
        let channel = bound.channel(net)?;
        Some((channel, frame_at(&self.records, channel, record)?))
    }

    /// The reasons of the frame `record` of `channel`, in the order of the slots: its own, then for a
    /// frame in range those at its entry.
    pub fn reasons_of(
        &self,
        channel: usize,
        record: u32,
    ) -> impl Iterator<Item = (Slot, &Bound, &Reason)> {
        self.with_marks().flat_map(move |(slot, bound, marks)| {
            let frame = frame_at(&self.records, channel, record);
            let frame = frame.filter(|_| bound.channel(None) == Some(channel));
            let place = frame.and_then(|f| marks.entry_of(f));
            let at_entry = place.map_or(&[][..], |place| bound.reasons_at(place));
            let found = bound.reasons_of(channel, record).iter().chain(at_entry);
            found.map(move |reason| (slot, bound, reason))
        })
    }

    /// The frames with reasons: channel, index and the reason, in the order of the slots. Of the reasons at
    /// an entry the strongest alone comes, with each frame in range on it: both can be thousands.
    pub fn frames(&self) -> impl Iterator<Item = (usize, u32, &Reason)> {
        self.with_marks().flat_map(move |(_, bound, marks)| {
            let list = bound.reasons().map_or_default(Reasons::list);
            let places = list.chunk_by(|a, b| a.place == b.place);
            let told = places.flat_map(|at| {
                let strongest = match at[0].place {
                    Place::Entry { .. } => at.iter().min_by_key(|r| r.kind),
                    _ => None,
                };
                let all = if strongest.is_some() { &[] } else { at };
                strongest.into_iter().chain(all)
            });
            told.flat_map(move |reason| {
                let own = match reason.place {
                    Place::Frame { net, record } => self.frame_of(bound, net, record),
                    _ => None,
                };
                let at_entry = marks.on_entry(bound, reason.place);
                let frames = own.into_iter().chain(at_entry.into_iter().flatten());
                frames.map(move |(channel, frame)| (channel, frame, reason))
            })
        })
    }
}

/// The recordings and the table of an open capture, as they were read: the inputs of the analyzer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Inputs {
    /// File and sum of the table.
    table: Option<(PathBuf, [u8; 32])>,
    /// A before B.
    recordings: Vec<Recording>,
}

/// A recording of [`Inputs`].
#[derive(Debug, Clone, PartialEq, Eq)]
struct Recording {
    /// That of its channel.
    slot: Slot,
    /// Index in [`Run::channels`].
    channel: usize,
    path: PathBuf,
    sha256: [u8; 32],
}

impl Inputs {
    /// Those of `run`; `None` for a run from files of another kind. A recording of an unknown network is
    /// left out: the analyzer has to be told one.
    #[must_use]
    pub fn of(run: &Run) -> Option<Self> {
        let channels = run.channels.iter().enumerate();
        let mut recordings: Vec<Recording> = channels
            .filter_map(|(channel, c)| {
                let file = c.file.as_ref()?;
                Some(Recording {
                    slot: Slot::of(c.net?),
                    channel,
                    path: file.path.clone(),
                    sha256: file.sha256,
                })
            })
            .collect();
        recordings.sort_by_key(|r| (r.slot, r.channel));
        recordings.dedup_by_key(|r| r.slot);
        (!recordings.is_empty()).then(|| Self {
            table: run.table_file.clone().zip(run.table_sha256),
            recordings,
        })
    }

    /// Whether the capture has a table, one that can be read or not.
    #[must_use]
    pub fn has_table(&self) -> bool {
        self.table.is_some()
    }

    /// One of the recordings.
    #[must_use]
    pub fn recording(&self) -> &Path {
        self.recordings.first().map_or(Path::new(""), |r| &r.path)
    }

    /// The results the capture can have: A and B for its recordings, and the comparison with both.
    #[must_use]
    pub fn slots(&self) -> Vec<Slot> {
        let mut slots: Vec<Slot> = self.recordings.iter().map(|r| r.slot).collect();
        if slots == [Slot::A, Slot::B] {
            slots.push(Slot::Ab);
        }
        slots
    }

    /// The path of the result `slot`.
    #[must_use]
    pub fn result_path(&self, slot: Slot) -> PathBuf {
        result_path(self.recording(), slot)
    }

    /// The options of the analyzer for the run of `slot`, without that of the result, each file by its
    /// whole path; `None` without a table or a recording for it.
    #[must_use]
    pub fn options(&self, slot: Slot) -> Option<Vec<(&'static str, OsString)>> {
        let whole = |path: &Path| std::path::absolute(path).ok().map(PathBuf::into_os_string);
        let of = |slot| whole(&self.recording_of(slot)?.path);
        let (table, _) = self.table.as_ref()?;
        let mut options = vec![("--table", whole(table)?)];
        match slot {
            Slot::A => options.extend([("--capture", of(slot)?), ("--net", "A".into())]),
            Slot::B => options.extend([("--capture", of(slot)?), ("--net", "B".into())]),
            Slot::Ab => {
                options.extend([("--capture-a", of(Slot::A)?), ("--capture-b", of(Slot::B)?)]);
            }
        }
        Some(options)
    }

    fn recording_of(&self, slot: Slot) -> Option<&Recording> {
        self.recordings.iter().find(|r| r.slot == slot)
    }

    /// What lies under the name of the result `slot`; `None` without a file.
    #[must_use]
    pub fn look(&self, slot: Slot) -> Option<Outcome> {
        match read_regular(&self.result_path(slot)) {
            Ok(text) => Some(self.bind(slot, &text)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => Some(Outcome::Unreadable(e.to_string())),
        }
    }

    /// What `text`, a file for the result `slot`, is for the open files.
    #[must_use]
    pub fn bind(&self, slot: Slot, text: &[u8]) -> Outcome {
        let judgement = match judgement::read(text, Dictionary::embedded()) {
            Ok(judgement) => judgement,
            Err(ReadError::Cut) => return Outcome::Cut,
            Err(ReadError::NotAResult) => return Outcome::NotAResult,
            Err(ReadError::Line(n)) => return Outcome::Damaged(n),
        };
        let of = match (judgement.run, judgement.net) {
            (RunKind::Comparison, _) => Slot::Ab,
            (RunKind::OneCapture, Some(net)) => Slot::of(net),
            (RunKind::OneCapture, None) => return Outcome::Newer(judgement.form),
        };
        if of != slot {
            return Outcome::AnotherRun(of);
        }
        let judged = |role| match role {
            Role::Table => None,
            Role::Capture => self.recording_of(slot),
            Role::CaptureA => self.recording_of(Slot::A),
            Role::CaptureB => self.recording_of(Slot::B),
        };
        let open = |role| match role {
            Role::Table => self.table.as_ref().map(|(_, sum)| *sum),
            role => judged(role).map(|r| r.sha256),
        };
        let sums = &judgement.sums;
        let unread: Vec<Role> = (sums.iter().filter(|(_, sum)| sum.is_none()))
            .map(|(role, _)| *role)
            .collect();
        let differ: Vec<Role> = (sums.iter().filter(|(_, sum)| sum.is_some()))
            .filter(|(role, sum)| *sum != open(*role))
            .map(|(role, _)| *role)
            .collect();
        if !unread.is_empty() || !differ.is_empty() {
            return Outcome::OtherFiles { differ, unread };
        }
        let channels = sums.iter().filter_map(|(role, _)| judged(*role));
        let channels = channels.map(|r| r.channel).collect();
        Outcome::Shown(Bound {
            judgement,
            path: self.result_path(slot),
            channels,
        })
    }
}

/// The results beside the recordings of `run`; none for a run from files of another kind.
#[must_use]
pub fn find(run: &Run) -> Results {
    let Some(inputs) = Inputs::of(run) else {
        return Results::default();
    };
    let slots = inputs.slots();
    let mut results = Results {
        slots: slots.iter().map(|&s| (s, None)).collect(),
        recording: inputs.recording().to_owned(),
        records: Vec::new(),
        marks: vec![Marks::default(); slots.len()],
    };
    for slot in slots {
        results.set(run, slot, inputs.look(slot));
    }
    results
}

/// The bytes of the regular file at `path`. Another one is not opened: a pipe would block for ever.
///
/// # Errors
/// That of the system, and for anything but a regular file.
pub fn read_regular(path: &Path) -> io::Result<Vec<u8>> {
    if !fs::metadata(path)?.is_file() {
        return Err(io::Error::other("is no regular file"));
    }
    fs::read(path)
}

/// [`Results::records`] of `channel`.
fn by_record(channel: &Channel) -> Vec<u32> {
    let last = channel.frames.iter().map(|f| f.record).max().unwrap_or(0);
    let mut out = vec![NO_FRAME; last as usize];
    for (i, frame) in (0..).zip(&channel.frames) {
        if let Some(at) = (frame.record as usize).checked_sub(1) {
            out[at] = i;
        }
    }
    out
}
