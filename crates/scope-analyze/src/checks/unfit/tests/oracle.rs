// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The placements that are told by the texts of 144 to 147 and 154: every choice of frames in range
//! and of an entry for each, one frame after the other, each condition as it is written. Nothing
//! here is the program's own: the numbers of 145, whether two frames agree and whether a rate keeps
//! the spread within Ls are worked out anew, the last from every pair of frames, as a range of
//! rates that each pair narrows.
//!
//! A choice is given up at the first frame that breaks a condition for all that can follow. Of the
//! placements that a shift by whole repeats of the schedule makes the one is taken whose first
//! frame in range lies in the first repeat.
//!
//! It does not reach: captures of more than about 14 frames and tables of more than about 8 TX
//! entries of VLs that count, for the time it takes; a wrong reading of the texts that the program
//! shares; the choice of the capture, so which conditions it meets the tests count themselves.

use crate::checks::tolerances::Tolerances;

/// 10^9, and the rate tolerance of the End System in the same unit.
const ONE: i128 = 1_000_000_000;
const ES_RATE: i128 = 100_000;

/// A transmit VL: the time of its first entry in the period and its BAG, ns.
#[derive(Debug, Clone, Copy)]
pub(super) struct Sending {
    pub first_ns: i64,
    pub bag_ns: i64,
}

/// Which conditions a placement has to meet beside 146.
#[derive(Debug, Clone, Copy)]
pub(super) struct Asked {
    /// Those of 147.
    pub others: bool,
    /// Those of 154.
    pub ends: bool,
}

/// All of them.
pub(super) const ALL: Asked = Asked {
    others: true,
    ends: true,
};

/// The time of the entry of each ES frame that is in range, ns.
pub(super) type Entries = Vec<Option<i64>>;

/// A fraction with a denominator above 0.
type Fraction = (i128, i128);

/// Whether the one fraction is at most the other.
fn at_most(one: Fraction, other: Fraction) -> bool {
    one.0 * other.1 <= other.0 * one.1
}

/// Some frames of which a least number has to be in range.
struct Share {
    frames: Vec<usize>,
    least: usize,
}

/// A capture and its table, by the texts.
pub(super) struct Text<'a> {
    vls: &'a [Sending],
    /// The VL and the stamp in ns of each ES frame.
    frames: &'a [(Option<usize>, i64)],
    ls_ns: i128,
    t_ppb: i128,
    /// The largest BAG, after which the schedule repeats, ns.
    repeat_ns: i64,
    /// The frames of VLs that count, and the entries of these VLs in a period.
    counting: Vec<usize>,
    n: usize,
    /// Whether the VLs and the numbers of frames allow a placement to be told.
    pub is_possible: bool,
    /// The shares of 146.
    shares: Vec<Share>,
    /// Per ES frame the 2 x n frames around it (147).
    around: Vec<Vec<usize>>,
}

