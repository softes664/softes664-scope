// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The checks of the board frames: which frames are board frames (030), the start every other frame
//! check shares, the checks of each frame's own bytes (031, 032, 033, 039, in `headers`), of its
//! addresses and of the ports and sizes of the datagrams (034, 035, 043, in `ports`), of their
//! fragments (036, 037, 038, in `fragments`) and of the order of the frames (040, 101, in `order`).
//!
//! 030 to 034 and 039 read the frames and the table alone, 040 also the pauses before a frame: they
//! are judged without a placement too (TOR-TXCAP-114). 035 to 038, 043 and 101 read the datagrams
//! and the sub-VLs, which take the entries that went by in the pauses.

use std::fmt;

use scope_decode::table::Table;

use super::board::{self, UID_030};
use super::{BETWEEN_TEXTS, Board, BoardFrame, Inputs, Outcome};
use crate::out::{Failure, Place};

mod fragments;
mod headers;
mod order;
mod ports;

pub(super) use fragments::{check_036, check_037, check_038};
pub(super) use headers::{check_031, check_032, check_033, check_039};
pub(super) use order::{check_040, check_101};
pub(super) use ports::{check_034, check_035, check_043};

// The UIDs of the frame checks after 030 (whose UID `board` holds).
const UID_031: u16 = 31;
/// The UID of the check of the frame length, which fails at every frame that ends before the end of
/// its IP total length field: the check of the padding is blocked by it.
const UID_032: u16 = 32;
/// The UID of the IPv4 header check, which fails at every frame that ends within the header: a
/// check without the addresses is blocked by it.
const UID_033: u16 = 33;
const UID_034: u16 = 34;
/// The UID of the UDP header check, which fails at every first fragment that ends before its UDP
/// ports: the check of the message size is blocked by it.
const UID_035: u16 = 35;
const UID_036: u16 = 36;
const UID_037: u16 = 37;
const UID_038: u16 = 38;
const UID_039: u16 = 39;
const UID_040: u16 = 40;
const UID_043: u16 = 43;
const UID_101: u16 = 101;

/// The failure of check `uid` at `place` for `texts`, those joined by `; `; `None` without a text.
fn failure(uid: u16, place: Place, texts: &[String]) -> Option<Failure> {
    (!texts.is_empty()).then(|| Failure {
        uid,
        place,
        text: texts.join(BETWEEN_TEXTS),
    })
}

/// The outcome of check `uid` that judges each board frame of `inputs` by itself: one failure at
/// each frame for which `judge` gives texts, those joined by `; `.
fn per_frame(
    inputs: &Inputs<'_>,
    uid: u16,
    judge: impl Fn(&BoardFrame<'_>) -> Vec<String>,
) -> Outcome {
    each_frame(&inputs.board, uid, |_, f| Ok(judge(f)))
}

/// The outcome of check `uid` on each frame of `board`: `judge`, given the frame's index in
/// [`Board::frames`] and the frame, gives the texts of its failure there (joined by `; `), none
/// when the frame passes, or as the error the UID of the check whose failure left it without its
/// input, the same one at every frame.
fn each_frame(
    board: &Board<'_>,
    uid: u16,
    judge: impl Fn(usize, &BoardFrame<'_>) -> Result<Vec<String>, u16>,
) -> Outcome {
    let mut out = Outcome::default();
    for (i, f) in board.frames.iter().enumerate() {
        match judge(i, f) {
            Ok(texts) => out.failures.extend(failure(uid, f.place, &texts)),
            Err(by) => out.blocked_by = Some(by),
        }
    }
    out
}

/// 030: fails at each board frame whose source is the End System's address of another network than
/// the option's.
///
/// Implements: TOR-TXCAP-030
pub(super) fn check_030(inputs: &Inputs<'_>) -> Outcome {
    let net = inputs.options.net;
    let user_id = inputs.table.user_id;
    per_frame(inputs, UID_030, |f| {
        if f.net == net {
            return Vec::new();
        }
        vec![format!(
            "source {} is the address on network {}, not {}",
            Mac(board::source(user_id, f.net)),
            f.net.name(),
            net.name()
        )]
    })
}

/// The `vl_id` of VL record `vl` of `table`, written in decimal.
fn vl_id(table: &Table, vl: usize) -> String {
    table
        .vls
        .get(vl)
        .map_or_else(String::new, |v| v.vl_id.to_string())
}

/// A MAC address, written as six pairs of hex digits joined by `:`.
struct Mac([u8; 6]);

impl fmt::Display for Mac {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [a, b, c, d, e, g] = self.0;
        write!(f, "{a:02x}:{b:02x}:{c:02x}:{d:02x}:{e:02x}:{g:02x}")
    }
}

/// An IPv4 address, written as four decimal bytes joined by `.`.
struct Ip([u8; 4]);

impl fmt::Display for Ip {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [a, b, c, d] = self.0;
        write!(f, "{a}.{b}.{c}.{d}")
    }
}

#[cfg(test)]
mod tests;
