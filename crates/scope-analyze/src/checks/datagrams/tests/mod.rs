// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The ports, the datagrams and the sub-VLs of the frames on tables of the test kit.

use scope_decode::frame::Addresses;
use scope_decode::table::Table;

use super::Datagrams;
use crate::checks::Inputs;
use crate::checks::testkit;

#[expect(
    clippy::arithmetic_side_effects,
    reason = "test arithmetic on record indices, positions and identifications"
)]
mod datagrams;
#[expect(
    clippy::arithmetic_side_effects,
    reason = "test arithmetic on the positions and lengths of the frames it builds"
)]
mod long;
#[expect(
    clippy::arithmetic_side_effects,
    reason = "test arithmetic on the positions, places and random numbers it draws"
)]
mod oracle;
#[expect(
    clippy::arithmetic_side_effects,
    reason = "test arithmetic on places of bytes"
)]
mod payload;
mod ports;
mod sub_vls;

/// The VL records of VL 17, 18 and 19 of the sample table.
const VL17: usize = 0;
const VL18: usize = 1;
const VL19: usize = 2;

/// The addresses of the ports of VL 17, 18 and 19 of the sample table.
const ADDR_17: Addresses = ([10, 1, 2, 1], [224, 224, 0, 17]);
const ADDR_18: Addresses = ([10, 1, 2, 2], [10, 3, 4, 5]);
const ADDR_19: Addresses = ([10, 1, 2, 3], [224, 224, 0, 19]);

/// The datagrams of `frames` in table `t`, 1 ms apart, the first on the first TX entry, with
/// `pauses`, each given by the index of the frame after it and the TX entries that go by in it.
fn datagrams_of(t: &Table, frames: &[Vec<u8>], pauses: &[(usize, u64)]) -> Datagrams {
    let of = |i: &Inputs<'_>| i.datagrams.clone();
    let found = testkit::with_pauses(t, &testkit::every_ms(frames), pauses, of);
    assert_eq!(found.members.len(), frames.len());
    assert_eq!(found.sub_vls.len(), frames.len());
    found
}
