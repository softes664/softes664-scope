// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The line of a card by readings of the simulated clock, whose true time is known.

use super::*;
use crate::sim::clock::{Random, SimClock};

/// From one look to the next.
const LOOK_NS: i64 = 100_000_000;
const SECOND_NS: i64 = 1_000_000_000;
/// The longest time for which a line is asked beforehand.
const LEAD_NS: i64 = 400_000_000;

/// A card that is looked at.
struct Looked {
    raw_ns: i64,
    clock: SimClock,
    /// The rate that somebody has told the clock.
    rate: i64,
    card: Card,
}

impl Looked {
    /// Its clock runs `ppb` faster than the raw one.
    fn new(ppb: i64) -> Looked {
        Looked {
            raw_ns: 86_400 * SECOND_NS,
            clock: SimClock::new(1_800_000_000 * SECOND_NS, ppb, 7),
            rate: 0,
            card: Card::default(),
        }
    }

    /// The same once its line is right.
    fn in_use(ppb: i64) -> Looked {
        let mut looked = Looked::new(ppb);
        for _ in 0..7 {
            assert!(looked.look(false));
        }
        assert!(looked.card.line().is_some());
        looked
    }

    fn pass(&mut self, ns: i64) {
        self.raw_ns += ns;
        self.clock.go_on(ns, self.rate);
    }

    /// The time to a look passes, and the clock is read; whether it is right.
    fn look(&mut self, in_use: bool) -> bool {
        self.pass(LOOK_NS);
        let reading = self.clock.read(self.raw_ns);
        self.card.take(self.raw_ns, Some(reading), in_use)
    }

    /// The same without a reading.
    fn look_in_vain(&mut self, in_use: bool) -> bool {
        self.pass(LOOK_NS);
        self.card.take(self.raw_ns, None, in_use)
    }

    /// How far the line is off the true clock `ahead_ns` from now, at its present rate.
    fn off_ns(&self, ahead_ns: i64) -> i64 {
        let mut later = self.clock.clone();
        later.go_on(ahead_ns, self.rate);
        let line = self.card.line().expect("a line");
        (line.card_ns(self.raw_ns + ahead_ns) - later.ns()).abs()
    }
}

#[test]
fn the_line_goes_through_its_reading_with_its_rate() {
    let line = Line {
        raw_ns: 1_000,
        card_ns: 5_000,
        gains: (-3, 1_000),
    };
    for (raw_ns, card_ns) in [(1_000, 5_000), (3_000, 6_994), (0, 4_003)] {
        assert_eq!(line.card_ns(raw_ns), card_ns);
    }
    assert_eq!(line.card_ns(i64::MAX), 9_195_701_920_744_215_483);
    let at_the_end = Line {
        card_ns: i64::MAX - 5,
        ..line
    };
    assert_eq!(at_the_end.card_ns(1_004), i64::MAX - 1);
    assert_eq!(at_the_end.card_ns(2_000_000), i64::MAX);
    assert_eq!(Line::default().card_ns(77), 77);
}

/// Two readings and five that lie on the line they give.
#[test]
fn a_line_is_right_after_seven_readings() {
    let mut looked = Looked::new(30_000);
    for number in 1..=20 {
        assert!(looked.look(false));
        assert_eq!(looked.card.line().is_some(), number >= 7, "{number}");
    }
}

/// Up to 100 ppm, for 5 min.
#[test]
fn a_line_keeps_to_its_clock_at_any_rate() {
    for ppb in [0, 32_000, -19_000, 100_000, -100_000] {
        let mut looked = Looked::in_use(ppb);
        for look in 0..3_000 {
            assert!(looked.look(true), "{ppb}, {look}");
            for ahead_ns in [0, LOOK_NS + LEAD_NS] {
                let off_ns = looked.off_ns(ahead_ns);
                assert!(off_ns < 1_500, "{ppb}, {look}: {off_ns}");
            }
        }
    }
}

/// Of a reading as wide as may be, the clock was read at any moment.
#[test]
fn readings_with_much_noise() {
    let mut looked = Looked::in_use(45_000);
    let mut random = Random(5);
    for look in 0..3_000 {
        looked.pass(LOOK_NS);
        let mut reading = looked.clock.read(looked.raw_ns);
        reading.window_ns = WIDEST_NS;
        reading.card_ns += random.below(WIDEST_NS) - WIDEST_NS / 2;
        assert!(looked.card.take(looked.raw_ns, Some(reading), true));
        assert!(looked.off_ns(LOOK_NS + LEAD_NS) < 20_000, "{look}");
    }
}

