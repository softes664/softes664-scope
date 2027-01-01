// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! What the lines of a placement told say, by the texts of 148, 149 and 151: the rate and the
//! spread from every pair of frames in range, the moments as fractions, each TX entry between the
//! first and the last frame in range looked at one after the other. Nothing here is the program's
//! own; which frames are in range at which entries is given.
//!
//! It does not reach: long captures, for the time it takes, and a wrong reading of the texts that
//! the program shares.

use super::oracle::{Entries, Sending};

/// 10^9, and the rate tolerance of the End System in the same unit.
const ONE: i128 = 1_000_000_000;
const ES_RATE: i128 = 100_000;

/// An entry with what a line says of it: its time from the start of period 0, ns, a number (a
/// delay, or how many entries or frames there are) and its moment, ns, rounded down.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Said {
    pub e_ns: i64,
    pub number: i64,
    pub at_ns: i64,
}

/// The lines.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Lines {
    pub rate_hundredths: i128,
    pub spread_ns: i128,
    /// Per ES frame its entry and its delay, for one of no VL none.
    pub frames: Vec<Option<(i64, i64)>>,
    pub lost: Vec<Said>,
    pub missing: Vec<Said>,
    pub shared: Vec<Said>,
}

/// A map of the time e of an entry in ns: e x `p` / `q`, and `c` / `q` more.
#[derive(Clone, Copy)]
struct Map {
    p: i128,
    q: i128,
    c: i128,
}

impl Map {
    /// The stamp `s_ns` less the moment of `e_ns`, times q.
    fn distance(self, e_ns: i64, s_ns: i64) -> i128 {
        i128::from(s_ns) * self.q - self.p * i128::from(e_ns) - self.c
    }

    /// The moment of `e_ns`, rounded down.
    fn at_ns(self, e_ns: i64) -> i64 {
        i64::try_from((self.p * i128::from(e_ns) + self.c).div_euclid(self.q)).unwrap()
    }

    /// A number of q-ths, rounded away from 0.
    fn away(self, number: i128) -> i64 {
        let up = (number.abs() + self.q - 1) / self.q;
        i64::try_from(up * number.signum()).unwrap()
    }
}

/// The largest less the smallest delay of `points` under the slope `p` / `q`, times q, and the
/// smallest.
fn spread(points: &[(i64, i64)], (p, q): (i128, i128)) -> (i128, i128) {
    let delays = points
        .iter()
        .map(|&(e, s)| i128::from(s) * q - p * i128::from(e));
    let (least, most) = (delays.clone().min().unwrap(), delays.max().unwrap());
    (most - least, least)
}

/// The map of 148 over `points`, each an entry and a stamp in ns: of all chords, the two bounds and
/// the rate 0 the one of the smallest spread, then the nearest to the rate 0. The spread is convex
/// in the rate and bends at the chords alone, so no other rate is better.
fn map(points: &[(i64, i64)], t_ppb: i64) -> (Map, i128) {
    let t = i128::from(t_ppb);
    let (low, high) = ((ONE - t, ONE + ES_RATE), (ONE + t, ONE - ES_RATE));
    let at_most = |a: (i128, i128), b: (i128, i128)| a.0 * b.1 <= b.0 * a.1;
    let chord = |a: &(i64, i64), b: &(i64, i64)| (i128::from(b.1 - a.1), i128::from(b.0 - a.0));
    let chords = points
        .iter()
        .flat_map(|a| points.iter().map(move |b| chord(a, b)));
    let chords = chords.filter(|&(_, q)| q > 0);
    let mut slopes: Vec<(i128, i128)> = chords
        .filter(|&s| at_most(low, s) && at_most(s, high))
        .collect();
    slopes.extend([low, high, (1, 1)]);
    // How far a slope is from the rate 0.
    let off = |(p, q): (i128, i128)| ((p - q).abs(), q);
    let is_better = |a: (i128, i128), b: (i128, i128)| {
        let (of_a, of_b) = ((spread(points, a).0, a.1), (spread(points, b).0, b.1));
        let is_same = of_a.0 * of_b.1 == of_b.0 * of_a.1;
        if is_same {
            off(a).0 * b.1 < off(b).0 * a.1
        } else {
            at_most(of_a, of_b)
        }
    };
    let best = slopes
        .into_iter()
        .reduce(|best, s| if is_better(s, best) { s } else { best });
    let (p, q) = best.unwrap();
    let (width, c) = spread(points, (p, q));
    (Map { p, q, c }, width)
}

/// The entries of `vl` from one time to another.
fn entries_between(vl: &Sending, from_ns: i64, to_ns: i64) -> impl Iterator<Item = i64> + use<> {
    let Sending { first_ns, bag_ns } = *vl;
    let first = -(first_ns - from_ns).div_euclid(bag_ns);
    let all = (first..).map(move |k| first_ns + k * bag_ns);
    all.take_while(move |&e_ns| e_ns <= to_ns)
}