impl<'a> Text<'a> {
    pub(super) fn new(
        vls: &'a [Sending],
        frames: &'a [(Option<usize>, i64)],
        tolerances: &Tolerances,
    ) -> Text<'a> {
        let repeat_ns = vls.iter().map(|vl| vl.bag_ns).max().unwrap();
        // The frames of the VLs with a BAG above a time, and the entries of these VLs in 128 ms.
        let above = |least_ns: i128| -> (Vec<usize>, usize, usize) {
            let is_above = |vl: &Sending| i128::from(vl.bag_ns) > least_ns;
            let of = (0..frames.len()).filter(|&i| frames[i].0.is_some_and(|v| is_above(&vls[v])));
            let some = vls.iter().filter(|vl| is_above(vl));
            let entries = some.clone().map(|vl| 128_000_000 / vl.bag_ns).sum::<i64>();
            (
                of.collect(),
                usize::try_from(entries).unwrap(),
                some.count(),
            )
        };
        let (long, m, _) = above(i128::from(repeat_ns) - 1);
        let (ls_ns, t_ppb) = (i128::from(tolerances.ls_ns), i128::from(tolerances.t_ppb));
        let s_ns = longest_ns(frames, &long, 2 * m + 1).max(ls_ns);
        // W is above a BAG or at it exactly when the difference of the fractions is above the BAG
        // less 1: it is rounded up.
        let (fast, slow) = (ONE + t_ppb, ONE - t_ppb);
        let width =
            (s_ns + ls_ns) * (ONE + ES_RATE) * fast - (s_ns - ls_ns) * (ONE - ES_RATE) * slow;
        let w_ns = (width + fast * slow - 1).div_euclid(fast * slow);
        let (counting, n, vls_counting) = above(w_ns);
        let mut shares = Vec::new();
        for (list, half) in [(&long, m), (&counting, n)] {
            shares.extend(list.windows(2 * half + 1).map(|frames| Share {
                frames: frames.to_vec(),
                least: half + 1,
            }));
        }
        Text {
            vls,
            frames,
            ls_ns,
            t_ppb,
            repeat_ns,
            is_possible: i128::from(repeat_ns) > w_ns
                && (vls.len() == 1 || vls_counting >= 2)
                && long.len() > 2 * m
                && counting.len() > 2 * n,
            shares,
            around: (0..frames.len()).map(|x| around(&counting, n, x)).collect(),
            counting,
            n,
        }
    }

    /// Whether a VL counts.
    pub(super) fn counts(&self, frame: usize) -> bool {
        self.counting.contains(&frame)
    }

    /// The placements that meet 146 and what is `asked`, at most `most` of them.
    pub(super) fn placements(&self, asked: Asked, most: usize) -> Vec<Entries> {
        let mut found = Vec::new();
        if self.is_possible {
            let rates = (
                (ONE - self.t_ppb, ONE + ES_RATE),
                (ONE + self.t_ppb, ONE - ES_RATE),
            );
            self.choose(&mut Vec::new(), rates, asked, most, &mut found);
        }
        found
    }

    /// Tries every place of the next frame after `chosen`, whose frames in range have a spread of
    /// at most Ls under the rates 1 + r from the first to the second of `rates`.
    fn choose(
        &self,
        chosen: &mut Entries,
        rates: (Fraction, Fraction),
        asked: Asked,
        most: usize,
        found: &mut Vec<Entries>,
    ) {
        if found.len() >= most {
            return;
        }
        let next = chosen.len();
        if next == self.frames.len() {
            found.push(chosen.clone());
            return;
        }
        // Without 147 a frame of a VL that does not count changes nothing but the spread: when a
        // placement is found with it in range, so is one with it out of range.
        let entries = if asked.others || self.counts(next) {
            self.entries_of(next, chosen, rates)
        } else {
            Vec::new()
        };
        for (entry_ns, rates) in entries {
            chosen.push(Some(entry_ns));
            if self.holds(chosen, asked) {
                self.choose(chosen, rates, asked, most, found);
            }
            chosen.pop();
        }
        chosen.push(None);
        if self.holds(chosen, asked) {
            self.choose(chosen, rates, asked, most, found);
        }
        chosen.pop();
    }

    /// The entries at which the frame `next` can be in range beside those chosen, each with the
    /// rates that are left.
    fn entries_of(
        &self,
        next: usize,
        chosen: &Entries,
        rates: (Fraction, Fraction),
    ) -> Vec<(i64, (Fraction, Fraction))> {
        let (Some(vl), s_ns) = self.frames[next] else {
            return Vec::new();
        };
        let Some(last) = chosen.iter().rposition(Option::is_some) else {
            let first = self.entries_between(vl, 0, self.repeat_ns - 1);
            return first.into_iter().map(|e_ns| (e_ns, rates)).collect();
        };
        let last_ns = chosen[last].unwrap();
        let (from, to) = self.near(last_ns, self.frames[last].1, s_ns);
        let entries = self.entries_between(vl, from.max(last_ns), to);
        let left = |e_ns: i64| {
            let mut rates = rates;
            for (&(_, before_ns), at_ns) in self.frames.iter().zip(chosen) {
                if let Some(at_ns) = *at_ns {
                    let e = i128::from(e_ns - at_ns);
                    let s = i128::from(s_ns - before_ns);
                    // The delays s - e (1 + r) and 0 are at most Ls apart.
                    if e == 0 {
                        if s.abs() > self.ls_ns {
                            return None;
                        }
                        continue;
                    }
                    let (low, high) = ((s - self.ls_ns, e), (s + self.ls_ns, e));
                    if at_most(rates.0, low) {
                        rates.0 = low;
                    }
                    if at_most(high, rates.1) {
                        rates.1 = high;
                    }
                }
            }
            at_most(rates.0, rates.1).then_some(rates)
        };
        let each = entries.into_iter();
        each.filter_map(|e_ns| Some((e_ns, left(e_ns)?))).collect()
    }

    /// Times between which lies every entry at which a frame stamped `s_ns` agrees with one stamped
    /// `other_ns` at the entry `at_ns`: twice Ls and a thousandth of the step to either side.
    fn near(&self, at_ns: i64, other_ns: i64, s_ns: i64) -> (i64, i64) {
        let step_ns = s_ns - other_ns;
        let about_ns = 2 * i64::try_from(self.ls_ns).unwrap() + step_ns.abs() / 1000 + 2;
        (at_ns + step_ns - about_ns, at_ns + step_ns + about_ns)
    }

    /// The entries of `vl` from one time to another, over all periods.
    fn entries_between(&self, vl: usize, from_ns: i64, to_ns: i64) -> Vec<i64> {
        let Sending { first_ns, bag_ns } = self.vls[vl];
        let mut e_ns = first_ns + (from_ns - first_ns).div_euclid(bag_ns) * bag_ns;
        let mut entries = Vec::new();
        while e_ns <= to_ns {
            if e_ns >= from_ns {
                entries.push(e_ns);
            }
            e_ns += bag_ns;
        }
        entries
    }

    /// Whether the conditions hold that were not known before the last frame of `chosen`.
    fn holds(&self, chosen: &Entries, asked: Asked) -> bool {
        let last = chosen.len() - 1;
        let is_new = |frames: &[usize]| frames.iter().max() == Some(&last);
        let inside = |frames: &[usize]| frames.iter().filter(|&&i| chosen[i].is_some()).count();
        let mut shares = self.shares.iter().filter(|share| is_new(&share.frames));
        if !shares.all(|share| inside(&share.frames) >= share.least) {
            return false;
        }
        if asked.ends {
            let (first, end) = (
                &self.counting[..2],
                &self.counting[self.counting.len() - 2..],
            );
            if [first, end]
                .iter()
                .any(|two| is_new(two) && inside(two) == 0)
            {
                return false;
            }
        }
        !asked.others
            || (0..=last).all(|x| {
                let known_at = self.around[x].iter().copied().max().unwrap().max(x);
                known_at != last || self.is_at_no_other_place(x, chosen)
            })
    }

    /// Whether the frame `x` disagrees at every entry of its VL that 147 names with more than n of
    /// the frames around it.
    fn is_at_no_other_place(&self, x: usize, chosen: &Entries) -> bool {
        let (Some(vl), s_ns) = self.frames[x] else {
            return true;
        };
        if chosen[x].is_some() && self.counts(x) {
            return true;
        }
        let around = self.around[x].iter();
        let held: Vec<(i64, i64)> = around
            .filter_map(|&i| Some((chosen[i]?, self.frames[i].1)))
            .collect();
        // At an entry far from all of them it disagrees with each.
        if held.len() <= self.n {
            return false;
        }
        held.iter().all(|&(at_ns, other_ns)| {
            let (from, to) = self.near(at_ns, other_ns, s_ns);
            let entries = self.entries_between(vl, from, to).into_iter();
            let mut others = entries.filter(|&e_ns| chosen[x] != Some(e_ns));
            others.all(|e_ns| {
                let agreeing = held
                    .iter()
                    .filter(|&&frame| self.agree(frame, (e_ns, s_ns)));
                held.len() - agreeing.count() > self.n
            })
        })
    }

    /// Whether two frames, each the time of its entry and its stamp in ns, agree (144).
    pub(super) fn agree(&self, one: (i64, i64), other: (i64, i64)) -> bool {
        let (from, to) = if one.0 <= other.0 {
            (one, other)
        } else {
            (other, one)
        };
        let (e, s) = (i128::from(to.0 - from.0), i128::from(to.1 - from.1));
        (s + self.ls_ns) * (ONE + ES_RATE) >= e * (ONE - self.t_ppb)
            && (s - self.ls_ns) * (ONE - ES_RATE) <= e * (ONE + self.t_ppb)
    }
}

