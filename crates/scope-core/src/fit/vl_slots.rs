// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The slots of one VL, and how far apart two of its frames are by them and by their SNs.

use super::walk::Place;
use super::{PERIOD_NS, SN_CYCLE, TemplateEntry, f};

/// How many frames of a VL after the one with SN `from` the one with SN `to` is sent, 1 to 255,
/// whole SN cycles left out.
pub(crate) fn steps(from: u8, to: u8) -> i64 {
    match (i64::from(to) - i64::from(from)).rem_euclid(SN_CYCLE) {
        0 => SN_CYCLE,
        d => d,
    }
}

/// Of `a` and `b` the one nearer to 0.
fn least(a: f64, b: f64) -> f64 {
    if b.abs() < a.abs() { b } else { a }
}

/// The slots of one VL, numbered in the order of the table; 0 is its first one in period 0.
pub(crate) struct VlSlots {
    /// `(table time in the period, entry)`, sorted.
    entries: Vec<(i64, u16)>,
}

impl VlSlots {
    /// Those of VL row `row` in `template`.
    pub(crate) fn new(template: &[TemplateEntry], row: u16) -> Self {
        let of_row = template.iter().filter(|e| e.row == row);
        let mut entries: Vec<(i64, u16)> = of_row.map(|e| (e.e_ns, e.entry)).collect();
        entries.sort_unstable();
        Self { entries }
    }

    /// The table has no slot of the VL.
    pub(crate) fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Slots in a period.
    pub(super) fn per_period(&self) -> i64 {
        i64::try_from(self.entries.len()).unwrap_or(i64::MAX)
    }

    /// The number of the slot of table entry `entry` in period 0.
    pub(super) fn number(&self, entry: u16) -> Option<i64> {
        let k = self.entries.iter().position(|e| e.1 == entry)?;
        i64::try_from(k).ok()
    }

    /// Slot `k`.
    pub(crate) fn place(&self, k: i64) -> Place {
        let period = k.div_euclid(self.per_period());
        let (e_ns, entry) = self.entries[k.rem_euclid(self.per_period()) as usize];
        Place {
            // saturating: a corrupt stamp can be centuries away
            e_ns: period.saturating_mul(PERIOD_NS).saturating_add(e_ns),
            entry,
            period,
        }
    }

    /// The slot nearest to table time `x`, of two the earlier one.
    pub(super) fn nearest(&self, x: f64) -> i64 {
        let period = (x / f(PERIOD_NS)).floor();
        let inside = x - period * f(PERIOD_NS);
        let before = self.entries.partition_point(|e| f(e.0) < inside);
        // saturating: a corrupt stamp can be centuries away
        let next = (period as i64).saturating_mul(self.per_period());
        let next = next.saturating_add(i64::try_from(before).unwrap_or(0));
        let away = |k: i64| (x - f(self.place(k).e_ns)).abs();
        if away(next) < away(next.saturating_sub(1)) {
            next
        } else {
            next.saturating_sub(1)
        }
    }

    /// How long after the slot it comes at a frame comes that is `gap` table time after one in slot
    /// `k`, `steps` frames of the VL on, ns, negative before it: of the slots at least `steps`
    /// after `k`, the one nearest to it. Slots can have been left out between the two.
    pub(super) fn off_later(&self, k: i64, steps: i64, gap: f64) -> f64 {
        let start = self.place(k).e_ns;
        let next = self.nearest(f(start) + gap).max(k.saturating_add(steps));
        gap - f(self.place(next).e_ns.saturating_sub(start))
    }

