// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The losses of the link: where their marks lie, K, what makes a place certain and the refused
//! values.

use super::*;

const MS: u64 = 1_000_000;

/// A read of `count` at `at_ns` that takes no time, the carrier present.
fn link(at_ns: u64, count: u64) -> LinkRead {
    LinkRead {
        count,
        carrier: true,
        before_ns: at_ns,
        after_ns: at_ns,
        carrier_after_ns: at_ns,
    }
}

/// [`link`] with the carrier absent.
fn gone(at_ns: u64, count: u64) -> LinkRead {
    LinkRead {
        carrier: false,
        ..link(at_ns, count)
    }
}

/// A pass whose second look, if it has one, finds what the first one found.
fn pass(losses: &mut Losses, read: LinkRead) -> Result<bool, Abort> {
    losses.pass(&read, || Ok(read))
}

/// A pass that must not look a second time.
fn one_look(losses: &mut Losses, read: LinkRead) -> Result<bool, Abort> {
    losses.pass(&read, || panic!("a second look"))
}

/// The marks of a recording whose passes come 5 ms apart: each pass with its number of frames and
/// the count its reads give. The start read gives 10. The losses are returned too.
fn marks(passes: &[(usize, u64)]) -> (Vec<u32>, Losses) {
    let mut losses = Losses::new(&link(0, 10));
    let mut marks = Vec::new();
    let mut at_ns = 0;
    for &(frames, count) in passes {
        at_ns += 5 * MS;
        pass(&mut losses, gone(at_ns, count)).unwrap();
        marks.extend((0..frames).map(|_| losses.mark(1).unwrap()));
    }
    (marks, losses)
}

/// Verifies: TOR-CAPAG-029 (holds), TOR-CAPAG-030 (holds)
#[test]
fn without_a_loss_no_frame_has_a_mark() {
    let (marks, losses) = marks(&[(2, 10), (0, 10), (3, 10)]);
    assert_eq!(marks, [0, 0, 0, 0, 0]);
    assert_eq!(losses.total(), Ok(0));
}

/// Verifies: TOR-CAPAG-018 (holds), TOR-CAPAG-029 (holds), TOR-CAPAG-030 (holds)
#[test]
fn a_loss_lies_behind_the_frames_of_the_pass_that_found_it() {
    // The second pass finds the loss: its own frames came before it, the next frame after it.
    let (marks, losses) = marks(&[(2, 10), (2, 11), (2, 11), (1, 11)]);
    assert_eq!(marks, [0, 0, 0, 0, 1, 0, 0]);
    assert_eq!(losses.total(), Ok(1));
}

/// Verifies: TOR-CAPAG-018 (holds), TOR-CAPAG-029 (holds), TOR-CAPAG-030 (holds)
#[test]
fn several_losses_between_two_frames_give_one_mark() {
    // One, then passes without a frame, two more losses among them; later another one.
    let passes = [
        (1, 10),
        (1, 11),
        (0, 12),
        (0, 12),
        (0, 13),
        (0, 13),
        (2, 13),
        (1, 14),
        (1, 14),
    ];
    let (marks, losses) = marks(&passes);
    assert_eq!(marks, [0, 0, 3, 0, 0, 1]);
    assert_eq!(losses.total(), Ok(4));
}

/// Verifies: TOR-CAPAG-027 (holds), TOR-CAPAG-029 (holds)
#[test]
fn a_loss_before_the_first_frame_is_in_its_mark() {
    // Found by the first pass, which counts from the start read.
    let (marks, losses) = marks(&[(0, 11), (0, 11), (2, 11)]);
    assert_eq!(marks, [1, 0]);
    assert_eq!(losses.total(), Ok(1));
}

/// Verifies: TOR-CAPAG-029 (holds), TOR-CAPAG-030 (holds)
#[test]
fn a_loss_after_the_last_frame_is_only_in_the_total() {
    let (marks, losses) = marks(&[(1, 11), (1, 11), (1, 12), (0, 13)]);
    assert_eq!(marks, [0, 1, 0]);
    assert_eq!(losses.total(), Ok(3));
}

