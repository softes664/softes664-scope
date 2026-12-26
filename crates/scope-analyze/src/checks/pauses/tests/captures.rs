// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Random captures of a random schedule, cut into segments: the frames the placement is tried on.

use std::ops::Range;

use super::super::schedule::Schedule;
use super::super::sizes::{candidates, parts};
use super::super::{Seen, Tolerances};
use super::{Random, entries_of, random_vls_from};

/// Consecutive frames without a loss between them.
pub(super) struct Sent {
    /// The position the first one was sent on.
    pub position: u64,
    /// The stamps, from that of the first frame of the capture, ns.
    pub stamps: Vec<i64>,
}

/// A capture and what it is judged by.
pub(super) struct Drawn {
    /// The schedule, one a table may have.
    pub schedule: Schedule,
    /// The tolerances of a run, Ls below the smallest BAG.
    pub tolerances: Tolerances,
    /// The smallest BAG, ns.
    pub bag_ns: i64,
    /// The segments, a pause between two of them.
    pub segments: Vec<Sent>,
}

impl Drawn {
    /// The frames of segment `j`, the first one on `position`: the time of the entry, us, and the
    /// stamp, ns.
    pub(super) fn placed(&self, j: usize, position: u64) -> Vec<(i64, i64)> {
        let stamps = self.segments[j].stamps.iter();
        let e_us = |q| self.schedule.e_us(q).unwrap();
        stamps.zip(position..).map(|(&s, q)| (e_us(q), s)).collect()
    }

    /// The time from the last frame before segment `j` to its first one, ns.
    fn step_ns(&self, j: usize) -> i64 {
        self.segments[j].stamps[0] - self.segments[j - 1].stamps.last().unwrap()
    }

    /// The parts of the schedule in which the last segment, its first frame on `residue`, lies on a
    /// candidate of the pause before it.
    pub(super) fn last_parts(&self, residue: usize) -> Range<u64> {
        let last = self.segments.len() - 1;
        let earlier = &self.segments[last - 1];
        let end = earlier.position + u64::try_from(earlier.stamps.len()).unwrap();
        let step_ns = self.step_ns(last);
        let positions = candidates(&self.schedule, end - 1, step_ns, &self.tolerances).unwrap();
        parts(&self.schedule, &positions, residue).unwrap()
    }

    /// The frames as the placement sees them, each of the VL of its entry.
    pub(super) fn seen(&self) -> Vec<Seen> {
        let mut seen = Vec::new();
        for segment in &self.segments {
            for (i, (&stamp_ns, q)) in segment.stamps.iter().zip(segment.position..).enumerate() {
                seen.push(Seen {
                    vl: Some(self.schedule.entry(q).unwrap().vl),
                    stamp_ns,
                    losses_before: u64::from(i == 0),
                });
            }
        }
        seen
    }

    /// The residue of the position segment `j` was sent on in the repeated part.
    pub(super) fn residue(&self, j: usize) -> usize {
        let len = u64::try_from(self.schedule.repeat_len()).unwrap();
        usize::try_from(self.segments[j].position % len).unwrap()
    }
}

/// What a random capture is drawn from.
pub(super) struct Draw {
    /// The smallest BAG is 2 to this power ms at least.
    pub least_bag: u32,
    /// The largest number of VLs.
    pub most_vls: u32,
    /// The numbers of frames of the segments, for a schedule of so many entries in a period.
    pub lengths: fn(&mut Random, usize) -> Vec<usize>,
    /// The largest number of entries a pause takes, for a repeated part of so many entries and so
    /// many pauses.
    pub longest: fn(&mut Random, u32, usize) -> u32,
}

/// Two or three segments of 1 to 5 frames, too short to be judged, on schedules of any BAG.
pub(super) const FEW_FRAMES: Draw = Draw {
    least_bag: 0,
    most_vls: 5,
    lengths: |random, _| {
        let segments = 2 + random.below(2);
        let length = |_| 1 + usize::try_from(random.below(5)).unwrap();
        (0..segments).map(length).collect()
    },
    longest: |random, part, _| one_of(random, &[0, 1, 3 * part, 40 * part]),
};

/// The numbers of frames of `segments` segments long enough to be judged, for a schedule of
/// `entries` entries in a period.
pub(super) fn judged_lengths(random: &mut Random, entries: usize, segments: u32) -> Vec<usize> {
    let long = random.below(segments);
    let least = |j| if j == long { 2 * entries + 1 } else { entries };
    let more = |random: &mut Random| usize::try_from(random.below(4).saturating_sub(1)).unwrap();
    (0..segments).map(|j| least(j) + more(random)).collect()
}

