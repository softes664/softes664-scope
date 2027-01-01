// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The jitter of each VL (TOR-TXCAP-094) and the phase of the network (TOR-TXCAP-095): the delays
//! of the ES frames against the limit Ls.

use super::super::pauses::Extent;
use super::super::placement::{placed, vl_name};
use super::super::{Inputs, Outcome};
use crate::out::{Failure, Place};

/// The UID of the check of the jitter of each VL.
const UID_094: u16 = 94;
/// The UID of the check of the phase of the network.
const UID_095: u16 = 95;

/// 094: fails, for each transmit VL, at the latest of the ES frames on its entries when their
/// delays spread over more than Ls.
///
/// Implements: TOR-TXCAP-094
pub(in crate::checks) fn check_094(inputs: &Inputs<'_>) -> Outcome {
    let vls = placed(inputs).into_iter().flat_map(|p| &p.delays.vls);
    let wide = vls.filter(|(_, extent)| extent.spread.above(inputs.limits.ls_ns));
    let failure = |(&vl, extent): (&usize, &Extent)| {
        let name = vl_name(&inputs.table, vl);
        let which = format!("the latest frame on the entries of {name}");
        spread_failure(inputs, UID_094, extent, &which)
    };
    Outcome {
        failures: wide.map(failure).collect(),
        ..Outcome::of(inputs)
    }
}

/// 095: fails at the latest ES frame when the delays of all spread over more than Ls.
///
/// Implements: TOR-TXCAP-095
pub(in crate::checks) fn check_095(inputs: &Inputs<'_>) -> Outcome {
    let network = placed(inputs).map(|p| &p.delays.network);
    let wide = network.filter(|extent| extent.spread.above(inputs.limits.ls_ns));
    let failure = |extent| spread_failure(inputs, UID_095, extent, "the latest of all ES frames");
    Outcome {
        failures: wide.map(failure).into_iter().collect(),
        ..Outcome::of(inputs)
    }
}

/// The failure of check `uid` for the spread of `extent`, at its latest frame, which the text calls
/// `which`.
fn spread_failure(inputs: &Inputs<'_>, uid: u16, extent: &Extent, which: &str) -> Failure {
    let latest = inputs.board.frames.get(extent.latest);
    let (spread_ns, ls_ns) = (extent.spread.ceil_ns(), inputs.limits.ls_ns);
    Failure {
        uid,
        // A placement has a frame for each of the board: never the run.
        place: latest.map_or(Place::Run, |frame| frame.place),
        text: format!("{which}: their delays spread over {spread_ns} ns, above Ls {ls_ns} ns"),
    }
}