/// Verifies: TOR-CAPAG-027 (holds), TOR-CAPAG-030 (holds)
#[test]
fn a_loss_that_the_end_read_finds_has_no_bound() {
    let mut losses = Losses::new(&link(0, 10));
    assert_eq!(one_look(&mut losses, link(5 * MS, 10)), Ok(false));
    assert_eq!(losses.end(&link(2000 * MS, 12)), Ok(true));
    assert_eq!(losses.total(), Ok(2));

    let mut quiet = Losses::new(&link(0, 10));
    assert_eq!(quiet.end(&link(2000 * MS, 10)), Ok(false));
    assert_eq!(quiet.total(), Ok(0));
}

/// Verifies: TOR-CAPAG-027 (holds), TOR-CAPAG-046 (holds)
#[test]
fn a_loss_found_within_200_ms_is_placed() {
    // From the clock before the read before to the clock after the second read of the count.
    let mut losses = Losses::new(&LinkRead {
        before_ns: 100 * MS,
        after_ns: 107 * MS,
        carrier_after_ns: 108 * MS,
        ..link(0, 10)
    });
    let again = LinkRead {
        before_ns: 290 * MS,
        after_ns: 300 * MS,
        // The wait for the carrier is no part of it.
        carrier_after_ns: 900 * MS,
        ..gone(0, 11)
    };
    let found = losses.pass(&gone(110 * MS, 11), || Ok(again));
    assert_eq!(found, Ok(true));
    // The time of the next pass begins with the second read of this one.
    let mut late = losses;
    let next = losses.pass(&gone(480 * MS, 12), || Ok(gone(490 * MS, 12)));
    assert_eq!(next, Ok(true));
    let next = late.pass(&gone(480 * MS, 12), || Ok(gone(490 * MS + 1, 12)));
    let elapsed_ns = 200_000_001;
    assert_eq!(next, Err(Abort::LossLate { elapsed_ns }));
}

/// Verifies: TOR-CAPAG-046 (fails), TOR-CAPAG-004 (holds)
#[test]
fn a_loss_found_later_than_200_ms_aborts() {
    let elapsed_ns = 200_000_001;
    let late = Err(Abort::LossLate { elapsed_ns });
    let begun = Losses::new(&LinkRead {
        after_ns: 107 * MS,
        ..link(100 * MS, 10)
    });
    let mut losses = begun;
    let again = LinkRead {
        after_ns: 300 * MS + 1,
        ..gone(210 * MS, 11)
    };
    let found = losses.pass(&gone(200 * MS, 11), || Ok(again));
    assert_eq!(found, late, "after the start read");

    let mut losses = begun;
    one_look(&mut losses, link(400 * MS, 10)).unwrap();
    let found = pass(&mut losses, gone(600 * MS + 1, 11));
    assert_eq!(found, late, "after the pass before");
}

/// One condition does not hold in each, the first read and the second.
///
/// Verifies: TOR-CAPAG-046 (fails), TOR-CAPAG-004 (holds)
#[test]
fn a_loss_with_another_or_with_the_carrier_there_aborts() {
    let cases = [
        (
            gone(MS, 12),
            gone(MS, 12),
            Abort::LossesAtOnce { losses: 2 },
        ),
        (gone(MS, 11), gone(MS, 12), Abort::LostAgain),
        (link(MS, 11), link(MS, 11), Abort::LinkBack),
        (link(MS, 11), gone(MS, 11), Abort::LinkBack),
        (gone(MS, 11), link(MS, 11), Abort::LinkBack),
    ];
    for (first, second, abort) in cases {
        let mut losses = Losses::new(&link(0, 10));
        assert_eq!(losses.pass(&first, || Ok(second)), Err(abort));
    }
}

/// The time can have made the others, so it is the cause that is told.
///
/// Verifies: TOR-CAPAG-046 (fails), TOR-CAPAG-004 (holds)
#[test]
fn a_loss_found_late_with_another_condition_not_held_is_told_as_late() {
    let at_ns = 200 * MS + 1;
    let late = Abort::LossLate { elapsed_ns: at_ns };
    for (first, second) in [
        (gone(MS, 12), gone(at_ns, 12)),
        (gone(MS, 11), gone(at_ns, 12)),
        (link(MS, 11), gone(at_ns, 11)),
        (gone(MS, 11), link(at_ns, 11)),
        (link(MS, 12), link(at_ns, 13)),
    ] {
        let mut losses = Losses::new(&link(0, 10));
        let found = losses.pass(&first, || Ok(second));
        assert_eq!(found, Err(late.clone()), "{first:?}, {second:?}");
    }
}

