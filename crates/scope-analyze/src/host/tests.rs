// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The error of the rates and the interval of a stamp (TOR-TXCAP-117), and both rules of the
//! readings, 117 and 128, on clocks whose true times are known.

use super::*;
use crate::agent_capture::{AgentCapture, COMMENT, Opt, Order, SETUP, Statistics};
use crate::checks::testkit::Random;
use crate::pcapng::decode;

/// The largest time of a stamp or a reading, ns.
const MOST_NS: i64 = i64::MAX;

/// A set-up of the accuracy `stamp_acc_ns` and the rate error `timebase_ppb`.
fn setup(stamp_acc_ns: u32, timebase_ppb: u32) -> Setup<'static> {
    Setup {
        fields: "",
        stamp_acc_ns,
        timebase_ppb,
    }
}

/// The reading of the card time and the two host times given.
fn reading((card_ns, before_ns, after_ns): (i64, i64, i64)) -> Reading {
    Reading {
        card_ns,
        before_ns,
        after_ns,
        link_up: true,
    }
}

/// Asserts the ends of the interval of `stamp_ns` by the readings `list` at the accuracy
/// `acc_ns` and the rate error `timebase_ppb`.
fn gives(
    (acc_ns, timebase_ppb): (u32, u32),
    list: &[(i64, i64, i64)],
    stamp_ns: i64,
    (low_ns, high_ns): (i128, i128),
) {
    let readings: Vec<_> = list.iter().copied().map(reading).collect();
    let clock = HostClock::new(&readings, &setup(acc_ns, timebase_ppb)).unwrap();
    let expected = Interval { low_ns, high_ns };
    assert_eq!(
        clock.interval(stamp_ns),
        expected,
        "{stamp_ns} by {list:?}, {acc_ns}, {timebase_ppb}"
    );
}

#[test]
fn a_clock_covers_the_time_from_its_first_reading_to_its_last() {
    for (list, low_ns, high_ns) in [
        (
            &[(100, 50, 60), (200, 151, 161), (300, 252, 262)][..],
            60,
            252,
        ),
        (&[(100, 50, 60)], 60, 50),
    ] {
        let readings: Vec<_> = list.iter().copied().map(reading).collect();
        let clock = HostClock::new(&readings, &setup(0, 0)).unwrap();
        assert_eq!(clock.covered(), Interval { low_ns, high_ns });
    }
}

#[test]
fn tor_txcap_117_the_error_of_the_rates_is_rounded_up() {
    // At each rate error the last distance of 1 ns, and the error of 2^64 - 1 ns.
    for (timebase_ppb, last, longest) in [
        (0, 20_000, 922_337_203_685_478),
        (20_000, 14_285, 1_291_297_911_117_891),
        (100_000, 6_666, 2_767_288_339_890_422),
    ] {
        let rates = Rates::new(timebase_ppb);
        let got = [0, 1, last, last + 1, u64::MAX.into()].map(|d| rates.error_ns(d));
        assert_eq!(got, [0, 1, 1, 2, longest], "{timebase_ppb}");
    }
}

#[test]
fn tor_txcap_117_the_error_of_the_rates_is_the_least_whole_number_that_reaches_them() {
    let mut random = Random(117);
    for _ in 0..100_000 {
        let timebase_ppb = random.below(100_001);
        // Every length of a number, from 1 bit to 64.
        let distance = i128::from(random.next() >> random.below(64));
        let error = Rates::new(timebase_ppb).error_ns(distance);
        let product = distance * i128::from(timebase_ppb + 50_000);
        let divisor = i128::from(1_000_000_000 - timebase_ppb);
        let what = format!("{distance}, {timebase_ppb}: {error}");
        assert!(error * divisor >= product, "{what}");
        assert!((error - 1) * divisor < product, "{what}");
    }
}

/// Two readings 1 ms apart. At a rate error of 0 the clocks run apart by 1 ns in 20 000 ns.
const TWO: [(i64, i64, i64); 2] = [
    (1_000_000, 5_000_000, 5_000_300),
    (2_000_000, 6_000_010, 6_000_500),
];

