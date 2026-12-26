// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The loss windows, D and `isb_ifdrop`: hand-made recordings with reads that take no time, but
//! where a test says otherwise.

use super::*;

const MS: u64 = 1_000_000;

/// A read of the loss count at `at_ns`.
fn link(at_ns: u64, carrier: bool) -> LinkRead {
    LinkRead {
        count: 0,
        carrier,
        before_ns: at_ns,
        after_ns: at_ns,
        carrier_after_ns: at_ns,
    }
}

/// A fresh read of the counters at `at_ns` with `errors` damaged frames.
fn card(at_ns: u64, errors: u64) -> CardRead {
    CardRead {
        missed: 0,
        errors,
        rfc: 0,
        rjc: 0,
        tx_timeouts: 0,
        link: link(at_ns, true),
        refresh: Refresh::Done,
        before_ns: at_ns,
        after_ns: at_ns,
    }
}

fn totals(drops: u64, damaged: u32) -> CardTotals {
    CardTotals { drops, damaged }
}

/// The totals of a recording with fresh reads of the counters every 250 ms from 0 to 10 s, the
/// start and the end read among them. One frame is damaged at each of `damage_ms`: every read at
/// or after that time counts it. `losses_ms` are the reads that found a loss, each with the read
/// that first finds the carrier present again.
fn recording(damage_ms: &[u64], losses_ms: &[(u64, u64)]) -> Result<CardTotals, Abort> {
    let read = |at_ms: u64| {
        let errors = damage_ms.iter().filter(|&&ms| ms <= at_ms).count();
        card(at_ms * MS, errors as u64)
    };
    let mut windows = LossWindows::new(&read(0)).unwrap();
    for at_ms in 1..10_000 {
        for &(found_ms, present_ms) in losses_ms {
            if at_ms == found_ms {
                windows.pass(&link(at_ms * MS, found_ms == present_ms), true);
            } else if at_ms == present_ms {
                windows.pass(&link(at_ms * MS, true), false);
            }
        }
        if at_ms % 250 == 0 {
            windows.card(&read(at_ms)).unwrap();
        }
    }
    windows.end(&read(10_000), false)
}

/// Verifies: TOR-CAPAG-020 (holds), TOR-CAPAG-028 (fails)
#[test]
fn without_a_loss_every_damaged_frame_is_a_drop() {
    assert_eq!(recording(&[], &[]), Ok(totals(0, 0)));
    assert_eq!(recording(&[1, 5000, 10_000], &[]), Ok(totals(3, 0)));
}

/// Verifies: TOR-CAPAG-020 (holds)
#[test]
fn every_counter_of_the_card_counts() {
    let start = CardRead {
        missed: 100,
        rfc: 7,
        rjc: 9,
        ..card(0, 50)
    };
    let end = CardRead {
        missed: 101,
        rfc: 27,
        rjc: 309,
        ..card(5000 * MS, 4050)
    };
    let windows = LossWindows::new(&start).unwrap();
    // 1 + 4000 + 20 + 300
    assert_eq!(windows.end(&end, false), Ok(totals(4321, 0)));

    // In a window, open here from the start on, the missed ones stay drops.
    let start = CardRead {
        refresh: Refresh::NoCarrier,
        ..start
    };
    let windows = LossWindows::new(&start).unwrap();
    assert_eq!(windows.end(&end, false), Ok(totals(1, 4320)));
}

/// Verifies: TOR-CAPAG-020 (holds), TOR-CAPAG-028 (holds)
#[test]
fn damage_before_inside_and_after_a_loss_window() {
    // Found at 4000, present at 5000: the window runs from the read at 3000 to the one at 6000.
    let loss = [(4000, 5000)];
    assert_eq!(recording(&[500, 3990, 3991, 8000], &loss), Ok(totals(2, 2)));
    for (damage_ms, damaged) in [(3000, 0), (3001, 1), (6000, 1), (6001, 0)] {
        assert_eq!(
            recording(&[damage_ms], &loss),
            Ok(totals(1 - u64::from(damaged), damaged)),
            "damage at {damage_ms} ms"
        );
    }
}

/// Verifies: TOR-CAPAG-028 (holds)
#[test]
fn a_loss_and_its_return_between_two_reads() {
    // The carrier present in the read that found the loss is the next one present: 3000 to 5000.
    let loss = [(4000, 4000)];
    for (damage_ms, damaged) in [(3000, 0), (3001, 1), (5000, 1), (5001, 0)] {
        assert_eq!(
            recording(&[damage_ms], &loss),
            Ok(totals(1 - u64::from(damaged), damaged)),
            "damage at {damage_ms} ms"
        );
    }
}

