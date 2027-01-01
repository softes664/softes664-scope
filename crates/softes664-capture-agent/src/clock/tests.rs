// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The clock of the card: the samples, the limit on both sides, the time without a good sample
//! with and without a hold, the transmit timeouts.

use super::*;
use crate::test_util::os_error;

const MS: u64 = 1_000_000;
const SECOND_NS: u64 = 1_000 * MS;
/// Where the clock of the host begins in these tests.
const HOST_NS: u64 = 5_000 * SECOND_NS;

/// The sample between the host times `before_ns` and `after_ns`, counted from [`HOST_NS`], in
/// which the clock of the card was `offset_ns` ahead of the later one.
fn sample(before_ns: u64, after_ns: u64, offset_ns: i64) -> ClockSample {
    ClockSample {
        host_before_ns: HOST_NS + before_ns,
        card_ns: (HOST_NS + after_ns).strict_add_signed(offset_ns),
        host_after_ns: HOST_NS + after_ns,
    }
}

/// Five equal samples that take no time.
fn exact(at_ns: u64, offset_ns: i64) -> [ClockSample; 5] {
    [sample(at_ns, at_ns, offset_ns); 5]
}

/// Five samples, each one ns too wide.
fn wide(at_ns: u64) -> [ClockSample; 5] {
    [sample(at_ns, at_ns + 9_993, 0); 5]
}

/// The reading of `samples` of a card of igb.
fn of(samples: &[ClockSample]) -> Option<Reading> {
    Reading::of(samples, KnownDriver::Igb)
}

fn reading(at_ns: u64, offset_ns: i64) -> Reading {
    of(&exact(at_ns, offset_ns)).unwrap()
}

/// The clock of a card right to `timebase_ppb`, begun at 0 with offset 0 and 3 transmit timeouts.
fn begun(timebase_ppb: u32) -> CardClock {
    CardClock::new(KnownDriver::Igb, reading(0, 0), 3, timebase_ppb, 0)
}

/// The value of the card can be 8 ns old: the reading begins that much before the read.
///
/// Verifies: TOR-CAPAG-032 (holds), TOR-CAPAG-035 (holds)
#[test]
fn a_reading_begins_one_step_of_the_card_before_the_read() {
    let odd = ClockSample {
        host_before_ns: 1000,
        card_ns: 500,
        host_after_ns: 1003,
    };
    let reading = of(&[odd]).unwrap();
    assert_eq!(
        reading,
        Reading {
            card_ns: 500,
            read_ns: 1000,
            before_ns: 992,
            after_ns: 1003,
        }
    );
    // The middle is 997.5, the offset -497.5.
    assert_eq!(reading.twice_offset_ns(), -995);
}

/// Verifies: TOR-CAPAG-032 (holds)
#[test]
fn the_narrowest_of_five_samples_counts() {
    let samples = [9000, 3000, 8000, 12_000, 4000].map(|width_ns| ClockSample {
        host_before_ns: 100_000,
        card_ns: width_ns,
        host_after_ns: 100_000 + width_ns,
    });
    assert_eq!(of(&samples), of(&samples[1..2]));
    assert_eq!(of(&samples).unwrap().card_ns, 3000);
}

/// The step of 8 ns is a part of the 10 us.
///
/// Verifies: TOR-CAPAG-032 (fails), TOR-CAPAG-035 (holds)
#[test]
fn a_reading_wider_than_10_us_is_not_good() {
    let widest = of(&[sample(0, 9_992, 0)]).unwrap();
    assert_eq!(widest.after_ns - widest.before_ns, 10_000);
    assert_eq!(of(&[sample(0, 9_993, 0)]), None);
    // One whose host times run backwards says nothing.
    assert_eq!(of(&[sample(1, 0, 0)]), None);
    // One good sample among wide ones is enough.
    let mut samples = [sample(0, 9_993, 0); 5];
    samples[3] = sample(0, 9_992, 0);
    assert_eq!(of(&samples), Some(widest));
}

/// `timebase_ppb`, the time in ns and the limit, 10000 + (`timebase_ppb` + 50000) / (10^9 -
/// 50000) x the time, in ns and rounded up.
const LIMITS: [(u32, u64, i64); 5] = [
    (0, 500 * MS, 35_002),
    (0, 250 * MS, 22_501),
    (5000, 500 * MS, 37_502),
    (100_000, 500 * MS, 85_004),
    (100_000, 250 * MS, 47_502),
];