/// One of `values`.
pub(super) fn one_of<T: Copy>(random: &mut Random, values: &[T]) -> T {
    values[usize::try_from(random.below(u32::try_from(values.len()).unwrap())).unwrap()]
}

/// A number of `range`.
fn within(random: &mut Random, range: Range<i64>) -> i64 {
    range.start + i64::from(random.below(u32::try_from(range.end - range.start).unwrap()))
}

/// Tolerances with Ls below `bag_ns`, in most draws at most a few ns below it.
fn random_tolerances(random: &mut Random, bag_ns: i64) -> Tolerances {
    let j_ns = within(random, 40_000..500_001);
    let t_ppb = one_of(random, &[0, 20_000, 100_000]);
    let clock_ns = (j_ns * t_ppb + 999_999_999) / 1_000_000_000;
    let most = (bag_ns - 1 - j_ns - clock_ns) / 2;
    let acc_ns = match random.below(8) {
        0 => most.min(2000),
        1 | 2 => within(random, 0..most + 1),
        _ => most - within(random, 0..3),
    };
    Tolerances {
        j_ns,
        ls_ns: j_ns + clock_ns + 2 * acc_ns,
        acc_ns,
        t_ppb,
    }
}

impl Draw {
    /// A random capture: a clock from standing still to near twice as fast, delays within and
    /// beyond the tolerances, in some captures later from a frame of each segment on, stamps that
    /// step back by at most twice their error, some captures with all stamps within that error, and
    /// some in which two sizes of a pause often fit one clock map until the last segments.
    pub(super) fn capture(&self, random: &mut Random) -> Drawn {
        let vls = random_vls_from(random, self.least_bag, self.most_vls);
        let bag_us = vls.iter().map(|&(bag_us, _)| bag_us).min().unwrap();
        let tolerances = random_tolerances(random, i64::from(bag_us) * 1000);
        let schedule = Schedule::new(entries_of(&vls).unwrap());
        let part = u32::try_from(schedule.repeat_len()).unwrap();
        let Tolerances {
            j_ns,
            ls_ns,
            acc_ns,
            ..
        } = tolerances;
        // The slope of the clock, ps of capture time per us.
        let clean = random.below(3) == 0;
        let slope = match random.below(8) {
            _ if clean => ls_ns * 10 / i64::from(bag_us) * within(random, 97..101),
            0 => 0,
            1 => within(random, 1..2_000),
            2 => within(random, 100_000..1_900_000),
            // Near the slope at which two sizes of a pause fit one clock map.
            3 => ls_ns * 10 / i64::from(bag_us) * within(random, 90..101),
            4 => 1_000_000,
            _ => within(random, 999_900..1_000_101),
        };
        let mut jitter = one_of(random, &[0, 5000, j_ns, 2 * j_ns, ls_ns, 2 * ls_ns]);
        if slope == 0 {
            jitter = jitter.min(2 * acc_ns);
        }
        if clean {
            jitter = jitter.min(20);
        }
        let jumps = random.below(3) == 0;
        let mut position = u64::from(random.below(part));
        let start_us = schedule.e_us(position).unwrap();
        let (mut latest, mut first) = (i64::MIN, None);
        let mut segments = Vec::new();
        let lengths = (self.lengths)(random, schedule.len());
        for (j, &frames) in lengths.iter().enumerate() {
            if j > 0 {
                let most = (self.longest)(random, part, lengths.len() - 1);
                position += u64::from(random.below(most + 1));
            }
            // How late the frames are before and from `jump_at` on.
            let (before, after) = if clean && j > 0 && j + 3 >= lengths.len() {
                let before = within(random, 0..ls_ns);
                (before, before + within(random, ls_ns / 2..ls_ns))
            } else if jumps && slope > 0 {
                (0, within(random, 0..ls_ns + 1))
            } else {
                (0, 0)
            };
            let jump_at = random.below(u32::try_from(frames).unwrap());
            let begin = position;
            let mut stamps = Vec::new();
            for i in 0..u32::try_from(frames).unwrap() {
                let e_us = schedule.e_us(position).unwrap() - start_us;
                let late = if i < jump_at { before } else { after };
                let late = late + within(random, 0..jitter + 1);
                let s = (e_us * slope / 1000 + late).max(latest.saturating_sub(2 * acc_ns));
                latest = latest.max(s);
                stamps.push(s - *first.get_or_insert(s));
                position += 1;
            }
            segments.push(Sent {
                position: begin,
                stamps,
            });
        }
        Drawn {
            schedule,
            tolerances,
            bag_ns: i64::from(bag_us) * 1000,
            segments,
        }
    }
}
