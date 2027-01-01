// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The files of a comparison damaged at random (TOR-TXCAP-012): its table, either capture, and the
//! comment of a clock block of either.

use std::io;

use scope_decode::table::{HEADER_LEN, PORT_LEN, VL_LEN};

use super::agent_capture::{AgentCapture, COMMENT, Value, set_comment};
use super::changes::{SplitMix64, damage_file};
use super::common::{compare_args, form_error};
use super::{in_process, in_time, one_vl, with_crc};

/// The frames of each capture.
const FRAMES: u16 = 300;

/// What a seed damages.
#[derive(Debug, Clone, Copy)]
pub(super) enum Which {
    Table,
    /// The records of the table before its entries, its CRC-32 written again after the damage.
    TableCrc,
    /// The capture of network A.
    A,
    /// That of network B.
    B,
    /// The comment of a clock block, of A for an even seed.
    Clock,
}

/// The files of a comparison: the table, the capture of A and that of B.
pub(super) type Files = [Vec<u8>; 3];

/// Those of a right recording with `which` damaged by seed `seed`.
pub(super) fn damaged(which: Which, seed: u64) -> Files {
    let table = one_vl::table_of_both();
    let mut pair = one_vl::pair(FRAMES);
    if matches!(which, Which::Clock) {
        damage_clock(&mut pair[usize::from(seed % 2 == 1)], seed);
    }
    let [a, b] = pair.map(|capture| capture.bytes());
    match which {
        Which::Table => [damage_file(&table, seed), a, b],
        Which::TableCrc => {
            let (records, entries) = table.split_at(HEADER_LEN + VL_LEN + PORT_LEN);
            let table = [&damage_file(records, seed), entries].concat();
            [with_crc(table), a, b]
        }
        Which::A => [table, damage_file(&a, seed), b],
        Which::B => [table, a, damage_file(&b, seed)],
        Which::Clock => [table, a, b],
    }
}

/// Changes the comment of a clock block of `capture` as seed `seed` gives: a digit for another one
/// in two of three, else the text as [`damage_file`] changes a file, kept in ASCII.
fn damage_clock(capture: &mut AgentCapture, seed: u64) {
    let mut r = SplitMix64(seed);
    let at = r.below_len(capture.clocks.len());
    let options = &mut capture.clocks[at].1.options;
    let comment = options.iter().find(|o| o.code == COMMENT).unwrap();
    let Value::Bytes(text) = &comment.value else {
        panic!("{comment:?}")
    };
    let mut text = text.clone();
    if r.below(3) > 0 {
        let is_digit = |at: &usize| text[*at].is_ascii_digit();
        let digits: Vec<usize> = (0..text.len()).filter(is_digit).collect();
        text[digits[r.below_len(digits.len())]] = b'0' + r.byte() % 10;
    } else {
        text = damage_file(&text, seed);
        for byte in &mut text {
            *byte &= 0x7F;
        }
    }
    set_comment(options, std::str::from_utf8(&text).unwrap());
}

/// The exit status of the comparison of `files`, which must end in form within the deadline;
/// `what` names it.
fn status_of(what: &str, files: Files) -> u8 {
    let ran = in_time(move || {
        let [table, a, b] = &files;
        in_process(&compare_args("t", "a", "b"), |path| match path.to_str() {
            Some("t") => Ok(table.clone()),
            Some("a") => Ok(a.clone()),
            Some("b") => Ok(b.clone()),
            _ => Err(io::ErrorKind::NotFound.into()),
        })
    });
    let (out, status) = ran.unwrap_or_else(|e| panic!("{what}: {e}"));
    assert_eq!(form_error(&out, status), None, "{what}");
    status
}

/// Verifies TOR-TXCAP-012: the whole pair passes, every damaged one ends in form, and the seeds
/// of each kind of damage reach the ends given with it: `PASS`, `FAIL`, an input error.
#[test]
fn tor_txcap_012_a_comparison_of_damaged_files_ends_in_form() {
    let whole = [one_vl::table_of_both()].into_iter();
    let whole = whole.chain(one_vl::pair(FRAMES).map(|capture| capture.bytes()));
    let whole: Vec<Vec<u8>> = whole.collect();
    assert_eq!(status_of("whole", whole.try_into().unwrap()), 0);
    for (which, reached) in [
        (Which::Table, [false, false, true]),
        (Which::TableCrc, [true, false, true]),
        (Which::A, [false, true, true]),
        (Which::B, [false, true, true]),
        (Which::Clock, [true, false, true]),
    ] {
        let mut ends = [0_u32; 3];
        for seed in 1..=100 {
            let status = status_of(&format!("{which:?} seed {seed}"), damaged(which, seed));
            ends[usize::from(status)] += 1;
        }
        eprintln!("{which:?}: {ends:?}");
        let missed = ends.iter().zip(reached).any(|(&n, want)| want && n == 0);
        assert!(!missed, "{which:?}: {ends:?}");
    }
}