/// Verifies: TOR-CAPAG-032 (holds)
#[test]
fn a_change_at_the_limit_goes_on() {
    for (timebase_ppb, elapsed_ns, limit_ns) in LIMITS {
        for change_ns in [limit_ns, -limit_ns] {
            let mut clock = begun(timebase_ppb);
            assert_eq!(clock.follow(reading(elapsed_ns, change_ns)), Ok(()));
            // The next one is compared with this one, not with the first.
            assert_eq!(clock.follow(reading(2 * elapsed_ns, 2 * change_ns)), Ok(()));
        }
    }
}

/// Verifies: TOR-CAPAG-032 (fails), TOR-CAPAG-004 (holds)
#[test]
fn a_change_one_ns_above_the_limit_aborts() {
    for (timebase_ppb, elapsed_ns, limit_ns) in LIMITS {
        for change_ns in [limit_ns + 1, -limit_ns - 1] {
            let step = Err(Abort::ClockStep {
                change_ns: change_ns.into(),
                elapsed_ns,
            });
            let next = reading(elapsed_ns, change_ns);
            assert_eq!(begun(timebase_ppb).follow(next), step);
            let answer = Ok(exact(elapsed_ns, change_ns));
            assert_eq!(
                begun(timebase_ppb).read(answer, elapsed_ns, elapsed_ns),
                step.map(|()| None)
            );
        }
    }
}

/// Verifies: TOR-CAPAG-032 (holds), TOR-CAPAG-032 (fails)
#[test]
fn the_part_of_the_limit_that_grows_is_rounded_up() {
    // timebase_ppb 0: 19999 ns x 50000 / 999950000 is 1 exactly.
    for (elapsed_ns, limit_ns) in [(1, 10_001), (19_999, 10_001), (20_000, 10_002)] {
        let next = |change_ns| begun(0).follow(reading(elapsed_ns, change_ns));
        assert_eq!(next(limit_ns), Ok(()), "{elapsed_ns}");
        assert!(next(limit_ns + 1).is_err(), "{elapsed_ns}");
    }
}

/// Verifies: TOR-CAPAG-032 (holds), TOR-CAPAG-032 (fails)
#[test]
fn the_time_counts_from_before_the_first_read_to_after_the_second() {
    // Offset 0: the clock of the card in the middle of -8 and 9992.
    let first = of(&[sample(0, 9_992, -5_000)]).unwrap();
    assert_eq!(first.twice_offset_ns(), 0);
    let next = |after_ns: u64, change_ns: i64| {
        // The middle is at 17495.5 or 17496.
        let ahead_ns = 17_495 - after_ns.cast_signed() + change_ns;
        let mut clock = CardClock::new(KnownDriver::Igb, first, 0, 0, 0);
        clock.follow(of(&[sample(15_000, after_ns, ahead_ns)]).unwrap())
    };
    // 10000.5 and 10001.5 ns after 19999 ns, 10002 and 10003 ns after 20000 ns.
    assert_eq!(next(19_999, 10_001), Ok(()));
    assert!(next(19_999, 10_002).is_err());
    assert_eq!(next(20_000, 10_003), Ok(()));
    assert!(next(20_000, 10_004).is_err());
}

/// Two readings `elapsed_ns` apart of a clock that runs `rate_ppb` fast and makes a step of
/// `step_ns` in the direction of its rate between them. The readings are wrong by 5 us each, so
/// that the change looks 10 us `larger` or smaller than it is.
fn stepped(rate_ppb: i64, step_ns: i64, elapsed_ns: u64, larger: bool) -> [Reading; 2] {
    let sign = if rate_ppb < 0 { -1 } else { 1 };
    let drift_ns = rate_ppb * i64::try_from(elapsed_ns).unwrap() / 1_000_000_000;
    let truth = [(0, 0), (elapsed_ns, drift_ns + sign * step_ns)];
    let mut reads_high = (sign > 0) != larger;
    truth.map(|(at_ns, ahead_ns)| {
        // The card is read at one edge of the reading: at the later one it reads 5 us ahead of the
        // middle, at the earlier one, with a value 8 ns old, 5 us behind.
        let read = if reads_high {
            sample(at_ns, at_ns + 9_992, ahead_ns)
        } else {
            sample(at_ns, at_ns + 9_992, ahead_ns - 10_000)
        };
        reads_high = !reads_high;
        of(&[read]).unwrap()
    })
}