/// The entry of `vl` that a frame stamped `s_ns` and out of range is told by (151); `in_range` are
/// the entries that have a frame in range.
fn beside(vl: &Sending, s_ns: i64, map: Map, in_range: &[(i64, i64)]) -> i64 {
    // The map is off by less than a thousandth from the first frame in range on.
    let (first_ns, stamp_ns) = in_range[0];
    let about_ns = first_ns + s_ns - stamp_ns;
    let most_ns = (s_ns - stamp_ns).abs() / 1000 + 3 * vl.bag_ns;
    let near = entries_between(vl, about_ns - most_ns, about_ns + most_ns);
    let (before, after): (Vec<i64>, Vec<i64>) =
        near.partition(|&e_ns| map.distance(e_ns, s_ns) >= 0);
    let (before, after) = (*before.last().unwrap(), after[0]);
    let has_frame = |e_ns: i64| in_range.iter().any(|at| at.0 == e_ns);
    match (has_frame(before), has_frame(after)) {
        (true, false) => after,
        (false, true) => before,
        _ if map.distance(before, s_ns) <= -map.distance(after, s_ns) => before,
        _ => after,
    }
}

/// The lines of `frames`, each its VL and its stamp in ns, with the losses marked after the ES
/// frame before it and up to it in `losses`, when they are in range at `entries`.
pub(super) fn by_text(
    vls: &[Sending],
    frames: &[(Option<usize>, i64)],
    losses: &[u64],
    entries: &Entries,
    t_ppb: i64,
) -> Lines {
    let both = entries.iter().zip(frames);
    let in_range: Vec<(i64, i64)> = both.filter_map(|(e, f)| Some(((*e)?, f.1))).collect();
    let (map, width) = map(&in_range, t_ppb);
    let named = frames.iter().zip(entries).map(|(&(vl, s_ns), entry)| {
        let vl = &vls[vl?];
        let e_ns = entry.unwrap_or_else(|| beside(vl, s_ns, map, &in_range));
        Some((e_ns, map.away(map.distance(e_ns, s_ns))))
    });
    let named: Vec<Option<(i64, i64)>> = named.collect();
    let repeat_ns = vls.iter().map(|vl| vl.bag_ns).max().unwrap();
    let earliest_ns = named.iter().flatten().map(|at| at.0).min().unwrap();
    let zero_ns = earliest_ns.div_euclid(repeat_ns) * repeat_ns;
    let said = |e_ns: i64, number: usize| Said {
        e_ns: e_ns - zero_ns,
        number: i64::try_from(number).unwrap(),
        at_ns: map.at_ns(e_ns),
    };

    let (first, last) = (in_range[0].0, in_range[in_range.len() - 1].0);
    let all = vls.iter().flat_map(|vl| entries_between(vl, first, last));
    let mut all: Vec<i64> = all.collect();
    all.sort_unstable();
    let is_named = |e_ns: &i64| named.iter().flatten().any(|at| at.0 == *e_ns);
    // Whether a loss is marked between the frames in range around an entry.
    let is_marked = |e_ns: i64| {
        let is = |i: &usize, wanted: &dyn Fn(i64) -> bool| entries[*i].is_some_and(wanted);
        let before = (0..frames.len()).rfind(|i| is(i, &|at| at < e_ns));
        let after = (0..frames.len()).find(|i| is(i, &|at| at > e_ns));
        losses[before.unwrap() + 1..=after.unwrap()]
            .iter()
            .any(|&n| n > 0)
    };
    let (mut lost, mut missing) = (Vec::new(), Vec::new());
    for stretch in all.split(is_named).filter(|stretch| !stretch.is_empty()) {
        let line = said(stretch[0], stretch.len());
        if is_marked(stretch[0]) {
            lost.push(line);
        } else {
            missing.push(line);
        }
    }
    let count = |e_ns: i64| in_range.iter().filter(|at| at.0 == e_ns).count();
    let several = all.iter().filter(|&&e_ns| count(e_ns) > 1);
    let shared = several.map(|&e_ns| said(e_ns, count(e_ns))).collect();
    // Hundredths of a ppb, half away from 0.
    let excess = 2 * 100 * ONE * (map.p - map.q);
    let rounded = (excess.abs() + map.q) / (2 * map.q);
    let in_period_0 = |(e_ns, delay_ns): (i64, i64)| (e_ns - zero_ns, delay_ns);
    Lines {
        rate_hundredths: rounded * excess.signum(),
        spread_ns: (width + map.q - 1) / map.q,
        frames: named.iter().map(|at| at.map(in_period_0)).collect(),
        lost,
        missing,
        shared,
    }
}