#[test]
fn tor_txcap_117_the_interval_comes_from_the_readings_on_both_sides() {
    let acc = (2000, 0);
    // Between the two: 398 000 and 402 000 ns behind the first one, errors 20 and 21.
    gives(acc, &TWO, 1_400_000, (5_397_980, 5_402_321));
    // Low 102 000 ns before the second one, error 6; high 902 000 ns behind the first one, error
    // 46, though the second is nearer.
    gives(acc, &TWO, 1_900_000, (5_898_004, 5_902_346));
}

#[test]
fn tor_txcap_117_outside_the_readings_the_interval_comes_from_the_nearest() {
    let acc = (2000, 0);
    // 502 000 and 498 000 ns before the first one, errors 26 and 25.
    gives(acc, &TWO, 500_000, (4_497_974, 4_502_325));
    // 498 000 and 502 000 ns behind the last one.
    gives(acc, &TWO, 2_500_000, (6_497_985, 6_502_526));
    // One reading is both the first and the last.
    gives(acc, &TWO[..1], 500_000, (4_497_974, 4_502_325));
    gives(acc, &TWO[..1], 1_000_100, (4_998_099, 5_002_401));
    gives(acc, &TWO[1..], 2_500_000, (6_497_985, 6_502_526));
}

#[test]
fn tor_txcap_117_a_reading_at_the_time_itself_is_the_former_one() {
    // By the reading before it the high end of the second would be 6 000 350.
    gives((0, 0), &TWO, 2_000_000, (6_000_010, 6_000_500));
    gives((0, 0), &TWO, 1_000_000, (5_000_000, 5_000_300));
    // 1 ns before it, the first one counts still: 999 999 ns, error 50.
    gives((0, 0), &TWO, 1_999_999, (6_000_008, 6_000_349));
}

#[test]
fn tor_txcap_117_each_end_has_the_readings_beside_it() {
    // The second reading lies between the two ends: low 500 ns before it, high 1500 ns behind it.
    gives((1000, 0), &TWO, 2_000_500, (5_999_509, 6_002_001));
    // Of three readings the one between them is the latter of the low end, the former of the high.
    let three = [TWO[0], TWO[1], (3_000_000, 7_000_100, 7_000_200)];
    gives((1000, 0), &three, 2_000_500, (5_999_509, 6_001_750));
}

#[test]
fn tor_txcap_117_the_ends_reach_below_0_and_above_2_to_the_63() {
    gives((2000, 0), &[(1000, 100, 400)], 0, (-2901, 1401));
    let most = i128::from(MOST_NS);
    let last = [(MOST_NS, MOST_NS - 10_000, MOST_NS)];
    gives((2000, 0), &last, MOST_NS, (most - 12_001, most + 2001));
    // From one end of the time to the other: 2^63 - 1 ns, error 2^63 / 20 000.
    let error = 461_168_601_842_739;
    gives(
        (0, 0),
        &[(0, 0, 9)],
        MOST_NS,
        (most - error, most + 9 + error),
    );
}

#[test]
fn tor_txcap_117_the_error_is_that_of_the_set_up() {
    for (timebase_ppb, error) in [(0, 50), (20_000, 71), (100_000, 151)] {
        let expected = (1_000_000 - error, 1_000_000 + error);
        gives((0, timebase_ppb), &[(0, 0, 0)], 1_000_000, expected);
    }
}

#[test]
fn tor_txcap_117_without_a_reading_there_is_no_host_time() {
    assert!(HostClock::new(&[], &setup(2000, 0)).is_none());
}

/// A card clock and a host clock of constant rates, by the exact host time of a card time.
struct Clocks {
    /// The rates, ppb of the right one.
    host_ppb: i128,
    card_ppb: i128,
    /// The host time at the card time 0, ns.
    start_ns: i128,
}