    /// Whether a frame with SN `sn` in slot `k` is followed by the next one of its VL, `next` (its
    /// SN and how long after the frame it comes, table time), within `jitter` table time: when
    /// their SNs say, or with the next SN at a later slot, as when slots were left out between
    /// them. Past slots left out it is not when it is early itself: `before`, the frame before it
    /// (its SN and how long before the frame it comes), is more than `jitter` nearer to it than
    /// their SNs say.
    pub(super) fn followed(
        &self,
        k: i64,
        sn: u8,
        next: (u8, f64),
        before: Option<(u8, f64)>,
        jitter: f64,
    ) -> bool {
        let between = |from: i64, to: i64| f(self.place(to).e_ns - self.place(from).e_ns);
        let ahead = steps(sn, next.0);
        if (next.1 - between(k, k.saturating_add(ahead))).abs() <= jitter {
            return true;
        }
        let early = before
            .is_some_and(|(b, gap)| between(k.saturating_sub(steps(b, sn)), k) - gap > jitter);
        ahead == 1 && !early && self.off_later(k, 1, next.1).abs() <= jitter
    }

    /// How long after a slot it can have a frame with SN `to` comes, `gap` after one with SN
    /// `from`, ns, negative before it: a slot at least as many after that of the first frame as the
    /// SNs have counted. Frames between the two can be lost, whole SN cycles too, and slots left
    /// out. Of the slots the first frame can have the one where it is least.
    pub(crate) fn off_later_slot(&self, from: u8, to: u8, gap: i64) -> f64 {
        let off = |k: i64| self.off_later(k, steps(from, to), f(gap));
        let tried = (0..self.per_period()).map(off);
        tried.fold(f64::INFINITY, least)
    }