/// Verifies: TOR-CAPAG-021 (fails)
#[test]
fn a_second_look_that_fails_aborts() {
    let mut losses = Losses::new(&link(0, 10));
    let failed = Abort::Unread(crate::test_util::os_error());
    let found = losses.pass(&gone(MS, 11), || Err(failed.clone()));
    assert_eq!(found, Err(failed));
}

/// Verifies: TOR-CAPAG-027 (holds), TOR-CAPAG-046 (holds)
#[test]
fn an_unchanged_count_has_no_bound() {
    let mut losses = Losses::new(&link(0, 10));
    let quiet = one_look(&mut losses, link(300_000 * MS, 10));
    assert_eq!(quiet, Ok(false));
    let found = pass(&mut losses, gone(300_200 * MS, 11));
    assert_eq!(found, Ok(true));
}

/// Verifies: TOR-CAPAG-027 (holds), TOR-CAPAG-046 (fails), TOR-CAPAG-004 (holds)
#[test]
fn a_read_with_the_counters_finds_no_loss_and_moves_no_bound() {
    let mut losses = Losses::new(&link(0, 10));
    one_look(&mut losses, link(5 * MS, 10)).unwrap();
    losses.card(&gone(7 * MS, 11)).unwrap();
    // The frames of this pass were taken before its reads, which find the loss.
    assert_eq!(pass(&mut losses, gone(205 * MS, 11)), Ok(true));
    assert_eq!(losses.mark(1), Ok(0));
    assert_eq!(one_look(&mut losses, gone(210 * MS, 11)), Ok(false));
    assert_eq!(losses.mark(1), Ok(1));

    let mut late = Losses::new(&link(0, 10));
    late.card(&gone(195 * MS, 11)).unwrap();
    assert_eq!(
        pass(&mut late, gone(200 * MS + 1, 11)),
        Err(Abort::LossLate {
            elapsed_ns: 200_000_001
        })
    );
}

/// Verifies: TOR-CAPAG-021 (fails)
#[test]
fn a_count_below_the_read_before_aborts() {
    let fell = |before| Abort::CounterFell {
        counter: "carrier_down_count",
        before,
        now: before - 1,
    };
    // After the start read; after a pass and after a read with the counters above it.
    let begun = Losses::new(&link(0, 10));
    let mut passed = begun;
    pass(&mut passed, gone(MS, 11)).unwrap();
    let mut read_with_counters = begun;
    read_with_counters.card(&link(MS, 12)).unwrap();
    for (losses, before) in [(begun, 10), (passed, 11), (read_with_counters, 12)] {
        let lower = link(2 * MS, before - 1);
        let [mut first, mut card, mut end] = [losses; 3];
        assert_eq!(one_look(&mut first, lower), Err(fell(before)));
        assert_eq!(card.card(&lower), Err(fell(before)));
        assert_eq!(end.end(&lower), Err(fell(before)));
    }
    let mut looked = begun;
    let second = looked.pass(&gone(MS, 11), || Ok(gone(MS, 10)));
    assert_eq!(second, Err(fell(11)));
}

/// The losses after passes without a frame that found the count at 10 and then one higher each, up to
/// `count`, and one more.
fn after_passes_up_to(count: u64) -> Losses {
    let read = gone(MS, count);
    Losses {
        last: read,
        newest: count,
        began: count,
        ..Losses::new(&link(0, 10))
    }
}

/// Verifies: TOR-CAPAG-031 (holds)
#[test]
fn n_and_k_of_4294967295_are_written() {
    let mut losses = after_passes_up_to(4_294_967_305);
    assert_eq!(losses.mark(1), Ok(4_294_967_295));
    assert_eq!(losses.total(), Ok(4_294_967_295));
}

/// Verifies: TOR-CAPAG-031 (fails), TOR-CAPAG-004 (holds)
#[test]
fn n_and_k_above_4294967295_abort() {
    let mut losses = after_passes_up_to(4_294_967_306);
    assert_eq!(
        losses.mark(7),
        Err(Abort::MarkTooLarge {
            frame: 7,
            value: 4_294_967_296
        })
    );
    assert_eq!(
        losses.total(),
        Err(Abort::TooLarge {
            what: "losses",
            value: 4_294_967_296
        })
    );
}
