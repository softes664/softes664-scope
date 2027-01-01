// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The schedule of the table laid over a channel, as a result of the analyzer places its frames: the
//! time of every entry, the frames on it, and the entries without a frame between them.

use std::ops::Range;

use crate::model::{Channel, Net, idx32};
use crate::table::{PERIOD_NS, Table};

/// The frame at `frame` in the channel and its entry of the schedule.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Line {
    /// Index of the frame in [`Channel::frames`].
    pub frame: u32,
    /// Period of the entry.
    pub period: u32,
    /// Index of the entry among all entries of the table.
    pub entry: u32,
    /// Time of the frame less that of the entry, ns; `None` when it is not known.
    pub delay_ns: Option<i64>,
    /// The frame came at the time of the entry: it is not out of range.
    pub in_range: bool,
}

/// Entries without a frame that are a fault.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Missed {
    /// Period of the first one.
    pub period: u32,
    /// Index of the first one among all entries of the table.
    pub entry: u32,
    /// How many transmit entries of the network follow each other from there on.
    pub count: u32,
}

/// A transmit entry of the schedule in the recording.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Due {
    /// Its time on the axis of the run, ns.
    pub t_ns: i64,
    /// Its period.
    pub period: u32,
    /// Its index among all entries of the table.
    pub entry: u32,
    /// Index of its frame, of several the first in the file; `None` for an entry without one.
    pub frame: Option<u32>,
    /// Its frame is missing, and that is a fault.
    pub fault: bool,
}

/// The entries of the schedule in a channel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layer {
    entries: Vec<Tx>,
    rows: Vec<Vec<Due>>,
    /// Per frame of the channel.
    places: Vec<Option<Place>>,
    /// Row, index there and frame of the frames on an entry behind its first one, sorted.
    others: Vec<(u32, u32, u32)>,
}

/// A transmit entry of the table on the network of the channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Tx {
    entry: u32,
    /// Its time in the period, ns.
    time_ns: i64,
    /// The row of its VL.
    row: u32,
}

/// Where the entry of a frame is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Place {
    row: u32,
    index: u32,
    delay_ns: i64,
}

/// A [`Line`] with the time of its entry.
struct Placed {
    /// Number of the entry among the transmit entries of all periods.
    at: u64,
    t_ns: i64,
    delay_ns: i64,
    frame: u32,
    in_range: bool,
}

/// How far the time of a later entry may lie before that of an earlier one, ns: a delay is rounded to
/// whole ns, up or down, and two entries can have one time.
const ROUNDED_NS: i64 = 2;

/// The most periods of a layer times the entries of a period: 512 MiB of [`Due`], so that a silence of
/// months does not take all memory. A capture has two networks, and who draws a layer copies the times of
/// its empty entries. A pause of an hour fits with about 580 entries a period.
const MOST_ENTRIES: u64 = (512 << 20) / size_of::<Due>() as u64;

impl Layer {
    /// The schedule of `table` on `net` over `channel`: the entries that `lines` name, and those without
    /// a frame between the first and the last frame in range. Those of `missed` are faults.
    ///
    /// `None` when nothing is placed, and when the lines cannot be right: a frame that the channel does
    /// not have or that comes twice, an entry that sends nothing on `net`, a delay that is not known or
    /// above a period, times against the order of the schedule, far more periods than the recording lasts.
    /// Also `None` for more entries than 512 MiB hold, and for a table whose transmit entries on `net` are
    /// not in the order of their times or not all inside the period.
    #[must_use]
    pub fn of(
        channel: &Channel,
        table: &Table,
        net: Net,
        lines: &[Line],
        missed: &[Missed],
    ) -> Option<Self> {
        let entries = tx_entries(channel, table, net)?;
        let placed = placed(channel, &entries, lines)?;
        let of = |m: &Missed| {
            let first = position(&entries, m.period, m.entry)?;
            Some(first..first + u64::from(m.count))
        };
        let faults = merged(missed.iter().map(of).collect::<Option<Vec<_>>>()?);
        let mut layer = Self {
            entries,
            rows: vec![Vec::new(); channel.vls.len()],
            places: vec![None; channel.frames.len()],
            others: Vec::new(),
        };
        layer.fill(&placed, &faults)?;
        layer.others.sort_unstable();
        Some(layer)
    }

