// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The checks of a run: the registry, the requirements a run judges, and the failure list the
//! verdict comes from (TOR-TXCAP-007).
//!
//! [`run_with`] runs, for each requirement of its list (that of a run is [`judged`]), the checks of
//! the registry that implement it. A requirement of the list without a check fails as not built, so
//! a run can end `PASS` only when every check of the list is built, ran, and found nothing.

use scope_decode::table::Table;

use crate::cli::Options;
use crate::limits::Limits;
use crate::out::{Failure, Results};
use crate::pcapng::Capture;
use crate::result::codes::When;
use crate::result::reasons::Reasons;

mod board;
mod datagrams;
mod frames;
mod pauses;
mod placement;
#[cfg(test)]
#[expect(
    clippy::arithmetic_side_effects,
    reason = "test arithmetic on the sizes and stamps of the inputs it builds"
)]
pub(crate) mod testkit;
mod timing;
mod tolerances;
mod unfit;
mod values;

pub use board::{Board, BoardFrame, select};
pub(crate) use board::{Destinations, source};
pub(crate) use datagrams::{Datagrams, Ports};
pub(crate) use pauses::{
    Certain, Pauses, Placement, PlacementError, Refusal, of_run as placement_of,
};
pub(crate) use timing::{HidingStep, hiding_step, unnamed_early_frames};
pub(crate) use unfit::{Entries, unfit};
#[cfg(test)]
pub(crate) use unfit::{cuts_counted, tests::whole};

/// What the checks judge: the options, the decoded inputs, the limits they give, the ES frames
/// of the capture, their places in the schedule, the ports they may be of and their datagrams.
#[derive(Debug, Clone)]
pub struct Inputs<'a> {
    /// The options of the run.
    pub options: Options,
    /// Whether the run has a result file, for which the checks give their reasons too.
    pub detailed: bool,
    /// The configuration table.
    pub table: Table,
    /// The capture.
    pub capture: Capture<'a>,
    /// The limits the table and the capture give.
    pub limits: Limits,
    /// The ES frames of the capture.
    pub board: Board<'a>,
    /// Where the ES frames lie in the schedule, if they are placed.
    pub(crate) placement: Placement,
    /// The transmit ports of the VLs the End System sends on the network.
    pub(crate) ports: Ports,
    /// The datagrams of the ES frames.
    pub(crate) datagrams: Datagrams,
}

impl<'a> Inputs<'a> {
    /// The inputs of a run without a result file: the `limits` of `table` and `capture`
    /// ([`inputs::limits`](crate::inputs::limits)), the ES frames `board` of the capture
    /// ([`select`]) and their `placement` ([`placement_of`], or one a test gives).
    pub(crate) fn new(
        options: Options,
        table: Table,
        capture: Capture<'a>,
        limits: Limits,
        board: Board<'a>,
        placement: Placement,
    ) -> Inputs<'a> {
        let ports = Ports::new(&table, options.net);
        let datagrams = Datagrams::of_run(&board, &ports, &placement);
        Inputs {
            options,
            detailed: false,
            table,
            capture,
            limits,
            board,
            placement,
            ports,
            datagrams,
        }
    }

    /// No reason yet; it takes, for a run with a result file, those of the codes that are judged
    /// with its placement or without one.
    ///
    /// Implements: TOR-TXCAP-161
    pub(crate) fn reasons(&self) -> Reasons {
        if !self.detailed {
            return Reasons::default();
        }
        Reasons::of_run(match &self.placement {
            Placement::NoFrame => vec![],
            Placement::NotTaken(_) => vec![When::Unplaced],
            Placement::Placed(p) if p.fits => vec![When::Placed, When::Fitting, When::Sure],
            Placement::Placed(p) if p.pauses.is_empty() => vec![When::Placed, When::Sure],
            Placement::Placed(_) => vec![When::Placed],
        })
    }
}

/// What one check found: its failures and, at the same time, the check whose failure left it
/// without the rest of its input.
///
/// Several failures at one place become one line, their texts joined by `; `. A blocker that has
/// no failure line of its own (judged, blocked or not built), or that is the check itself, makes
/// the check fail at the run.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Outcome {
    /// The failures at the places it could judge.
    pub failures: Vec<Failure>,
    /// The UID of the failed check that left it without input, in whole or in part (of several,
    /// the lowest; of the blockers of all checks of a requirement, the lowest that qualifies is
    /// named).
    pub blocked_by: Option<u16>,
    /// Why it failed and what it could not judge, for the result file.
    pub reasons: Reasons,
}

impl Outcome {
    /// One that found nothing yet on `inputs`.
    fn of(inputs: &Inputs<'_>) -> Outcome {
        Outcome {
            reasons: inputs.reasons(),
            ..Outcome::default()
        }
    }
}

/// What stands between the texts of the failures of one requirement at one place.
const BETWEEN_TEXTS: &str = "; ";