/// The check of the two readings of [`stepped`] with `timebase_ppb` 5000.
fn check_stepped(rate_ppb: i64, step_us: i64, elapsed_ns: u64, larger: bool) -> Result<(), Abort> {
    let [first, second] = stepped(rate_ppb, step_us * 1000, elapsed_ns, larger);
    CardClock::new(KnownDriver::Igb, first, 0, 5000, 0).follow(second)
}

/// Per rate in ppb: `S_a` in us for reads 250 ms and 500 ms apart, `S_b` in us. With
/// `timebase_ppb` 5000, `S_a` is (55 - rate) x time - 1 rounded down, `S_b` is 20 + (55 - rate) x
/// 0.5 + 1 rounded up, the rate in ppm without its sign and the time in s.
const STEPS: [(i64, [i64; 2], i64); 5] = [
    (0, [12, 26], 49),
    (-22_700, [7, 15], 38),
    (22_700, [7, 15], 38),
    (30_000, [5, 11], 34),
    (-45_000, [1, 4], 26),
];

/// Verifies: TOR-CAPAG-032 (holds)
#[test]
fn a_step_no_recorder_may_abort_at() {
    for (rate_ppb, largest, _) in STEPS {
        for (elapsed_ns, step_us) in [250 * MS, 500 * MS].into_iter().zip(largest) {
            for larger in [false, true] {
                assert_eq!(
                    check_stepped(rate_ppb, step_us, elapsed_ns, larger),
                    Ok(()),
                    "{step_us} us at {rate_ppb} ppb in {elapsed_ns} ns"
                );
            }
        }
    }
}

/// Verifies: TOR-CAPAG-032 (fails)
#[test]
fn a_step_every_recorder_has_to_abort_at() {
    for (rate_ppb, _, step_us) in STEPS {
        for elapsed_ns in [250 * MS, 500 * MS] {
            for larger in [false, true] {
                let check = check_stepped(rate_ppb, step_us, elapsed_ns, larger);
                assert!(
                    matches!(check, Err(Abort::ClockStep { .. })),
                    "{step_us} us at {rate_ppb} ppb in {elapsed_ns} ns: {check:?}"
                );
            }
        }
    }
}

/// Verifies: TOR-CAPAG-032 (fails)
#[test]
fn a_step_of_1_ms_between_reads_17_s_apart_aborts() {
    // The limit is 945 us then, and 1055 us after 19 s.
    for rate_ppb in [0, -22_700, 45_000] {
        let check = check_stepped(rate_ppb, 1000, 17 * SECOND_NS, false);
        assert!(matches!(check, Err(Abort::ClockStep { .. })), "{check:?}");
    }
    assert_eq!(check_stepped(0, 1000, 19 * SECOND_NS, true), Ok(()));
}

/// Looks at the clock every 50 ms from `from_ms` to before `to_ms`, as a program that runs does.
fn run(clock: &mut CardClock, from_ms: u64, to_ms: u64) {
    for at_ms in (from_ms..to_ms).step_by(50) {
        clock.look(at_ms * MS);
    }
}

/// Reads wide samples every ms from `from_ms` up to `to_ms`; each has to be read again.
fn read_wide(clock: &mut CardClock, from_ms: u64, to_ms: u64) {
    for at_ms in from_ms..=to_ms {
        let at_ns = at_ms * MS;
        assert_eq!(
            clock.read(Ok(wide(at_ns)), at_ns, at_ns),
            Ok(None),
            "{at_ms}"
        );
    }
}

/// The abort of a wide sample at `at_ms`, 500 ms after the time without a good one began.
fn assert_unsteady(clock: &mut CardClock, at_ms: u64) {
    let at_ns = at_ms * MS;
    assert_eq!(
        clock.read(Ok(wide(at_ns)), at_ns, at_ns),
        Err(Abort::ClockUnsteady {
            elapsed_ns: 500_000_000
        }),
        "{at_ms}"
    );
}

/// Verifies: TOR-CAPAG-032 (holds)
#[test]
fn a_good_sample_less_than_500_ms_after_the_last_one_is_in_time() {
    let mut clock = begun(0);
    run(&mut clock, 0, 250);
    read_wide(&mut clock, 250, 498);
    let good = Ok(exact(499 * MS, 0));
    assert_eq!(
        clock.read(good, 499 * MS, 499 * MS).map(|r| r.is_some()),
        Ok(true)
    );
    // From there the time counts anew.
    run(&mut clock, 499, 749);
    read_wide(&mut clock, 749, 998);
}

