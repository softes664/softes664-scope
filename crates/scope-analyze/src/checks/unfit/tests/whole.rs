// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! What the result file of a whole run says of what does not fit, by the texts of 144 to 154: the
//! oracles of the parts put together, for small captures of the kit's table with seeded faults.
//!
//! It does not reach: captures of more than about 15 frames and tables of more VLs, for the time it
//! takes; a wrong reading of the texts that the program shares.

use scope_decode::table::{PERIOD_US, Table};

use super::super::super::pauses::tests::oracle::first_without_a_fit;
use super::super::super::pauses::{Schedule, Seen, tx_entries};
use super::lines::{Lines, Said, by_text};
use super::oracle::{ALL, Entries, Sending, Text};
use super::told::{Frame, Vl, seeded_frames, sendings};
use super::{close, told};
use crate::checks::testkit::{self, Random, Rec};
use crate::checks::tolerances::Tolerances;
use crate::cli::Net;

/// The transmit VLs of the kit's table on network A, its first three VL records.
const VLS: [Vl; 3] = [(128, 1000), (128, 2000), (64, 3000)];

/// The limits of the kit's runs on network A: J is 40 000 ns and the 148 + 84 + 220 bytes of its
/// VLs at 80 ns, Ls 1 + 2 x 2000 ns more.
const TOLERANCES: Tolerances = Tolerances {
    j_ns: 76_160,
    ls_ns: 80_161,
    acc_ns: 2000,
    t_ppb: 5000,
};

/// A period of the kit's table on network A has so many TX entries.
const ENTRIES: usize = 4;

/// A small capture of the kit's table, one record in it of another sender.
pub(crate) struct Small {
    pub recs: Vec<Rec>,
    /// The losses marked, each with the index of its record.
    pub marks: Vec<(usize, u32)>,
    /// The VL and the stamp of each ES frame.
    frames: Vec<Frame>,
    /// Their record numbers.
    records: Vec<usize>,
    /// The losses marked after the ES frame before each and up to it.
    losses: Vec<u64>,
}

/// What the file says.
pub(crate) struct ByTexts {
    /// The word of the placement line.
    pub fits: &'static str,
    /// Whether a placement is told.
    pub is_told: bool,
    /// The lines between that one and the reasons; `None` when a placement fits.
    pub lines: Option<Vec<String>>,
    /// The reasons of 050 and 149 to 153, in their order.
    pub reasons: Vec<String>,
}

/// The place of a reason in the order of the file.
type Rank = (u8, i64);

impl Small {
    /// The capture of `seed`, of 9 to 14 entries with up to three faults, in about half of them
    /// losses marked at up to three places.
    pub(crate) fn seeded(seed: u64) -> Small {
        let mut random = Random(seed);
        let mut frames = seeded_frames(&VLS, &TOLERANCES, &mut random);
        let mut below = |n: usize| usize::try_from(random.next()).unwrap() % n;
        // A frame lost with the link, by the index of the one after it.
        let lost = (below(3) == 0).then(|| 1 + below(frames.len() - 2));
        if let Some(lost) = lost {
            frames.remove(lost);
        }
        let table = testkit::sample();
        let sent = testkit::run(&table, 16);
        let mut of_vl = [0, 1, 2].map(|vl| sent.iter().filter(move |frame| frame.vl == vl));
        let mut recs: Vec<Rec> = Vec::new();
        for &(vl, stamp_ns) in &frames {
            let data = if let Some(vl) = vl {
                of_vl[vl].next().unwrap().data.clone()
            } else {
                // A VL the table does not have.
                let mut data = sent[0].data.clone();
                data[5] = 0x99;
                data
            };
            recs.push(Rec { stamp_ns, data });
        }
        let foreign = below(recs.len());
        let mut other = recs[foreign].clone();
        other.data[6] = 0;
        recs.insert(foreign, other);
        let index = |frame: usize| frame + usize::from(frame >= foreign);
        let mut marks: Vec<(usize, u32)> =
            lost.map(|frame| (index(frame), 1)).into_iter().collect();
        // Half of the others at the longest step.
        let step_ns = |record: &usize| recs[*record].stamp_ns - recs[record - 1].stamp_ns;
        let longest = (1..recs.len()).max_by_key(step_ns).unwrap();
        for _ in 0..[0, 0, 0, 1, 2][below(5)] {
            marks.push(([longest, below(recs.len())][below(2)], 1));
        }
        marks.sort_unstable();
        marks.dedup();
        let losses = (0..frames.len()).map(|frame| {
            let from = frame.checked_sub(1).map_or(0, |before| index(before) + 1);
            let between = marks
                .iter()
                .filter(|m| (from..=index(frame)).contains(&m.0));
            between.map(|m| u64::from(m.1)).sum()
        });
        Small {
            losses: losses.collect(),
            records: (0..frames.len()).map(|frame| index(frame) + 1).collect(),
            recs,
            marks,
            frames,
        }
    }

