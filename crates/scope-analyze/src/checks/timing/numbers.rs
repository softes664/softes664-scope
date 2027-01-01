// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The sequence numbers of each VL across the pauses (TOR-TXCAP-077): the End System goes on
//! sending in a pause, so each entry of the VL that went by in it took a number.

use std::collections::BTreeMap;

use super::super::pauses::{LOST_OUT_OF_RANGE, Passed};
use super::super::placement::{placed, vl_name};
use super::super::{Inputs, Outcome};
use crate::out::Failure;
use crate::result::codes::Code;
use crate::result::reasons::Place;

/// The UID of the check of the sequence numbers across a pause.
const UID_077: u16 = 77;

/// The number of steps after which the sequence numbers repeat: 1 to 255 (TOR-TXCAP-040).
const CYCLE: u64 = 255;

/// An ES frame of a VL, as the next one of the VL is judged against it.
#[derive(Debug, Clone, Copy)]
pub(in crate::checks) struct LastFrame {
    /// Its record number.
    pub record: u64,
    /// Its sequence number.
    pub sn: u8,
    /// What lies in the pauses before it.
    pub passed: Passed,
}

/// 077: fails at each ES frame of a transmit VL with a pause between it and the VL's ES frame
/// before it when its sequence number is not the one before advanced by one more than the TX
/// entries of the VL in the pauses between.
///
/// Implements: TOR-TXCAP-077
pub(in crate::checks) fn check_077(inputs: &Inputs<'_>) -> Outcome {
    let mut out = Outcome::of(inputs);
    // Without a placement the entries that went by in the pauses are not known.
    if placed(inputs).is_none() {
        return out;
    }
    // Per VL record its last ES frame.
    let mut last: BTreeMap<usize, LastFrame> = BTreeMap::new();
    for (frame, &passed) in inputs.board.frames.iter().zip(&inputs.datagrams.passed) {
        let Some(vl) = frame.vl else {
            continue;
        };
        // The number is the last byte of a frame of any length (TOR-TXCAP-040). A frame of a VL has
        // its addresses, so there is one; 0 would fail, as no step gives it.
        let sn = frame.record.data.last().copied().unwrap_or_default();
        let record = frame.record.number;
        let before = last.insert(vl, LastFrame { record, sn, passed });
        let Some(before) = before.filter(|b| b.passed.pauses != passed.pauses) else {
            continue;
        };
        let text = match entries_between(before.passed, passed) {
            Some(entries) => {
                let next = advanced(before.sn, entries);
                if sn == next {
                    continue;
                }
                let place = Place::Frame(record);
                let before_record = before.record.into();
                if sn == 0 {
                    out.reasons.add(Code::Seq004, place, &[before_record]);
                } else {
                    let values = [sn.into(), next.into(), before_record, entries.into()];
                    out.reasons.add(Code::Seq003, place, &values);
                }
                format!(
                    "sequence number {sn} is not {next}: frame {} has {}, TX entries of the VL in \
                     the pauses between: {entries}",
                    before.record, before.sn,
                )
            }
            None => LOST_OUT_OF_RANGE.to_owned(),
        };
        out.failures.push(Failure {
            uid: UID_077,
            place: frame.place,
            text: format!("{}: {text}", vl_name(&inputs.table, vl)),
        });
    }
    out
}

/// The TX entries of a VL in the pauses between two of its frames, `before` and `after` what lies
/// in the pauses before each; `None` when one is not known or they fall, which no placement gives.
fn entries_between(before: Passed, after: Passed) -> Option<u64> {
    after.lost?.checked_sub(before.lost?)
}

/// The sequence number `entries` + 1 steps after `sn`, one step from n to n + 1 and from 255 to
/// 1.
///
/// Implements: TOR-TXCAP-040, TOR-TXCAP-077
pub(in crate::checks) fn advanced(sn: u8, entries: u64) -> u8 {
    // The divisor is not 0, the sum below 2 x 255 and the result 1 to 255: no step gives another
    // value than that of the integers.
    let steps = u64::from(sn).saturating_add(entries.checked_rem(CYCLE).unwrap_or_default());
    let next = steps.checked_rem(CYCLE).unwrap_or_default();
    u8::try_from(next).unwrap_or_default().saturating_add(1)
}