    /// The entries of the VL row `row`, in the order of the schedule: their times never go back.
    #[must_use]
    pub fn row(&self, row: usize) -> &[Due] {
        self.rows.get(row).map_or(&[], Vec::as_slice)
    }

    /// The entry of the frame `frame` of the channel, and how late after its time the frame came, ns.
    #[must_use]
    pub fn place(&self, frame: u32) -> Option<(&Due, i64)> {
        let place = (*self.places.get(frame as usize)?)?;
        let due = self.row(place.row as usize).get(place.index as usize)?;
        Some((due, place.delay_ns))
    }

    /// VL row and index there of the entry `entry` in `period`; `None` for one outside the layer.
    #[must_use]
    pub fn find(&self, period: u32, entry: u32) -> Option<(usize, usize)> {
        let at = self.entries.binary_search_by_key(&entry, |tx| tx.entry);
        let row = self.entries.get(at.ok()?)?.row as usize;
        let due = self.row(row);
        let index = due.binary_search_by_key(&(period, entry), |d| (d.period, d.entry));
        Some((row, index.ok()?))
    }

    /// All frames on the entry `index` of the VL row `row`, in the order of the file.
    pub fn frames_on(&self, row: usize, index: usize) -> impl Iterator<Item = u32> {
        let first = self.row(row).get(index).and_then(|due| due.frame);
        let entry = (idx32(row), idx32(index));
        let from = self.others.partition_point(|&(r, i, _)| (r, i) < entry);
        let others = self.others.get(from..).unwrap_or_default().iter();
        let others = others.take_while(move |&&(r, i, _)| (r, i) == entry);
        first.into_iter().chain(others.map(|&(.., frame)| frame))
    }

    /// Puts the entries of `placed` and those without a frame between them into the rows; `None` when a
    /// frame comes twice.
    fn fill(&mut self, placed: &[Placed], faults: &[Range<u64>]) -> Option<()> {
        let in_range = |p: &&Placed| p.in_range;
        let first = placed.iter().find(in_range).map_or(u64::MAX, |p| p.at);
        let last = placed.iter().rfind(in_range).map_or(0, |p| p.at);
        let mut before: Option<&Placed> = None;
        for p in placed {
            if before.is_none_or(|b| b.at != p.at) {
                if let Some(b) = before.filter(|b| b.at >= first && p.at <= last) {
                    self.fill_between(b, p, faults);
                }
                self.push(p.at, p.t_ns, Some(p.frame), false);
            } else {
                let row = self.tx(p.at).row;
                let index = idx32(self.rows[row as usize].len() - 1);
                self.others.push((row, index, p.frame));
            }
            let row = self.tx(p.at).row;
            let place = Place {
                row,
                index: idx32(self.rows[row as usize].len() - 1),
                delay_ns: p.delay_ns,
            };
            let of_frame = self.places.get_mut(p.frame as usize)?;
            if of_frame.replace(place).is_some() {
                return None;
            }
            before = Some(p);
        }
        Some(())
    }

    /// Puts the entries between those of `a` and `b` into the rows, their times in proportion to the
    /// schedule.
    fn fill_between(&mut self, a: &Placed, b: &Placed, faults: &[Range<u64>]) {
        let from = self.schedule_ns(a.at);
        let scheduled = i128::from(self.schedule_ns(b.at) - from);
        let recorded = i128::from(b.t_ns) - i128::from(a.t_ns);
        for at in a.at + 1..b.at {
            let after = i128::from(self.schedule_ns(at) - from);
            // all of them at one time of the table: at that of `a`
            let after = (after * recorded).checked_div(scheduled).unwrap_or(0);
            let t_ns = i64::try_from(i128::from(a.t_ns) + after).unwrap_or(b.t_ns);
            let next = faults.partition_point(|f| f.end <= at);
            let fault = faults.get(next).is_some_and(|f| f.contains(&at));
            self.push(at, t_ns, None, fault);
        }
    }

    fn push(&mut self, at: u64, t_ns: i64, frame: Option<u32>, fault: bool) {
        let Tx { entry, row, .. } = self.tx(at);
        let period = self.period(at);
        self.rows[row as usize].push(Due {
            t_ns,
            period,
            entry,
            frame,
            fault,
        });
    }

