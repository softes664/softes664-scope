// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Which frames of a channel are in time with the ones beside them of their VL.

use super::vl_slots::{VlSlots, steps};
use super::{FrameIn, TemplateEntry, f};

/// The frames of a channel, each with the one before and the one after it of its VL.
///
/// Two frames are in time with each other when they are as far apart as the table puts the frames
/// that their SNs count between them, off by at most the allowed jitter.
pub(crate) struct Series<'a> {
    frames: &'a [FrameIn],
    /// Of each VL row.
    vls: Vec<VlSlots>,
    before: Vec<Option<usize>>,
    next: Vec<Option<usize>>,
    jitter_ns: i64,
}

impl<'a> Series<'a> {
    /// `frames` are in the order of [`FrameIn::at`]; `rows` is the number of VL rows with slots and
    /// `jitter_ns` the allowed jitter.
    pub(crate) fn new(
        frames: &'a [FrameIn],
        template: &[TemplateEntry],
        rows: usize,
        jitter_ns: i64,
    ) -> Self {
        let mut last: Vec<Option<usize>> = vec![None; rows];
        let mut before = vec![None; frames.len()];
        let mut next = vec![None; frames.len()];
        for (i, fr) in frames.iter().enumerate() {
            if let Some(last) = fr.row.and_then(|r| last.get_mut(usize::from(r))) {
                before[i] = last.replace(i);
                if let Some(b) = before[i] {
                    next[b] = Some(i);
                }
            }
        }
        Self {
            frames,
            vls: (0u16..)
                .take(rows)
                .map(|row| VlSlots::new(template, row))
                .collect(),
            before,
            next,
            jitter_ns,
        }
    }

    /// Whether frame `i`, in a slot of table entry `entry`, is in time with the next one of its VL,
    /// or would be if the End System had left out slots between the two, which their SNs do not
    /// count.
    pub(crate) fn next_in_time(&self, i: usize, entry: u16) -> bool {
        let own = self.frames[i];
        let vl = own.row.and_then(|r| self.vls.get(usize::from(r)));
        let (Some(j), Some(vl)) = (self.next[i], vl) else {
            return false;
        };
        let Some(k) = vl.number(entry) else {
            return false;
        };
        let next = self.frames[j];
        let before = self.before[i].map(|b| self.frames[b]);
        let before = before.map(|b| (b.sn, f(own.at - b.at)));
        let jitter = f(self.jitter_ns);
        vl.followed(k, own.sn, (next.sn, f(next.at - own.at)), before, jitter)
    }

    /// Whether frame `i`, in a slot of table entry `entry`, is in time with the one before or the
    /// next one of its VL.
    pub(crate) fn any_in_time(&self, i: usize, entry: u16) -> bool {
        self.in_time(i, self.before[i], entry) || self.in_time(i, self.next[i], entry)
    }

    fn in_time(&self, i: usize, other: Option<usize>, entry: u16) -> bool {
        let (own, vl) = (self.frames[i], self.frames[i].row.map(usize::from));
        let Some((j, vl)) = other.zip(vl.and_then(|r| self.vls.get(r))) else {
            return false;
        };
        let Some(k) = vl.number(entry) else {
            return false;
        };
        let other = self.frames[j];
        let there = if j > i {
            k + steps(own.sn, other.sn)
        } else {
            k - steps(other.sn, own.sn)
        };
        let due = vl.place(there).e_ns - vl.place(k).e_ns;
        (other.at - own.at).abs_diff(due) <= self.jitter_ns.unsigned_abs()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: i64 = 1_000_000;

    /// Row 0 due at 0, 1 and 5 ms, row 1 at 3 ms.
    fn template() -> Vec<TemplateEntry> {
        let due = [(0, 0), (1, 0), (3, 1), (5, 0)];
        (0u16..)
            .zip(due)
            .map(|(entry, (ms, row))| TemplateEntry {
                e_ns: ms * MS,
                entry,
                row,
            })
            .collect()
    }

    fn frame(at: i64, row: u16, sn: u8) -> FrameIn {
        FrameIn {
            y: at,
            at,
            row: Some(row),
            sn,
        }
    }

    #[test]
    fn frames_are_in_time_by_the_slots_their_sns_count() {
        let t = template();
        let frames = [
            frame(0, 0, 255),
            frame(MS + 50, 0, 1),
            frame(3 * MS, 1, 7),
            // SN 2 lost: the one after it is due in the next period
            frame(128 * MS, 0, 3),
            frame(129 * MS + 200, 0, 4),
        ];
        let s = Series::new(&frames, &t, 2, 100);
        assert!(s.next_in_time(0, 0), "1 ms apart, the SN past 255");
        assert!(!s.next_in_time(0, 1), "4 ms apart in the table");
        assert!(s.next_in_time(1, 1), "a lost frame counts");
        assert!(!s.next_in_time(3, 0), "200 ns off");
        assert!(s.any_in_time(3, 0), "the one before");
        assert!(!s.any_in_time(4, 1), "the last one is off");
        assert!(!s.any_in_time(2, 2), "alone in its VL");
        assert!(!s.any_in_time(0, 2), "an entry of another VL");
    }

    #[test]
    fn a_frame_is_followed_past_slots_left_out() {
        let t = template();
        for (at, next, followed) in [
            (5 * MS + 80, 2, true),
            (128 * MS, 2, true),
            (129 * MS, 2, true),
            (3 * MS, 2, false),
            (5 * MS + 120, 2, false),
            // the SNs count a frame between them
            (129 * MS, 3, false),
        ] {
            let frames = [frame(0, 0, 1), frame(at, 0, next)];
            let s = Series::new(&frames, &t, 2, 100);
            assert_eq!(s.next_in_time(0, 0), followed, "{at} ns, SN {next}");
        }
    }

    #[test]
    fn an_early_frame_is_not_followed_past_slots_left_out() {
        // one VL of 4 ms: the frame at 2.5 ms is early, and the one after it comes at 10.5 ms
        let t: Vec<TemplateEntry> = (0u16..32)
            .map(|entry| TemplateEntry {
                e_ns: i64::from(entry) * 4 * MS,
                entry,
                row: 0,
            })
            .collect();
        let frames = [
            frame(0, 0, 1),
            frame(2_500_000, 0, 2),
            frame(10_500_000, 0, 3),
        ];
        let s = Series::new(&frames, &t, 1, 100_000);
        for entry in 0..32 {
            assert!(!s.next_in_time(1, entry), "entry {entry}");
        }
        // without the frame before it, nothing tells that it is early
        let s = Series::new(&frames[1..], &t, 1, 100_000);
        assert!(s.next_in_time(0, 0) && s.next_in_time(0, 1));
    }

    #[test]
    fn a_frame_without_slots_is_in_time_with_none() {
        let mut frames = [frame(0, 0, 1), frame(MS, 0, 2)];
        for fr in &mut frames {
            fr.row = None;
        }
        let s = Series::new(&frames, &template(), 2, 100);
        assert!(!s.any_in_time(0, 0) && !s.any_in_time(1, 1));
    }
}