    /// How much longer `gap` is than the table time between a frame with SN `from` and a later one
    /// with SN `to`, whole SN cycles more allowed, ns, negative when shorter: from the slot of the
    /// first one where it is least.
    pub(crate) fn apart(&self, from: u8, to: u8, gap: i64) -> f64 {
        let off = |k: i64, m: i64| {
            let next = self.place(k + steps(from, to) + m * SN_CYCLE);
            f(gap) - f(next.e_ns - self.place(k).e_ns)
        };
        // with more slots of the VL in a period than an SN cycle (a corrupt table) 255 slots from
        // slot 0 can take no time at all: then the time they take on average
        let average = SN_CYCLE * PERIOD_NS / self.per_period();
        let cycle = self.place(SN_CYCLE).e_ns - self.place(0).e_ns;
        let cycle = if 2 * cycle < average { average } else { cycle };
        let around = |k: i64| {
            let m = gap / cycle;
            (m - 1..=m + 1).filter(|&m| m >= 0).map(move |m| (k, m))
        };
        let tried = (0..self.per_period()).flat_map(around);
        tried.map(|(k, m)| off(k, m)).fold(f64::INFINITY, least)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: i64 = 1_000_000;

    /// One VL with two slots a period, at 0 and 30 ms.
    fn two_a_period() -> VlSlots {
        let entry = |(entry, ms): (u16, i64)| TemplateEntry {
            e_ns: ms * MS,
            entry,
            row: 0,
        };
        VlSlots::new(&[(0, 0), (1, 30)].map(entry), 0)
    }

    #[test]
    fn apart_counts_the_slots_between_the_sns_and_whole_sn_cycles() {
        let vl = two_a_period();
        let ms = |ms: i64| ms * MS;
        for (from, to, gap, want) in [
            // one slot on: 30 or 98 ms
            (3, 4, ms(30), 0.0),
            (3, 4, ms(98), 0.0),
            (3, 4, ms(100), 2e6),
            (3, 4, ms(28), -2e6),
            // 0 and 255 are both followed by 1
            (0, 1, ms(30), 0.0),
            (255, 1, ms(30), 0.0),
            // the same SN is a whole cycle on: 127 periods and one slot
            (9, 9, ms(127 * 128 + 30), 0.0),
            (3, 4, ms(128 * 128 + 5), 5e6),
            (3, 4, ms(2 * 255 * 64 + 30), 0.0),
        ] {
            let got = vl.apart(from, to, gap);
            assert!((got - want).abs() < 1.0, "{from} to {to} in {gap}: {got}");
        }
    }

    #[test]
    fn a_later_slot_is_as_many_slots_on_as_the_sns_count() {
        let vl = two_a_period();
        let ms = |ms: i64| ms * MS;
        for (from, to, gap, want) in [
            // one slot on: 30 or 98 ms
            (3, 4, ms(30), 0.0),
            (3, 4, ms(98), 0.0),
            (3, 4, ms(100), 2e6),
            // 0 and 255 are both followed by 1
            (0, 1, ms(30), 0.0),
            (255, 1, ms(30), 0.0),
            // slots left out between them, also with frames lost
            (3, 4, ms(128), 0.0),
            (3, 4, ms(5 * 128 + 33), 3e6),
            (3, 6, ms(5 * 128 + 98), 0.0),
            // three slots on is 158 or 226 ms, and fewer have passed
            (3, 6, ms(128), -30e6),
            (3, 6, ms(158), 0.0),
            // the same SN is a whole cycle on: 127 periods and one slot
            (9, 9, ms(127 * 128 + 30), 0.0),
            (9, 9, ms(126 * 128), -158e6),
            (3, 4, ms(128 * 128 + 5), 5e6),
            (3, 4, ms(2 * 255 * 64 + 30), 0.0),
        ] {
            let got = vl.off_later_slot(from, to, gap);
            assert!((got - want).abs() < 1.0, "{from} to {to} in {gap}: {got}");
        }
    }

    #[test]
    fn a_table_with_more_than_an_sn_cycle_of_slots_at_one_time_overflows_nothing() {
        // a corrupt table: 256 slots of the VL at one time, so 255 slots on can be no time on
        let entry = |entry: u16| TemplateEntry {
            e_ns: 0,
            entry,
            row: 0,
        };
        let vl = VlSlots::new(&(0..256).map(entry).collect::<Vec<_>>(), 0);
        for gap in [0, PERIOD_NS, 40_000_000_000_000_000, i64::MAX] {
            let got = vl.apart(1, 2, gap);
            // a whole number of periods is that far from the slot 255 slots on
            let whole = gap % PERIOD_NS == 0;
            assert!(
                got.is_finite() && (!whole || got.abs() < 1.0),
                "{gap}: {got}"
            );
            assert!(vl.off_later_slot(1, 2, gap).is_finite(), "{gap}");
            assert!(vl.off_later(0, 1, f(gap)).is_finite(), "{gap}");
        }
        for x in [f(i64::MAX), f(i64::MIN), 1e300, -1e300] {
            let e_ns = vl.place(vl.nearest(x)).e_ns;
            assert_eq!(e_ns.signum(), x.signum() as i64, "{x}: {e_ns}");
        }
        // slots without end in both directions
        for (k, gap) in [
            (-1, 1e300),
            (1, -1e300),
            (i64::MAX, 1e300),
            (i64::MIN, -1e300),
        ] {
            assert!(!vl.off_later(k, 1, gap).is_nan(), "{k} {gap}");
            assert!(
                !vl.followed(k, 1, (2, gap), Some((0, gap)), 0.0),
                "{k} {gap}"
            );
        }
    }

    #[test]
    fn a_later_slot_from_a_known_one() {
        let vl = two_a_period();
        // from the slot at 30 ms: the next one is at 128 ms, then 158 ms
        for (k, steps, gap, want) in [
            (1, 1, 98 * MS, 0.0),
            (1, 1, 100 * MS, 2e6),
            // nearer to the slot at 128 ms than to the one at 158 ms, which the SNs need
            (1, 2, 98 * MS, -30e6),
            (1, 2, 128 * MS, 0.0),
            // slots left out: the one at 158 ms, two on, is nearest
            (1, 1, 127 * MS, -1e6),
            // nearer to slot 1 itself, but it comes at least one on
            (1, 1, 10 * MS, -88e6),
        ] {
            let got = vl.off_later(k, steps, f(gap));
            assert!(
                (got - want).abs() < 1.0,
                "slot {k}, {steps} on, {gap}: {got}"
            );
        }
    }
}