impl Clocks {
    /// Two clocks within `timebase_ppb` and 50 000 ppb, half of them at their limits.
    fn new(random: &mut Random, timebase_ppb: u32) -> Clocks {
        let mut rate = |most: u32| {
            let off = match random.below(4) {
                0 => 0,
                1 => 2 * most,
                _ => random.below(2 * most + 1),
            };
            1_000_000_000 + i128::from(off) - i128::from(most)
        };
        Clocks {
            host_ppb: rate(50_000),
            card_ppb: rate(timebase_ppb),
            start_ns: i128::from(random.below(1_000_000_000)) + 1_000_000,
        }
    }

    /// The host time of the card time `card_ns`, times the rate of the card.
    fn host(&self, card_ns: i128) -> i128 {
        self.start_ns * self.card_ppb + card_ns * self.host_ppb
    }

    /// The clock block at the card time `card_ns`, read between two host times around the true
    /// one.
    fn block(&self, random: &mut Random, card_ns: i128) -> Statistics {
        let host = self.host(card_ns);
        let mut wait = || match random.below(3) {
            0 => 0,
            _ => i128::from(random.below(4999)),
        };
        let before = host.div_euclid(self.card_ppb) - wait();
        let after = -(-host).div_euclid(self.card_ppb) + wait();
        let [card, before, after] = [card_ns, before, after].map(|v| u64::try_from(v).unwrap());
        Statistics::clock(card, before, after)
    }
}

#[test]
fn tor_txcap_117_128_right_clocks_are_taken_and_every_true_time_lies_in_its_interval() {
    for seed in 0..2000 {
        let mut random = Random(seed);
        let timebase_ppb = random.below(100_001);
        let acc_ns = [0, 2000, 1_000_000][usize::try_from(random.below(3)).unwrap()];
        let clocks = Clocks::new(&mut random, timebase_ppb);
        // Up to 8 readings, from a few ns to 2 s apart, some behind an hour.
        let mut card_ns = i128::from(random.below(2_000_000_000));
        let mut file = AgentCapture::new(Order::Little, vec![]);
        for _ in 0..=random.below(8) {
            file.clocks.push((0, clocks.block(&mut random, card_ns)));
            card_ns += 1 + i128::from(random.below(2_000_000_000) >> random.below(31));
            card_ns += i128::from(random.below(8) / 7) * 3_600_000_000_000;
        }
        let line = SETUP
            .replace("stamp_acc_ns=2000", &format!("stamp_acc_ns={acc_ns}"))
            .replace("timebase_ppb=5000", &format!("timebase_ppb={timebase_ppb}"));
        let options = &mut file.interface.options;
        options.retain(|o| o.code != COMMENT);
        options.insert(0, Opt::bytes(COMMENT, line));
        let bytes = file.bytes();
        let capture = decode(&bytes).unwrap_or_else(|e| panic!("{seed}: {e}"));
        let clock = HostClock::new(&capture.readings, &capture.setup).unwrap();

        // Frames around a reading and anywhere from the start to behind the last reading.
        for _ in 0..50 {
            let index = random.next() % u64::try_from(capture.readings.len()).unwrap();
            let near = capture.readings[usize::try_from(index).unwrap()].card_ns;
            let first_bit = match random.below(2) {
                0 => i128::from(near) + i128::from(random.below(4_000_001)) - 2_000_000,
                _ => i128::from(random.next()) % (card_ns + 1_000_000_000),
            }
            .max(0);
            let off = i128::from(random.below(2 * acc_ns + 1)) - i128::from(acc_ns);
            let stamp = i64::try_from((first_bit + off).max(0)).unwrap();
            let Interval { low_ns, high_ns } = clock.interval(stamp);
            let host = clocks.host(first_bit);
            let what = format!("{seed}: {first_bit} stamped {stamp}, {low_ns} to {high_ns}");
            assert!(low_ns <= high_ns, "{what}");
            assert!(low_ns * clocks.card_ppb <= host, "{what}");
            assert!(high_ns * clocks.card_ppb >= host, "{what}");
        }
    }
}