/// Verifies: TOR-CAPAG-021 (fails), TOR-CAPAG-032 (fails)
#[test]
fn no_good_sample_for_500_ms_aborts() {
    let mut clock = begun(0);
    run(&mut clock, 0, 250);
    read_wide(&mut clock, 250, 499);
    assert_unsteady(&mut clock, 500);

    // The time counts from the begin of the good read to the end of the failed one.
    let mut clock = begun(0);
    let good = Ok(exact(50 * MS, 0));
    assert_eq!(
        clock.read(good, 50 * MS, 60 * MS).map(|r| r.is_some()),
        Ok(true)
    );
    run(&mut clock, 100, 550);
    assert_eq!(
        clock.read(Ok(wide(540 * MS)), 540 * MS, 550 * MS),
        Err(Abort::ClockUnsteady {
            elapsed_ns: 500_000_000
        })
    );
}

/// Two readings that count lie at most 500 ms apart, so a good sample that comes later is too late.
///
/// Verifies: TOR-CAPAG-032 (holds), TOR-CAPAG-032 (fails), TOR-CAPAG-021 (fails)
#[test]
fn a_good_sample_later_than_500_ms_after_the_last_one_aborts() {
    let late = Err(Abort::ClockUnsteady {
        elapsed_ns: 500_000_001,
    });
    let after_wide_ones = || {
        let mut clock = begun(0);
        run(&mut clock, 0, 250);
        read_wide(&mut clock, 250, 499);
        clock
    };
    let at_ns = 500 * MS;
    let good = Ok(exact(at_ns, 0));
    assert_eq!(
        after_wide_ones()
            .read(good, at_ns, at_ns)
            .map(|r| r.is_some()),
        Ok(true)
    );
    let good = Ok(exact(at_ns, 0));
    assert_eq!(after_wide_ones().read(good, at_ns, at_ns + 1), late);

    // The same without a wide sample before it, and one whose clock made a step besides.
    let mut clock = begun(0);
    run(&mut clock, 0, 500);
    let good = Ok(exact(at_ns, 0));
    assert_eq!(clock.read(good, at_ns, at_ns + 1), late);
    let stepped = Ok(exact(at_ns, 1_000_000));
    assert!(after_wide_ones().read(stepped, at_ns, at_ns + 1).is_err());
}

/// Verifies: TOR-CAPAG-032 (holds)
#[test]
fn after_a_hold_a_good_sample_goes_on() {
    // Held for 3 s from 250 ms on. At 45 ppm the clock moved by 146.25 us since the last good
    // sample: far more than the limit of 250 ms, less than that of the whole time, 188.759 us.
    let mut clock = begun(5000);
    run(&mut clock, 0, 251);
    let good = Ok(exact(3250 * MS, 146_250));
    assert_eq!(
        clock.read(good, 3250 * MS, 3250 * MS).map(|r| r.is_some()),
        Ok(true)
    );
}

/// Verifies: TOR-CAPAG-032 (fails)
#[test]
fn a_step_in_a_hold_aborts() {
    let mut clock = begun(5000);
    run(&mut clock, 0, 251);
    let answer = Ok(exact(3250 * MS, 188_760));
    assert_eq!(
        clock.read(answer, 3250 * MS, 3250 * MS),
        Err(Abort::ClockStep {
            change_ns: 188_760,
            elapsed_ns: 3250 * MS,
        })
    );
}

/// Verifies: TOR-CAPAG-032 (holds), TOR-CAPAG-032 (fails)
#[test]
fn after_a_hold_the_500_ms_begin_again() {
    let mut held = begun(0);
    run(&mut held, 0, 251);
    read_wide(&mut held, 3250, 3749);
    let mut recovered = held;
    let good = Ok(exact(3750 * MS, 0));
    assert_eq!(
        recovered
            .read(good, 3750 * MS, 3750 * MS)
            .map(|r| r.is_some()),
        Ok(true)
    );
    assert_unsteady(&mut held, 3750);

    // Held inside the read itself, a wide one or a good one.
    let good = Ok(exact(250 * MS, 0));
    for (answer, was_good) in [(Ok(wide(250 * MS)), false), (good, true)] {
        let mut held = begun(0);
        run(&mut held, 0, 250);
        assert_eq!(
            held.read(answer, 250 * MS, 3250 * MS).map(|r| r.is_some()),
            Ok(was_good)
        );
        read_wide(&mut held, 3251, 3749);
        assert_unsteady(&mut held, 3750);
    }
}

