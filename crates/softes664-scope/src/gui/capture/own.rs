// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Whose a capture is: [`Own`], a capture of this program, by the reservation it runs in;
//! [`Remembered`], that capture after its connection has ended, and how long it goes on; [`Found`],
//! what a Connect finds of it; [`Taken`], an End System that somebody else uses.

use std::path::PathBuf;
use std::time::Duration;

use super::ChosenTable;
use super::machine::Line;
use super::steady::Steady;
use crate::remote::client::{Place, Status};
use crate::remote::proto::{Network, Running, SILENCE};

/// Why the dialog holds an End System. Whoever is refused reads it, and a later run of the viewer
/// knows by it the capture that this one left behind.
pub const WHY: &str = "a capture in the viewer";

/// A capture of this program: nobody else can stop it, and the `id` brings it back to a new
/// connection until the agent has heard nothing for a minute.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Own {
    /// The reservation it runs in.
    pub id: String,
    pub end_system: String,
    /// Its name on the capture machine; `None` until the answer to its start is here.
    pub capture: Option<String>,
}

/// An own capture that a later Connect comes back to, with what was chosen for it. Without a
/// connection the agent ends it [`SILENCE`] after the last command it heard. The viewer counts from
/// the moment it sent the last command that the agent answered, so its end is never later than the
/// agent's.
#[derive(Debug, Clone)]
pub struct Remembered {
    pub own: Own,
    pub unticked: Option<Network>,
    pub table: Option<ChosenTable>,
    /// Where its files go, with the table and the note as long as they are not written there.
    pub place: Place,
    /// The connection ended before the answer to its Stop, which the next Connect carries out.
    pub stopping: bool,
    /// Its files could not be copied, although the connection held.
    pub copy_failed: bool,
    /// When the agent ends it unless it hears a command; `None` once it has ended.
    ends: Option<Steady>,
}

impl Remembered {
    /// The capture `own` with what is chosen for it; the agent has answered a command sent at
    /// `heard`.
    pub fn new(
        own: Own,
        unticked: Option<Network>,
        table: Option<ChosenTable>,
        place: Place,
        heard: Steady,
    ) -> Self {
        Self {
            own,
            unticked,
            table,
            place,
            stopping: false,
            copy_failed: false,
            ends: Some(heard + SILENCE),
        }
    }

    /// The agent has answered a command that was sent at `sent`.
    pub fn heard(&mut self, sent: Steady) {
        self.ends = Some(sent + SILENCE);
    }

    /// The agent says that it has ended, or that its reservation has.
    pub fn ended(&mut self) {
        self.ends = None;
    }

    /// Its end does not come as news: it is known, or a Stop was asked for.
    pub fn end_expected(&self) -> bool {
        self.stopping || self.ends.is_none()
    }

    /// How long it still goes on at `now`; `None` in the last second and after it. Shown in whole
    /// seconds, rounded down, this is never too long.
    pub fn left(&self, now: Steady) -> Option<Duration> {
        let left = self.ends?.since(now);
        (left >= Duration::from_secs(1)).then_some(left)
    }

    /// What is known of it without a connection.
    pub fn known(&self) -> Known {
        if self.own.capture.is_none() {
            Known::StartAsked
        } else if self.stopping {
            Known::StopAsked
        } else {
            Known::Runs
        }
    }
}

/// What the viewer knows of its capture that has no connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Known {
    /// It ran.
    Runs,
    /// Its Start had no answer: there may be none, and its name is not known.
    StartAsked,
    /// Its Stop had no answer: it may have ended.
    StopAsked,
}

/// What a Connect has to come back to.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Back {
    /// The capture remembered for the address.
    pub own: Option<Own>,
    /// [`Remembered::end_expected`] of it.
    pub end_expected: bool,
    /// [`Remembered::copy_failed`] of it.
    pub copy_failed: bool,
    /// The reservations of the captures that are [`Remembered::stopping`], at any address: another
    /// spelling of it may lead to the same capture.
    pub stopping: Vec<String>,
    /// [`Remembered::place`] of every remembered capture, by its reservation, for the same reason.
    pub places: Vec<(String, Place)>,
    /// Where the captures go. Without a folder no capture is started or taken up, so there is no
    /// `own`.
    pub dir: Option<PathBuf>,
}

/// What a Connect found of an own capture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Found {
    /// None that goes on or could be fetched: the form, with these lines under the address.
    Nothing(Vec<Line>),
    /// It runs; the agent has answered a command in its reservation that was sent at `heard`.
    Running {
        /// Its reservation.
        id: String,
        running: Box<Running>,
        heard: Steady,
        /// The Stop that had no answer is carried out now.
        stopping: bool,
        /// Where its files go.
        place: Place,
    },
    /// It has ended, as `line` says, and is being copied. `size`: the bytes of its recordings, 0 when
    /// they are not known yet.
    Ended { line: Line, size: u64 },
}

/// An End System that somebody else uses: no capture of it can be started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Taken {
    pub end_system: String,
    /// Who reserved it and why; `None` when it is only being captured.
    pub by: Option<(String, String)>,
}

/// The End Systems that `status` shows in use, but for those of the reservations `mine`.
pub fn in_use(status: &Status, mine: &[String]) -> Vec<Taken> {
    let mut all = Vec::new();
    for r in status.reservations.iter().filter(|r| !mine.contains(&r.id)) {
        all.extend(r.end_systems.iter().map(|es| Taken {
            end_system: es.clone(),
            by: Some((r.who.clone(), r.why.clone())),
        }));
    }
    let reserved = |es: &String| {
        let mut held = status.reservations.iter();
        held.any(|r| r.end_systems.contains(es))
    };
    for c in &status.captures {
        if !reserved(&c.end_system) {
            all.push(Taken {
                end_system: c.end_system.clone(),
                by: None,
            });
        }
    }
    all
}
