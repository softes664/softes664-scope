// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The request for the clock of the card and its answer, their bytes laid out by hand from
//! `linux/ptp_clock.h`.

use super::*;

/// The size and the clock are those of the C headers as libc has them.
#[cfg(target_os = "linux")]
const _: () = {
    assert!(size_of::<libc::ptp_sys_offset_extended>() == BYTES);
    assert!(std::mem::offset_of!(libc::ptp_sys_offset_extended, ts) == SAMPLES_AT);
    assert!(size_of::<libc::ptp_clock_time>() == TIME_BYTES);
    assert!(std::mem::offset_of!(libc::ptp_clock_time, nsec) == NS_AT);
    assert!(libc::CLOCK_MONOTONIC_RAW == CLOCK_MONOTONIC_RAW);
};

/// A time, `struct ptp_clock_time`: seconds with a sign, ns, 4 bytes reserved.
fn time(seconds: i64, ns: u32) -> Vec<u8> {
    let mut bytes = seconds.to_ne_bytes().to_vec();
    bytes.extend(ns.to_ne_bytes());
    bytes.extend([0xEE; 4]);
    bytes
}

/// The answer with the first sample `host_before`, `card` and `host_after`, the other four one
/// second later each.
fn answer(host_before: (i64, u32), card: (i64, u32), host_after: (i64, u32)) -> [u8; BYTES] {
    let mut bytes = request().to_vec();
    bytes.truncate(16);
    for later in 0..5_i64 {
        for (seconds, ns) in [host_before, card, host_after] {
            bytes.extend(time(seconds.checked_add(later).unwrap(), ns));
        }
    }
    bytes.resize(BYTES, 0);
    bytes.try_into().unwrap()
}

/// Verifies: TOR-CAPAG-032 (holds)
#[test]
fn five_samples_are_asked_against_the_clock_that_is_never_set() {
    // struct ptp_sys_offset_extended: n_samples, clockid (CLOCK_MONOTONIC_RAW is 4), 8 bytes
    // reserved, 25 samples of 3 times.
    assert_eq!(BYTES, 16 + 25 * 3 * 16);
    let request = request();
    assert_eq!(request[..4], 5_u32.to_ne_bytes());
    assert_eq!(request[4..8], 4_i32.to_ne_bytes());
    assert!(request[8..].iter().all(|&byte| byte == 0));
}

/// Verifies: TOR-CAPAG-032 (holds)
#[test]
fn a_sample_is_the_clock_of_the_card_between_two_of_the_host() {
    let answer = answer((100, 999_999_000), (1_798_000_000, 5), (101, 1000));
    let samples = samples(&answer).unwrap();
    assert_eq!(
        samples[0],
        ClockSample {
            host_before_ns: 100_999_999_000,
            card_ns: 1_798_000_000_000_000_005,
            host_after_ns: 101_000_001_000,
        }
    );
    assert_eq!(samples[4].host_before_ns, 104_999_999_000);
    assert_eq!(samples[4].card_ns, 1_798_000_004_000_000_005);
}

/// Verifies: TOR-CAPAG-032 (holds), TOR-CAPAG-032 (fails), TOR-CAPAG-035 (holds),
/// TOR-CAPAG-021 (fails)
#[test]
fn a_time_lies_from_0_to_below_2_63_ns() {
    // 2^63 ns are 9223372036.854775808 s; `answer` counts four s up.
    let first = (0, 0);
    let last = (9_223_372_032, 854_775_807);
    let beyond = (last.0, last.1 + 1);
    // The sign of the seconds is that of the whole, the ns count up: 1 ns before 0.
    let before = (-1, 999_999_999);
    for time in [first, last] {
        let samples = samples(&answer(time, time, time)).unwrap();
        assert_eq!(samples[0].card_ns, samples[0].host_after_ns);
    }
    let largest = samples(&answer(last, last, last)).unwrap()[4];
    assert_eq!(largest.card_ns, (1 << 63) - 1);
    for wrong in [beyond, before] {
        samples(&answer(wrong, first, first)).unwrap_err();
        samples(&answer(first, wrong, first)).unwrap_err();
        samples(&answer(first, first, wrong)).unwrap_err();
    }
}

/// Verifies: TOR-CAPAG-032 (fails), TOR-CAPAG-021 (fails)
#[test]
fn a_time_that_is_none_is_an_error() {
    let wrong = [
        answer((-1, 0), (1, 0), (1, 0)),
        answer((1, 0), (1, 0), (-10, 0)),
        answer((1, 1_000_000_000), (1, 0), (1, 0)),
        answer((1, 0), (1, u32::MAX), (1, 0)),
        answer((1, 0), (i64::MAX / 1_000_000_000, 999_999_999), (1, 0)),
    ];
    for answer in wrong {
        samples(&answer).unwrap_err();
    }
}