/// It may be off by anything.
#[test]
fn a_reading_that_took_too_long_is_none() {
    let mut looked = Looked::in_use(10_000);
    for look in 0..100 {
        if look % 3 == 0 {
            looked.pass(LOOK_NS);
            let mut reading = looked.clock.read(looked.raw_ns);
            reading.window_ns = WIDEST_NS + 1;
            reading.card_ns += 300_000;
            assert!(looked.card.take(looked.raw_ns, Some(reading), true));
        } else {
            assert!(looked.look(true));
        }
        assert!(looked.off_ns(LEAD_NS) < 1_500);
    }
}

/// None for a second is the most; the looks may stand still for as long.
#[test]
fn readings_that_stay_away() {
    let mut looked = Looked::in_use(-60_000);
    for number in 1..=10 {
        assert!(looked.look_in_vain(true), "{number}");
    }
    assert!(looked.off_ns(LEAD_NS) < 1_500, "the line goes on");
    assert!(!looked.look_in_vain(true));
    // The next one is there again, and nothing was wrong with the clock but that nobody knew it.
    assert!(!looked.look(true));
    for _ in 0..20 {
        assert!(looked.look(true));
    }

    for (stood_ns, is_right) in [(566_000_000, true), (1_100_000_000, false)] {
        let mut looked = Looked::in_use(-60_000);
        looked.pass(stood_ns);
        assert_eq!(looked.look(true), is_right, "{stood_ns}");
    }
}

/// By a little, by much, forward and back. It goes on by the new line, whose rate is the old one.
#[test]
fn a_clock_that_somebody_sets() {
    for ns in [25_000, -25_000, 37 * SECOND_NS, -SECOND_NS] {
        let mut looked = Looked::in_use(50_000);
        looked.clock.step(ns);
        assert!(!looked.look(true), "{ns}");
        for _ in 0..30 {
            assert!(looked.look(true), "{ns}");
            assert!(looked.off_ns(LEAD_NS) < 1_500, "{ns}");
        }
    }
    // Less than counts: the frames in the card are off by no more.
    let mut looked = Looked::in_use(50_000);
    looked.clock.step(15_000);
    for _ in 0..30 {
        assert!(looked.look(true));
    }
}

/// By 100 ppm: a frame that was handed over 0.5 s before is off by 50 us then.
#[test]
fn a_clock_that_somebody_steers() {
    for ppm in [100, -100] {
        let mut looked = Looked::in_use(0);
        looked.rate = ppm << 16;
        let looks = (1..=10).find(|_| !looked.look(true));
        assert!(looks.is_some_and(|looks| looks <= 4), "{ppm}: {looks:?}");
    }
}

/// While the link is gone the clock is not in use, and whoever sets it does no wrong. It has a line again after
/// seven readings, also when it is set once more before that, and after eight when that was between the first two.
#[test]
fn a_restart_begins_the_line_anew() {
    for restarts in [&[0][..], &[0, 1], &[0, 6], &[0, 12], &[3, 4, 5]] {
        let mut looked = Looked::in_use(80_000);
        let last = *restarts.last().unwrap();
        for look in 0..40 {
            if restarts.contains(&look) {
                looked.clock.restart(1_800_000_100 * SECOND_NS + look);
            }
            assert!(looked.look(false), "{restarts:?}, {look}");
            let is_new = look >= restarts[0] && look < last + 6;
            let was_right = restarts.iter().any(|at| (at + 6..last).contains(&look));
            let has_line = looked.card.line().is_some();
            if look != last + 6 {
                assert_eq!(has_line, !is_new || was_right, "{restarts:?}, {look}");
            }
            if has_line {
                assert!(looked.off_ns(LEAD_NS) < 2_500, "{restarts:?}, {look}");
            }
        }
    }
}

/// A link that is gone without a restart leaves the clock as it was.
#[test]
fn a_clock_that_nobody_sets_keeps_its_line() {
    let mut looked = Looked::in_use(80_000);
    for look in 0..40 {
        assert!(looked.look(false));
        assert!(looked.off_ns(LEAD_NS) < 1_500, "{look}");
    }
    // Without readings for long nobody knows it any more.
    for _ in 0..11 {
        assert!(looked.look_in_vain(false));
    }
    assert_eq!(looked.card.line(), None);
}