/// The longest time between two places at most `reach` apart in the list of 145: the long frames
/// and the two ends, these with the smallest and the largest stamp.
fn longest_ns(frames: &[(Option<usize>, i64)], long: &[usize], reach: usize) -> i128 {
    let last = frames.len() - 1;
    let places = (0..=last).filter(|i| [0, last].contains(i) || long.contains(i));
    let mut stamps: Vec<i64> = places.map(|i| frames[i].1).collect();
    let stamp = |frame: &(Option<usize>, i64)| frame.1;
    stamps[0] = frames.iter().map(stamp).min().unwrap();
    *stamps.last_mut().unwrap() = frames.iter().map(stamp).max().unwrap();
    let pairs =
        (0..stamps.len()).flat_map(|i| (i..stamps.len().min(i + reach + 1)).map(move |j| (i, j)));
    let longest = pairs.map(|(i, j)| (stamps[j] - stamps[i]).abs()).max();
    i128::from(longest.unwrap())
}

/// The frames of `counting` around the frame `x`, itself left out: `n` before and `n` after it or,
/// where one side has fewer, the first or the last 2 x n.
fn around(counting: &[usize], n: usize, x: usize) -> Vec<usize> {
    let others: Vec<usize> = counting.iter().copied().filter(|&i| i != x).collect();
    let before = others.iter().filter(|&&i| i < x).count();
    let after = others.len() - before;
    if others.len() < 2 * n {
        others
    } else if before < n {
        others[..2 * n].to_vec()
    } else if after < n {
        others[others.len() - 2 * n..].to_vec()
    } else {
        others[before - n..before + n].to_vec()
    }
}