/// Verifies: TOR-CAPAG-028 (holds)
#[test]
fn windows_that_overlap_count_once() {
    // 3000 to 5000 and, begun by the read at 4250 inside it, 4250 to 6500.
    let closed_before = [(4000, 4000), (5400, 5400)];
    // The second one found while the first is open: 3000 to 5500.
    let open = [(4000, 4000), (4500, 4500)];
    // The second one found while the carrier was absent: 3000 to 6000.
    let absent = [(4000, 5000), (4500, 5000)];
    for (losses, last_inside_ms) in [(closed_before, 6500), (open, 5500), (absent, 6000)] {
        let damage = [3000, 3001, 4500, last_inside_ms, last_inside_ms + 1];
        assert_eq!(recording(&damage, &losses), Ok(totals(2, 3)), "{losses:?}");
    }
}

/// Verifies: TOR-CAPAG-028 (holds)
#[test]
fn windows_apart_leave_the_damage_between_them_outside() {
    // 1000 to 3000 and 6000 to 8000.
    let losses = [(2000, 2000), (7000, 7000)];
    assert_eq!(
        recording(&[1500, 3001, 6000, 6001, 8001], &losses),
        Ok(totals(3, 2))
    );
}

/// Verifies: TOR-CAPAG-028 (holds)
#[test]
fn a_loss_in_the_first_second_begins_its_window_at_the_start_read() {
    assert_eq!(recording(&[1, 1750, 1751], &[(700, 700)]), Ok(totals(1, 2)));
}

/// The totals when the only read between the start and the loss ends at `read_after_ns` and the
/// read that finds the loss, with the carrier back, begins at `found_ns`. One frame is damaged
/// before that read, one after it.
fn window_begin(read_after_ns: u64, found_ns: u64) -> Result<CardTotals, Abort> {
    let mut windows = LossWindows::new(&card(0, 0)).unwrap();
    let read = CardRead {
        before_ns: read_after_ns - 300 * MS,
        after_ns: read_after_ns,
        ..card(0, 1)
    };
    windows.card(&read).unwrap();
    let found = LinkRead {
        after_ns: found_ns + 3 * MS,
        carrier_after_ns: found_ns + 5 * MS,
        ..link(found_ns, true)
    };
    windows.pass(&found, true);
    windows.end(&card(found_ns + 9000 * MS, 2), false)
}

/// Verifies: TOR-CAPAG-028 (holds)
#[test]
fn a_window_begins_with_a_read_made_1_s_before_the_loss_was_found() {
    assert_eq!(window_begin(1000 * MS, 2000 * MS), Ok(totals(1, 1)));
    assert_eq!(window_begin(1000 * MS, 2000 * MS - 1), Ok(totals(0, 2)));
}

/// The totals when the carrier was next read present until `present_ns` and the counters were
/// read from `read_ns` on. One frame is damaged before that read, one after it.
fn window_end(present_ns: u64, read_ns: u64) -> Result<CardTotals, Abort> {
    let mut windows = LossWindows::new(&card(0, 0)).unwrap();
    windows.pass(&link(100 * MS, false), true);
    let present = LinkRead {
        before_ns: present_ns - 60 * MS,
        after_ns: present_ns - 50 * MS,
        ..link(present_ns, true)
    };
    windows.pass(&present, false);
    // Neither a later read of the carrier, present or absent, moves the begin of the 1 s.
    windows.pass(&link(present_ns + 100 * MS, true), false);
    windows.pass(&link(present_ns + 200 * MS, false), false);
    let read = CardRead {
        after_ns: read_ns + 40 * MS,
        ..card(read_ns, 1)
    };
    windows.card(&read).unwrap();
    windows.end(&card(read_ns + 9000 * MS, 2), false)
}

/// Verifies: TOR-CAPAG-028 (holds)
#[test]
fn a_window_ends_with_a_read_made_1_s_after_the_carrier_was_present() {
    assert_eq!(window_end(500 * MS, 1500 * MS), Ok(totals(1, 1)));
    assert_eq!(window_end(500 * MS, 1500 * MS - 1), Ok(totals(0, 2)));
}

