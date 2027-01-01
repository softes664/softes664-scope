// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The reservation a capture runs in: the one of `SCOPE_RESERVATION`, or one that `capture` takes
//! for itself and releases once the capture has ended.

use std::sync::atomic::AtomicBool;

use crate::remote::client::{self, Error, Session};

/// Why an End System is reserved that `capture` holds for itself; shown to whoever is refused.
const WHY: &str = "a capture";

/// The reservation a capture runs in.
pub(super) struct Held {
    pub id: String,
    /// Taken by this `capture`: it ends with the connection at the latest.
    pub own: bool,
}

impl Held {
    /// The reservation of `SCOPE_RESERVATION`, else a new one of `end_system` on the connection of
    /// `s`. `stop` ends the wait; the session is then of no more use, and its end frees the End
    /// System.
    ///
    /// # Errors
    /// As [`Session::reserve`]; a refusal names who holds the End System and why.
    pub fn take(s: &mut Session, end_system: &str, stop: &AtomicBool) -> Result<Self, Error> {
        if let Some(id) = client::reservation() {
            return Ok(Self { id, own: false });
        }
        let end_systems = [end_system.to_owned()];
        let who = client::default_who();
        let id = s.reserve(&end_systems, &who, WHY, false, Some(stop))?;
        Ok(Self { id, own: true })
    }

    /// Releases a reservation of its own; one of `SCOPE_RESERVATION` stays. One that has ended
    /// already is fine. `abort` ends the wait.
    ///
    /// # Errors
    /// As [`Session::end_reservation`].
    pub fn release(&self, s: &mut Session, abort: &AtomicBool) -> Result<(), Error> {
        if !self.own {
            return Ok(());
        }
        s.end_reservation(&self.id, Some(abort))
    }

    /// What becomes of the capture `capture` when the connection is lost, for a message.
    pub fn after_loss(&self, capture: &str) -> String {
        if self.own {
            format!(
                "the agent ends the capture {capture} within about a minute and keeps its files"
            )
        } else {
            format!("the capture {capture} {}", self.lasts())
        }
    }

    /// The same when the `start` got no answer: the agent carries out one that it has read.
    pub fn after_lost_start(&self) -> String {
        if self.own {
            "if a capture has started, the agent ends it within about a minute and keeps its files"
                .into()
        } else {
            format!("if a capture has started, it {}", self.lasts())
        }
    }

    fn lasts(&self) -> String {
        format!(
            "lasts as long as the reservation {}, and the agent keeps its files \
             (`softes664-scope status` shows both while they last)",
            self.id
        )
    }
}
