// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The checks of the times of the ES frames against the table: the BAG of each VL (TOR-TXCAP-091,
//! in `bag`), the jitter of each VL and the phase of the network (094, 095, in `jitter`), and the
//! sequence numbers of each VL across the pauses (077, in `numbers`); and the input error judged
//! after all checks, a step that could hide a missing frame (109, in `hidden`).
//!
//! 077, 094, 095 and 109 read the placement of the run ([`Placement`](super::Placement)), 091 the
//! stamps alone. Without an ES frame they find nothing: 050 fails at the run then. 091 is asked
//! before the placement: where it fails, a capture with a pause or of too few frames gets none, and
//! the others are not judged (114).

mod bag;
mod hidden;
mod jitter;
mod numbers;

pub(crate) use bag::unnamed_early_frames;
pub(super) use bag::{check_091, early_frames, leads_ns_e9};
pub(crate) use hidden::{HidingStep, hiding_step};
pub(super) use jitter::{check_094, check_095};
pub(super) use numbers::{LastFrame, advanced, check_077};

#[cfg(test)]
#[expect(
    clippy::arithmetic_side_effects,
    reason = "test arithmetic on record indices and stamps"
)]
mod tests;