    /// The place and the reason of `code`, its kind and requirement in it, at ES frame `frame`.
    fn at_frame(&self, code: &str, frame: usize, values: &str) -> (Rank, String) {
        let record = self.records[frame];
        let line = format!("reason {code} frame {record}{values}");
        ((0, i64::try_from(record).unwrap()), line)
    }

    /// The first ES frame after a pause.
    fn first_pause(&self) -> Option<usize> {
        (1..self.frames.len()).find(|&frame| self.losses[frame] > 0)
    }

    /// What the file says of this capture by the texts.
    pub(crate) fn by_texts(&self) -> ByTexts {
        let table = testkit::sample();
        let vls = sendings(&VLS);
        let too_close = self.too_close(&vls);
        let has_enough = self.frames.len() > 2 * ENTRIES;
        // 114.
        let is_taken = !too_close.fails || (self.first_pause().is_none() && has_enough);
        let fits = if !is_taken {
            "none"
        } else if self.first_without_a_fit(self.frames.len(), &[]).is_none() {
            "yes"
        } else {
            "no"
        };
        let mut reasons: Vec<(Rank, String)> = Vec::new();
        if fits == "no" {
            let line = "reason failure TIME-013 TOR-TXCAP-050 run".to_owned();
            reasons.push(((2, 0), line));
        }
        let mut told_vls = Vec::new();
        let (mut lines, mut is_told) = (None, false);
        if fits != "yes" {
            let placements = Text::new(&vls, &self.frames, &TOLERANCES).placements(ALL, 2);
            assert!(placements.len() < 2, "{:?}", self.frames);
            if let Some(entries) = placements.first() {
                is_told = true;
                let t_ppb = TOLERANCES.t_ppb;
                let said = by_text(&vls, &self.frames, &self.losses, entries, t_ppb);
                told_vls = self.told(&table, entries, &said, &mut reasons);
                lines = Some(self.lines_told(&table, &said));
            } else {
                reasons.extend(self.not_determined(&too_close));
                let unplaced = self.records.iter().map(|r| format!("unplaced {r}"));
                lines = Some(unplaced.collect());
            }
        }
        let close = too_close.reasons.into_iter();
        let close = close.filter(|(vl, _)| !told_vls.contains(vl));
        reasons.extend(close.map(|(_, reason)| reason));
        let code = |line: &str| line.split(' ').nth(2).unwrap().to_owned();
        reasons.sort_by_cached_key(|(rank, line)| (*rank, code(line)));
        ByTexts {
            fits,
            is_told,
            lines,
            reasons: reasons.into_iter().map(|(_, line)| line).collect(),
        }
    }

    /// The first of the first `count` frames with which no placement fits those up to it, the
    /// stamps of `left_out` aside.
    fn first_without_a_fit(&self, count: usize, left_out: &[usize]) -> Option<usize> {
        let schedule = Schedule::new(tx_entries(&testkit::sample(), Net::A));
        let mut seen: Vec<Seen> = told::seen(&self.frames[..count]);
        for (frame, &losses) in seen.iter_mut().zip(&self.losses) {
            frame.losses_before = losses;
        }
        first_without_a_fit(&schedule, &seen, &TOLERANCES, left_out)
    }

    /// What 152 and 153 say of each VL.
    fn too_close(&self, vls: &[Sending]) -> Close {
        let mut all = Close::default();
        for (vl, sending) in vls.iter().enumerate() {
            let of_vl = |&frame: &usize| self.frames[frame].0 == Some(vl);
            let frames: Vec<usize> = (0..self.frames.len()).filter(of_vl).collect();
            let stamps: Vec<i64> = frames.iter().map(|&frame| self.frames[frame].1).collect();
            let close = close::by_text(&stamps, sending.bag_ns, TOLERANCES);
            all.fails |= !close.named.is_empty() || close.open.is_some();
            let named = close
                .named
                .iter()
                .map(|n| ("failure TIME-020 TOR-TXCAP-152", n));
            let open = close
                .open
                .iter()
                .map(|n| ("failure TIME-021 TOR-TXCAP-153", n));
            for (code, found) in named.chain(open) {
                let values = format!(
                    " other={} distance={} least={}",
                    self.records[frames[found.other]], found.distance_ns, found.least_ns
                );
                let reason = self.at_frame(code, frames[found.frame], &values);
                all.reasons.push((vl, reason));
            }
            all.named
                .extend(close.named.iter().map(|n| frames[n.frame]));
            let open = close.open.iter();
            all.open
                .extend(open.map(|n| [frames[n.frame], frames[n.other]]));
        }
        all
    }