/// Verifies: TOR-CAPAG-032 (fails)
#[test]
fn looks_100_ms_apart_are_no_hold() {
    let mut clock = begun(0);
    for at_ms in [100, 200, 300, 400] {
        clock.look(at_ms * MS);
    }
    assert_unsteady(&mut clock, 500);

    // One ns more is one.
    let mut clock = begun(0);
    for at_ms in [100, 200, 300, 400, 500] {
        clock.look(at_ms * MS + 1);
    }
    let at_ns = 600 * MS;
    assert_eq!(
        clock
            .read(Ok(wide(at_ns)), at_ns, at_ns)
            .map(|r| r.is_some()),
        Ok(false)
    );
    let at_ns = at_ns + 1;
    assert!(matches!(
        clock.read(Ok(wide(at_ns)), at_ns, at_ns),
        Err(Abort::ClockUnsteady { .. })
    ));
}

/// Verifies: TOR-CAPAG-021 (fails), TOR-CAPAG-032 (fails)
#[test]
fn a_read_that_the_system_refuses_is_not_tried_again() {
    // At the start and at the end, at the first read and after wide ones.
    for answers in [vec![Err(os_error())], vec![Ok(wide(0)), Err(os_error())]] {
        // One read more than there are answers ends the test.
        let mut answers = answers.into_iter();
        let end = read_at_once(KnownDriver::Igb, || {
            answers.next().expect("no read after the error")
        });
        assert_eq!(end, Err(os_error()));
    }
    // In the window.
    assert_eq!(
        begun(0).read(Err(os_error()), MS, MS),
        Err(Abort::Unread(os_error()))
    );
}

/// Verifies: TOR-CAPAG-032 (holds)
#[test]
fn the_start_and_the_end_read_are_repeated_at_once() {
    let good = [sample(0, 9_992, 0); 5];
    // The last of 100 repeats is still in time.
    for wide_reads in [0, 1, 100] {
        let mut reads = 0;
        let end = read_at_once(KnownDriver::Igb, || {
            reads += 1;
            Ok(if reads > wide_reads { good } else { wide(0) })
        });
        assert_eq!(end.ok(), of(&good), "after {wide_reads} wide reads");
        assert_eq!(reads, wide_reads + 1);
    }
}

/// Verifies: TOR-CAPAG-021 (fails), TOR-CAPAG-032 (fails)
#[test]
fn a_start_or_end_read_without_a_good_sample_fails_after_100_repeats() {
    let mut reads = 0;
    let end = read_at_once(KnownDriver::Igb, || {
        reads += 1;
        Ok(wide(0))
    });
    assert_eq!(reads, 101);
    let error = end.unwrap_err();
    assert!(error.to_string().contains("clock"), "{error}");
}

/// Verifies: TOR-CAPAG-032 (holds)
#[test]
fn an_unchanged_count_of_transmit_timeouts_goes_on() {
    assert_eq!(begun(0).tx_timeouts(3), Ok(()));
}

/// Verifies: TOR-CAPAG-032 (fails)
#[test]
fn a_transmit_timeout_aborts_though_the_clock_shows_no_step() {
    let mut clock = begun(0);
    assert_eq!(clock.follow(reading(250 * MS, 0)), Ok(()));
    assert_eq!(
        clock.tx_timeouts(4),
        Err(Abort::TransmitTimeout { before: 3, now: 4 })
    );
}

/// The stop request is found when no good sample came for 500 ms, for 1 ns more, and after a time in
/// which the program was held.
///
/// Verifies: TOR-CAPAG-032 (holds), TOR-CAPAG-032 (fails)
#[test]
fn a_stop_later_than_500_ms_after_the_last_good_sample_aborts() {
    let after_wide_ones = || {
        let mut clock = begun(0);
        run(&mut clock, 0, 500);
        clock
    };
    assert_eq!(after_wide_ones().stop(500 * MS), Ok(()));
    let late = Err(Abort::ClockUnsteady {
        elapsed_ns: 500_000_001,
    });
    assert_eq!(after_wide_ones().stop(500 * MS + 1), late);
    assert_eq!(after_wide_ones().stop(3_000 * MS), Ok(()));
}