/// Verifies: TOR-CAPAG-020 (holds), TOR-CAPAG-028 (holds), TOR-CAPAG-034 (holds)
#[test]
fn a_start_read_not_fresh_begins_inside_a_window() {
    for refresh in [
        Refresh::NoCarrier,
        Refresh::CountChanged,
        Refresh::SpeedUnknown,
    ] {
        // The driver holds 5; the card shows 2 more once the carrier is back, and later 1.
        let start = CardRead {
            refresh,
            ..card(0, 5)
        };
        let mut windows = LossWindows::new(&start).unwrap();
        windows.pass(&link(10 * MS, false), false);
        windows.pass(&link(2000 * MS, true), false);
        windows.card(&card(2250 * MS, 7)).unwrap();
        windows.card(&card(3000 * MS, 7)).unwrap();
        windows.card(&card(3250 * MS, 8)).unwrap();
        assert_eq!(
            windows.end(&card(9000 * MS, 8), false),
            Ok(totals(1, 2)),
            "{refresh:?}"
        );
    }
}

/// Verifies: TOR-CAPAG-028 (holds), TOR-CAPAG-034 (holds)
#[test]
fn the_carrier_of_a_start_read_not_fresh_is_not_next_present() {
    // Such a read counts as one without the carrier, though it read it present.
    let start = CardRead {
        refresh: Refresh::SpeedUnknown,
        ..card(0, 0)
    };
    let closed_by = |read_ns| {
        let mut windows = LossWindows::new(&start).unwrap();
        windows.pass(&link(10 * MS, true), false);
        windows.card(&card(read_ns, 1)).unwrap();
        windows.end(&card(9000 * MS, 2), false)
    };
    assert_eq!(closed_by(1010 * MS - 1), Ok(totals(0, 2)));
    assert_eq!(closed_by(1010 * MS), Ok(totals(1, 1)));
}

/// Verifies: TOR-CAPAG-028 (holds), TOR-CAPAG-030 (holds)
#[test]
fn a_loss_found_by_the_end_read_has_a_window() {
    let mut windows = LossWindows::new(&card(0, 0)).unwrap();
    windows.card(&card(4000 * MS, 1)).unwrap();
    windows.card(&card(4250 * MS, 2)).unwrap();
    windows.pass(&link(4300 * MS, true), false);
    // Its loss count is read at 5200, 1 s after the read at 4000 and not after that at 4250.
    let end = CardRead {
        link: link(5200 * MS, true),
        after_ns: 5300 * MS,
        ..card(5100 * MS, 5)
    };
    assert_eq!(windows.clone().end(&end, true), Ok(totals(1, 4)));
    assert_eq!(windows.end(&end, false), Ok(totals(5, 0)));
}

/// Verifies: TOR-CAPAG-028 (holds)
#[test]
fn the_end_read_closes_an_open_window() {
    let mut windows = LossWindows::new(&card(0, 0)).unwrap();
    windows.card(&card(1000 * MS, 1)).unwrap();
    windows.pass(&link(2000 * MS, false), true);
    windows.pass(&link(2500 * MS, true), false);
    // 1 ms after the carrier came back, and with one more loss.
    assert_eq!(
        windows.clone().end(&card(2501 * MS, 4), false),
        Ok(totals(1, 3))
    );
    assert_eq!(windows.end(&card(2501 * MS, 4), true), Ok(totals(1, 3)));
}

/// Verifies: TOR-CAPAG-021 (holds), TOR-CAPAG-034 (holds)
#[test]
fn reads_in_the_window_that_are_not_fresh_are_not_used() {
    for refresh in [
        Refresh::NoCarrier,
        Refresh::CountChanged,
        Refresh::SpeedUnknown,
    ] {
        let stale = |at_ms: u64, errors| CardRead {
            refresh,
            ..card(at_ms * MS, errors)
        };
        let mut windows = LossWindows::new(&card(0, 0)).unwrap();
        windows.card(&card(2500 * MS, 1)).unwrap();
        // Would begin the window of the loss found at 4000 in place of the read at 2500.
        windows.card(&stale(2750, 2)).unwrap();
        windows.card(&stale(3000, 3)).unwrap();
        windows.pass(&link(4000 * MS, true), true);
        // Would end it in place of the read at 5500.
        windows.card(&stale(5000, 4)).unwrap();
        windows.card(&stale(5250, 5)).unwrap();
        windows.card(&card(5500 * MS, 6)).unwrap();
        windows.card(&card(5750 * MS, 7)).unwrap();
        assert_eq!(
            windows.end(&card(9000 * MS, 8), false),
            Ok(totals(3, 5)),
            "{refresh:?}"
        );
    }
}