    /// The reason of 150, if there is one.
    fn not_determined(&self, close: &Close) -> Option<(Rank, String)> {
        let pause = self.first_pause().filter(|_| close.fails);
        let count = pause.unwrap_or(self.frames.len());
        let first = self.first_without_a_fit(count, &close.named);
        let fits_without = |&frame: &usize| {
            let left_out = [&close.named[..], &[frame]].concat();
            self.first_without_a_fit(count, &left_out).is_none()
        };
        let is_mended = match &close.open[..] {
            [two] => two.iter().any(fits_without),
            _ => false,
        };
        match first {
            Some(first) if !is_mended => {
                let code = "not-judged TIME-018 TOR-TXCAP-150";
                Some(self.at_frame(code, first, ""))
            }
            _ => pause.map(|_| {
                let line = "reason not-judged TIME-019 TOR-TXCAP-150 run".to_owned();
                ((2, 0), line)
            }),
        }
    }

    /// Adds the reasons of a placement told to `reasons`, whose lines say `said`; gives the VLs
    /// with a frame out of range or an entry of several.
    fn told(
        &self,
        table: &Table,
        entries: &Entries,
        said: &Lines,
        reasons: &mut Vec<(Rank, String)>,
    ) -> Vec<usize> {
        let mut vls = Vec::new();
        for (frame, (entry, line)) in entries.iter().zip(&said.frames).enumerate() {
            let (None, Some((_, distance_ns)), Some(vl)) = (entry, line, self.frames[frame].0)
            else {
                continue;
            };
            let code = if *distance_ns < 0 {
                "failure TIME-014 TOR-TXCAP-151"
            } else {
                "failure TIME-015 TOR-TXCAP-151"
            };
            let vl_id = table.vls[vl].vl_id;
            let values = format!(" vl=0x{vl_id:04x} distance={distance_ns}");
            reasons.push(self.at_frame(code, frame, &values));
            vls.push(vl);
        }
        for (code, all) in [("TIME-016", &said.missing), ("TIME-017", &said.shared)] {
            for found in all {
                let (period, entry, vl) = place(table, found.e_ns);
                let (count, at, vl_id) = (found.number, time(found.at_ns), table.vls[vl].vl_id);
                let line = format!(
                    "reason failure {code} TOR-TXCAP-149 entry 1 {period} {entry} \
                     count={count} vl=0x{vl_id:04x} at={at}"
                );
                reasons.push(((1, found.e_ns), line));
                if code == "TIME-017" {
                    vls.push(vl);
                }
            }
        }
        vls
    }

    /// The lines of a placement told that say `said`.
    fn lines_told(&self, table: &Table, said: &Lines) -> Vec<String> {
        let count = self.frames.len();
        let rate = said.rate_hundredths;
        let sign = if rate < 0 { "-" } else { "" };
        let (whole, rest) = (rate.abs() / 100, rate.abs() % 100);
        let mut lines = vec![
            // The largest BAG is the period.
            format!("part frames={count} openings=1"),
            format!(
                "section frames={count} rate_ppb={sign}{whole}.{rest:02} spread_ns={}",
                said.spread_ns
            ),
        ];
        lines.extend(self.records.iter().zip(&said.frames).map(|(record, at)| {
            let Some((e_ns, delay_ns)) = *at else {
                return format!("stray {record}");
            };
            let (period, entry, _) = place(table, e_ns);
            format!("frame {record} {period} {entry} {delay_ns}")
        }));
        lines.extend(said.lost.iter().map(
            |&Said {
                 e_ns,
                 number,
                 at_ns,
             }| {
                let (period, entry, _) = place(table, e_ns);
                format!("lost 1 {period} {entry} {number} {}", time(at_ns))
            },
        ));
        lines
    }
}

/// The frames of all VLs that are too close.
#[derive(Default)]
struct Close {
    /// Whether a VL fails 091.
    fails: bool,
    /// Each reason with its VL.
    reasons: Vec<(usize, (Rank, String))>,
    /// The frames named by 152.
    named: Vec<usize>,
    /// The two frames of each reason of 153.
    open: Vec<[usize; 2]>,
}

/// The period, the index in `table` and the VL record of the entry at `e_ns`.
fn place(table: &Table, e_ns: i64) -> (i64, usize, usize) {
    let period_us = i64::from(PERIOD_US);
    let (period, time_us) = (e_ns / 1000 / period_us, e_ns / 1000 % period_us);
    let entries = &table.entries;
    let index = entries.iter().position(|e| i64::from(e.time_us) == time_us);
    let index = index.unwrap();
    (period, index, usize::from(entries[index].vl))
}

/// A stamp as it is written.
fn time(at_ns: i64) -> String {
    if at_ns < 0 {
        return "none".to_owned();
    }
    format!("{}.{:09}", at_ns / 1_000_000_000, at_ns % 1_000_000_000)
}