/// The function of a check.
pub type CheckFn = fn(&Inputs<'_>) -> Outcome;

/// A check: the requirement it implements and its function.
#[derive(Debug, Clone, Copy)]
pub struct Check {
    /// The number of the requirement (`nnn` of `TOR-TXCAP-nnn`).
    pub uid: u16,
    /// Runs it.
    pub run: CheckFn,
}

/// The checks this version has.
pub const REGISTRY: &[Check] = &[
    Check {
        uid: 30,
        run: frames::check_030,
    },
    Check {
        uid: 31,
        run: frames::check_031,
    },
    Check {
        uid: 32,
        run: frames::check_032,
    },
    Check {
        uid: 33,
        run: frames::check_033,
    },
    Check {
        uid: 34,
        run: frames::check_034,
    },
    Check {
        uid: 35,
        run: frames::check_035,
    },
    Check {
        uid: 36,
        run: frames::check_036,
    },
    Check {
        uid: 37,
        run: frames::check_037,
    },
    Check {
        uid: 38,
        run: frames::check_038,
    },
    Check {
        uid: 39,
        run: frames::check_039,
    },
    Check {
        uid: 40,
        run: frames::check_040,
    },
    Check {
        uid: 43,
        run: frames::check_043,
    },
    Check {
        uid: 50,
        run: placement::check_050,
    },
    Check {
        uid: 77,
        run: timing::check_077,
    },
    Check {
        uid: 91,
        run: timing::check_091,
    },
    Check {
        uid: 94,
        run: timing::check_094,
    },
    Check {
        uid: 95,
        run: timing::check_095,
    },
    Check {
        uid: 101,
        run: frames::check_101,
    },
];

/// The requirements a run judges, in UID order, unless no placement is taken
/// ([`JUDGED_WITHOUT_PLACEMENT`]).
///
/// Implements: TOR-TXCAP-007
pub const JUDGED: &[u16] = &[
    30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 43, 50, 77, 91, 94, 95, 101,
];

/// The requirements a run judges whose frames come closer than the BAG allows and are not placed,
/// in UID order: those that need no placement.
///
/// Implements: TOR-TXCAP-007, TOR-TXCAP-114
pub const JUDGED_WITHOUT_PLACEMENT: &[u16] = &[30, 31, 32, 33, 34, 39, 40, 91];

/// The requirements the run on `inputs` judges: [`JUDGED`], or [`JUDGED_WITHOUT_PLACEMENT`] when no
/// placement is taken because frames come closer than the BAG allows.
///
/// Implements: TOR-TXCAP-114
#[must_use]
pub fn judged(inputs: &Inputs<'_>) -> &'static [u16] {
    match inputs.placement {
        Placement::NoFrame | Placement::Placed(_) => JUDGED,
        Placement::NotTaken(_) => JUDGED_WITHOUT_PLACEMENT,
    }
}

/// Runs the checks of `registry` for the requirements `uids`, in their order, and gives every
/// failure line: the failures of the checks, one line per requirement and place; for a
/// requirement whose checks were blocked, one line naming the lowest blocker that has a failure
/// line of its own (judged, blocked or not built) and is not the requirement itself; and a not
/// built line for each requirement of `uids` without a check. A check of a requirement outside
/// `uids` is not run. The values of the run record come with them, whatever the checks find.
///
/// Implements: TOR-TXCAP-007
#[must_use]
pub fn run_with(uids: &[u16], registry: &[Check], inputs: &Inputs<'_>) -> Results {
    let mut judged = Vec::new();
    let mut blocks: Vec<(u16, Vec<u16>)> = Vec::new();
    let mut not_built = Vec::new();
    let mut reasons = Reasons::new(inputs.detailed);
    for &uid in uids {
        let mut built = false;
        let mut by = Vec::new();
        for check in registry.iter().filter(|c| c.uid == uid) {
            built = true;
            let outcome = (check.run)(inputs);
            judged.extend(outcome.failures);
            by.extend(outcome.blocked_by);
            reasons.append(outcome.reasons);
        }
        if !by.is_empty() {
            blocks.push((uid, by));
        }
        if !built {
            not_built.push(uid);
        }
    }
    let mut failures = merged(judged);
    // Every blocked requirement and every one not built gets a line below.
    let has_line = |uid: u16| {
        failures.iter().any(|f| f.uid == uid)
            || blocks.iter().any(|(b, _)| *b == uid)
            || not_built.contains(&uid)
    };
    let blocked: Vec<Failure> = blocks
        .iter()
        .filter_map(|(uid, by)| {
            let named = by
                .iter()
                .copied()
                .filter(|&b| b != *uid && has_line(b))
                .min();
            match named {
                Some(b) => Some(Failure::blocked(*uid, b)),
                None => by.iter().min().map(|&b| Failure::false_block(*uid, b)),
            }
        })
        .collect();
    failures.extend(blocked);
    failures.extend(not_built.into_iter().map(Failure::not_built));
    Results {
        failures,
        values: values::values(inputs),
        reasons,
    }
}

/// `failures` in their order, those of one requirement at one place made one, their texts in
/// order joined by `; `. Both steps are in place, as a capture may fail in every frame (012).
fn merged(mut failures: Vec<Failure>) -> Vec<Failure> {
    failures.sort_unstable();
    failures.dedup_by(|next, kept| {
        let same = next.uid == kept.uid && next.place == kept.place;
        if same {
            kept.text.push_str(BETWEEN_TEXTS);
            kept.text.push_str(&next.text);
        }
        same
    });
    failures
}

#[cfg(test)]
mod tests;
