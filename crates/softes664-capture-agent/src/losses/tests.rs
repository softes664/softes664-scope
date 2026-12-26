// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The losses of the link: where their marks lie, K, the 20 ms and the refused values.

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

/// The marks of a recording whose passes come 5 ms apart: each pass with its number of frames and
/// the count its read gives. The start read gives 10. The losses are returned too.
fn marks(passes: &[(usize, u64)]) -> (Vec<u32>, Losses) {
    let mut losses = Losses::new(&link(0, 10));
    let mut marks = Vec::new();
    let mut at_ns = 0;
    for &(frames, count) in passes {
        at_ns += 5 * MS;
        losses.pass(&link(at_ns, count)).unwrap();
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
    // Two at once, then passes without a frame, one more loss among them; later another one.
    let passes = [
        (1, 10),
        (1, 12),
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
    let (marks, losses) = marks(&[(1, 11), (1, 11), (1, 13), (0, 13)]);
    assert_eq!(marks, [0, 1, 0]);
    assert_eq!(losses.total(), Ok(3));
}

/// Verifies: TOR-CAPAG-027 (holds), TOR-CAPAG-030 (holds)
#[test]
fn a_loss_that_the_end_read_finds_has_no_bound() {
    let mut losses = Losses::new(&link(0, 10));
    assert_eq!(losses.pass(&link(5 * MS, 10)), Ok(false));
    assert_eq!(losses.end(&link(2000 * MS, 12)), Ok(true));
    assert_eq!(losses.total(), Ok(2));

    let mut quiet = Losses::new(&link(0, 10));
    assert_eq!(quiet.end(&link(2000 * MS, 10)), Ok(false));
    assert_eq!(quiet.total(), Ok(0));
}

/// Verifies: TOR-CAPAG-027 (holds)
#[test]
fn a_loss_found_within_20_ms_is_placed() {
    // From the clock before the read before to the clock after this one.
    let mut losses = Losses::new(&LinkRead {
        before_ns: 100 * MS,
        after_ns: 107 * MS,
        carrier_after_ns: 108 * MS,
        ..link(0, 10)
    });
    let found = LinkRead {
        before_ns: 110 * MS,
        after_ns: 120 * MS,
        // The wait for the carrier is no part of it.
        carrier_after_ns: 190 * MS,
        ..link(0, 11)
    };
    assert_eq!(losses.pass(&found), Ok(true));
    let next = LinkRead {
        before_ns: 129 * MS,
        after_ns: 130 * MS,
        ..link(0, 12)
    };
    assert_eq!(losses.pass(&next), Ok(true));
}

/// Verifies: TOR-CAPAG-027 (fails), TOR-CAPAG-004 (holds)
#[test]
fn a_loss_found_later_than_20_ms_aborts() {
    let late = Err(Abort::LossLate {
        elapsed_ns: 20_000_001,
    });
    let mut losses = Losses::new(&LinkRead {
        after_ns: 107 * MS,
        ..link(100 * MS, 10)
    });
    let found = LinkRead {
        after_ns: 120 * MS + 1,
        ..link(110 * MS, 11)
    };
    assert_eq!(losses.pass(&found), late, "after the start read");

    let mut losses = Losses::new(&link(0, 10));
    losses.pass(&link(100 * MS, 10)).unwrap();
    assert_eq!(
        losses.pass(&link(120 * MS + 1, 11)),
        late,
        "after the pass before"
    );
}

/// Verifies: TOR-CAPAG-027 (holds)
#[test]
fn an_unchanged_count_has_no_bound() {
    let mut losses = Losses::new(&link(0, 10));
    assert_eq!(losses.pass(&link(300_000 * MS, 10)), Ok(false));
    assert_eq!(losses.pass(&link(300_020 * MS, 11)), Ok(true));
}

/// Verifies: TOR-CAPAG-027 (holds), TOR-CAPAG-027 (fails), TOR-CAPAG-004 (holds)
#[test]
fn a_read_with_the_counters_finds_no_loss_and_moves_no_bound() {
    let mut losses = Losses::new(&link(0, 10));
    losses.pass(&link(5 * MS, 10)).unwrap();
    losses.card(&link(7 * MS, 11)).unwrap();
    // The frames of this pass were taken before its read, which finds the loss.
    assert_eq!(losses.pass(&link(25 * MS, 11)), Ok(true));
    assert_eq!(losses.mark(1), Ok(0));
    assert_eq!(losses.pass(&link(30 * MS, 11)), Ok(false));
    assert_eq!(losses.mark(1), Ok(1));

    let mut late = Losses::new(&link(0, 10));
    late.card(&link(15 * MS, 11)).unwrap();
    assert_eq!(
        late.pass(&link(20 * MS + 1, 11)),
        Err(Abort::LossLate {
            elapsed_ns: 20_000_001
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
    passed.pass(&link(MS, 12)).unwrap();
    let mut read_with_counters = begun;
    read_with_counters.card(&link(MS, 12)).unwrap();
    for (losses, before) in [(begun, 10), (passed, 12), (read_with_counters, 12)] {
        let lower = link(2 * MS, before - 1);
        let [mut pass, mut card, mut end] = [losses; 3];
        assert_eq!(pass.pass(&lower), Err(fell(before)));
        assert_eq!(card.card(&lower), Err(fell(before)));
        assert_eq!(end.end(&lower), Err(fell(before)));
    }
}

/// Verifies: TOR-CAPAG-031 (holds)
#[test]
fn n_and_k_of_4294967295_are_written() {
    let mut losses = Losses::new(&link(0, 10));
    losses.pass(&link(MS, 4_294_967_305)).unwrap();
    losses.pass(&link(2 * MS, 4_294_967_305)).unwrap();
    assert_eq!(losses.mark(1), Ok(4_294_967_295));
    assert_eq!(losses.total(), Ok(4_294_967_295));
}

/// Verifies: TOR-CAPAG-031 (fails), TOR-CAPAG-004 (holds)
#[test]
fn n_and_k_above_4294967295_abort() {
    let mut losses = Losses::new(&link(0, 10));
    losses.pass(&link(MS, 4_294_967_306)).unwrap();
    losses.pass(&link(2 * MS, 4_294_967_306)).unwrap();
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
