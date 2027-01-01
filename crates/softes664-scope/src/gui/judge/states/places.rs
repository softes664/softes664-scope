// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The lines of a result on the places of the frames of a [`Capture`] in the schedule and on its pairs of
//! copies, by what the schedule planned.

use std::fmt::Write as _;

use scope_core::model::Net;
use scope_core::table::PERIOD_NS;
use scope_core::table::{self, Table};
use scope_file::scenario::Planned;

use super::{Capture, START_NS};

/// How far each limit of a pair lies from the time between the two stamps, ns.
const PAIR_ERROR_NS: i64 = 9_114;

/// The lines of a capture for its results.
pub struct Places {
    /// Of A and of B behind the line `placement`: each frame at its entry.
    pub placed: [String; 2],
    /// The same: each frame without a place.
    pub unplaced: [String; 2],
    /// Of the comparison: the frames with a copy, then those whose copy the other network does not have
    /// as its link was lost.
    pub pairs: String,
}

impl Places {
    pub fn of(capture: &Capture) -> Self {
        let table = table::parse(&capture.table).expect("the table of the capture");
        let both = [Net::A, Net::B];
        Self {
            placed: both.map(|net| placed(&table, &capture.frames[net as usize])),
            unplaced: both.map(|net| {
                let mut out = String::new();
                for record in 1..=capture.frames[net as usize].len() {
                    writeln!(out, "unplaced {record}").expect("a string");
                }
                out
            }),
            pairs: pairs(capture),
        }
    }
}

/// The time that the schedule has for `frame`, ns.
fn due(frame: &Planned) -> i64 {
    frame.due_ns.expect("a frame of the schedule")
}

/// The words `PERIOD ENTRY` for the entry of `vl` at `due_ns`.
fn entry(table: &Table, vl: u16, due_ns: i64) -> String {
    let time_us = due_ns % PERIOD_NS / 1000;
    let mut entries = table.tx_entries();
    let entry = entries
        .find(|(_, e)| i64::from(e.time_us) == time_us && table.vls[usize::from(e.vl)].vl_id == vl);
    let (entry, _) = entry.expect("an entry of the VL");
    format!("{} {entry}", due_ns / PERIOD_NS)
}

fn placed(table: &Table, frames: &[Planned]) -> String {
    let n = frames.len();
    // the delays count from the frame that came first against its time
    let first = frames.iter().map(|p| p.t_ns - due(p)).min().unwrap_or(0);
    let delay = |p: &Planned| p.t_ns - due(p) - first;
    let spread = frames.iter().map(delay).max().unwrap_or(0);
    let mut out = format!(
        "part frames={n} openings=1\nsection frames={n} rate_ppb=0.00 spread_ns={spread}\n"
    );
    for (record, p) in (1..).zip(frames) {
        let entry = entry(table, p.vl, due(p));
        writeln!(out, "frame {record} {entry} {}", delay(p)).expect("a string");
    }
    out
}

fn pairs(capture: &Capture) -> String {
    let [a, b] = &capture.frames;
    let same = |p: &Planned, q: &Planned| (p.vl, p.nth) == (q.vl, q.nth);
    let mut out = String::new();
    // a copy comes a few frames before or after its number at most
    let mut near = 0;
    let mut alone = String::new();
    for (record, p) in (1..).zip(a) {
        let from = near;
        let found = b[from..].iter().take(200).position(|q| same(p, q));
        if let Some(i) = found {
            near = (from + i).saturating_sub(100);
            let apart = b[from + i].t_ns - p.t_ns;
            let (low, high) = (apart - PAIR_ERROR_NS, apart + PAIR_ERROR_NS);
            writeln!(out, "pair {record} {} {low} {high}", from + i + 1).expect("a string");
        } else if capture.in_lost_link(Net::B, p.t_ns) {
            writeln!(alone, "excused A {record}").expect("a string");
        }
    }
    out + &alone
}

/// The line of the fault `code` (`TIME-016`, `TIME-017`) at the entry of frame `nth` of `vl` on `net`,
/// which `count` entries or frames share.
pub fn at_entry(capture: &Capture, code: &str, (vl, nth): (u16, u32), count: u32) -> String {
    let table = table::parse(&capture.table).expect("the table of the capture");
    // the schedule is that of the whole capture, of which this frame may be gone
    let of_vl = table
        .tx_entries()
        .filter(|(_, e)| table.vls[usize::from(e.vl)].vl_id == vl);
    let times: Vec<i64> = of_vl.map(|(_, e)| i64::from(e.time_us) * 1000).collect();
    let n = u32::try_from(times.len()).expect("the entries of a period");
    let due_ns = i64::from(nth / n) * PERIOD_NS + times[(nth % n) as usize];
    let at = START_NS + due_ns;
    let at = format!("{}.{:09}", at / 1_000_000_000, at % 1_000_000_000);
    let place = format!("entry 1 {}", entry(&table, vl, due_ns));
    super::reason(
        code,
        &place,
        &format!("count={count} vl=0x{vl:04x} at={at}"),
    )
}