/// Verifies: TOR-CAPAG-021 (fails), TOR-CAPAG-034 (fails)
#[test]
fn an_end_read_not_fresh_aborts_and_names_the_reason() {
    for (refresh, abort) in [
        (Refresh::NoCarrier, Abort::NoCarrierAtEnd),
        (Refresh::CountChanged, Abort::LossInEndRead),
        (Refresh::SpeedUnknown, Abort::NoSpeedAtEnd),
    ] {
        let end = CardRead {
            refresh,
            ..card(9000 * MS, 0)
        };
        for raised in [false, true] {
            let windows = LossWindows::new(&card(0, 0)).unwrap();
            assert_eq!(windows.end(&end, raised), Err(abort.clone()));
        }
    }
}

/// Verifies: TOR-CAPAG-021 (fails)
#[test]
fn a_counter_below_its_read_before_aborts() {
    let begun = CardRead {
        missed: 10,
        rfc: 10,
        rjc: 10,
        ..card(0, 10)
    };
    // The others rise by far more than the one falls, so that every sum rises.
    let higher = CardRead {
        missed: 90,
        rfc: 90,
        rjc: 90,
        ..card(MS, 90)
    };
    let cases = [
        (
            "rx_missed_errors",
            CardRead {
                missed: 9,
                ..higher
            },
        ),
        (
            "rx_errors",
            CardRead {
                errors: 9,
                ..higher
            },
        ),
        ("RFC", CardRead { rfc: 9, ..higher }),
        ("RJC", CardRead { rjc: 9, ..higher }),
    ];
    for (counter, fallen) in cases {
        let abort = Abort::CounterFell {
            counter,
            before: 10,
            now: 9,
        };
        for refresh in [Refresh::Done, Refresh::NoCarrier] {
            let fallen = CardRead { refresh, ..fallen };
            // After the start read, and after one that was not fresh itself.
            for before in [Refresh::Done, Refresh::SpeedUnknown] {
                let mut windows = LossWindows::new(&card(0, 0)).unwrap();
                let before = CardRead {
                    refresh: before,
                    ..begun
                };
                windows.card(&before).unwrap();
                assert_eq!(windows.clone().card(&fallen), Err(abort.clone()));
                assert_eq!(windows.end(&fallen, false), Err(abort.clone()));
            }
            let windows = LossWindows::new(&begun).unwrap();
            assert_eq!(windows.end(&fallen, false), Err(abort.clone()));
        }
    }
}

/// The totals of a recording that begins inside a loss window, `errors` its damage.
fn all_inside(errors: u64) -> Result<CardTotals, Abort> {
    let start = CardRead {
        refresh: Refresh::NoCarrier,
        ..card(0, 0)
    };
    let windows = LossWindows::new(&start).unwrap();
    windows.end(&card(9000 * MS, errors), false)
}

/// Verifies: TOR-CAPAG-031 (holds)
#[test]
fn d_of_4294967295_is_written() {
    assert_eq!(all_inside(4_294_967_295), Ok(totals(0, 4_294_967_295)));
}

/// Verifies: TOR-CAPAG-031 (fails)
#[test]
fn d_above_4294967295_aborts() {
    let abort = all_inside(4_294_967_296).unwrap_err();
    assert!(
        matches!(
            abort,
            Abort::TooLarge {
                value: 4_294_967_296,
                ..
            }
        ),
        "{abort:?}"
    );
}

/// Verifies: TOR-CAPAG-021 (fails)
#[test]
fn counters_above_64_bits_together_abort() {
    let over = CardRead {
        rjc: 1,
        ..card(MS, u64::MAX)
    };
    assert!(LossWindows::new(&over).is_none());
    let begun = LossWindows::new(&card(0, 0)).unwrap();
    let too_large = Abort::CountersTooLarge;
    assert_eq!(begun.clone().card(&over), Err(too_large.clone()));
    assert_eq!(begun.clone().end(&over, false), Err(too_large.clone()));
    let both = CardRead {
        missed: 1,
        ..card(MS, u64::MAX)
    };
    assert_eq!(begun.end(&both, false), Err(too_large));
}

/// The reads kept for the begin of a window stay few, however long the recording.
#[test]
fn few_reads_are_kept() {
    let mut windows = LossWindows::new(&card(0, 0)).unwrap();
    for n in 1..100_000 {
        windows.card(&card(n * 250 * MS, n)).unwrap();
        let Place::Outside { later, .. } = &windows.place else {
            panic!("inside a window");
        };
        assert!(later.len() <= 4, "{} reads kept", later.len());
    }
}