    /// The entry of the table at the position `at`.
    fn tx(&self, at: u64) -> Tx {
        self.entries[(at % self.entries.len() as u64) as usize]
    }

    /// The period of the position `at`.
    fn period(&self, at: u64) -> u32 {
        (at / self.entries.len() as u64) as u32
    }

    /// The time of the position `at` from the start of period 0, ns.
    fn schedule_ns(&self, at: u64) -> i64 {
        i64::from(self.period(at)) * PERIOD_NS + self.tx(at).time_ns
    }
}

/// The transmit entries of `table` on `net`; `None` when a VL has no row, a time goes back or one is not
/// inside the period.
fn tx_entries(channel: &Channel, table: &Table, net: Net) -> Option<Vec<Tx>> {
    let rows: Vec<Option<usize>> = (table.vls.iter())
        .map(|v| channel.vls.iter().position(|row| row.vl_id == v.vl_id))
        .collect();
    let on_net = |vl: u16| table.vls[usize::from(vl)].transmits_on(net.bit());
    let entries = table.tx_entries().filter(|(_, e)| on_net(e.vl));
    let entries = entries.map(|(i, e)| {
        Some(Tx {
            entry: idx32(i),
            time_ns: i64::from(e.time_us) * 1000,
            row: idx32(rows[usize::from(e.vl)]?),
        })
    });
    let entries = entries.collect::<Option<Vec<_>>>()?;
    let inside = entries.last().is_none_or(|tx| tx.time_ns < PERIOD_NS);
    (inside && entries.is_sorted_by_key(|tx| tx.time_ns)).then_some(entries)
}

/// The number of `entry` in `period` among the entries of all periods; `None` for one not of `entries`.
fn position(entries: &[Tx], period: u32, entry: u32) -> Option<u64> {
    let index = entries.binary_search_by_key(&entry, |tx| tx.entry).ok()?;
    Some(u64::from(period) * entries.len() as u64 + index as u64)
}

/// `ranges` in their order, those that overlap or touch as one.
fn merged(mut ranges: Vec<Range<u64>>) -> Vec<Range<u64>> {
    ranges.sort_unstable_by_key(|r| r.start);
    let mut out: Vec<Range<u64>> = Vec::with_capacity(ranges.len());
    for range in ranges {
        match out.last_mut() {
            Some(last) if range.start <= last.end => last.end = last.end.max(range.end),
            _ => out.push(range),
        }
    }
    out
}

/// Whether `periods` periods with `entries` entries each are too many for a layer.
fn too_many(periods: u64, entries: usize) -> bool {
    periods.saturating_mul(entries as u64) > MOST_ENTRIES
}

/// `lines` in the order of the schedule, with the times of their entries; `None` as [`Layer::of`] has it.
fn placed(channel: &Channel, entries: &[Tx], lines: &[Line]) -> Option<Vec<Placed>> {
    let of = |line: &Line| {
        // no BAG is above a period, so no frame is farther from an entry of its VL
        let known = |d: &i64| d.unsigned_abs() <= PERIOD_NS.unsigned_abs();
        let delay_ns = line.delay_ns.filter(known)?;
        let frame = channel.frames.get(line.frame as usize)?;
        Some(Placed {
            at: position(entries, line.period, line.entry)?,
            t_ns: frame.t_ns.checked_sub(delay_ns)?,
            delay_ns,
            frame: line.frame,
            in_range: line.in_range,
        })
    };
    let mut placed = lines.iter().map(of).collect::<Option<Vec<_>>>()?;
    placed.sort_by_key(|p| p.at); // stable: the frames of one entry stay in the order of the file
    let period = |p: &Placed| p.at / entries.len() as u64;
    let periods = period(placed.last()?) - period(placed.first()?);
    let (first, last) = (channel.frames.first()?, channel.frames.last()?);
    let recorded = last.t_ns.abs_diff(first.t_ns) / PERIOD_NS.unsigned_abs();
    if periods > 2 * recorded + 16 || too_many(periods + 1, entries.len()) {
        return None;
    }
    let mut before = placed.first()?.t_ns;
    for p in &mut placed {
        if p.t_ns < before.saturating_sub(ROUNDED_NS) {
            return None;
        }
        p.t_ns = p.t_ns.max(before);
        before = p.t_ns;
    }
    Some(placed)
}

#[cfg(test)]
mod tests;
