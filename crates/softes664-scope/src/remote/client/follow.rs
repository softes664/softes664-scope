// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! A client's own capture, known by its file name. It runs in a reservation: only a client with the
//! reservation's id stops it, and it ends with the reservation at the latest. Once it has ended,
//! any client may fetch its file, delete it and start the next capture.

use std::sync::atomic::AtomicBool;

use super::session::{Error, Session};
use crate::remote::proto::{self, Outcome, Running};

/// Where a capture stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Followed {
    /// It runs.
    Running(Running),
    /// It has ended; `None` when the agent no longer knows how, as another capture of its End
    /// System ended since.
    Ended(Option<Outcome>),
}

impl Session {
    /// Asks where the capture `file` stands.
    ///
    /// # Errors
    /// As [`Session::status`].
    pub fn follow(&mut self, file: &str) -> Result<Followed, Error> {
        let status = self.status(None)?;
        if let Some(running) = status.captures.into_iter().find(|c| c.file == file) {
            return Ok(Followed::Running(running));
        }
        let last = status.last.into_iter().find(|l| l.file == file);
        Ok(Followed::Ended(last.map(|l| l.outcome)))
    }

    /// Stops the capture `file` in the reservation `reservation`, unless it has ended already, and
    /// gives how it ended, as [`Followed::Ended`] does. Never stops another capture.
    ///
    /// # Errors
    /// The agent's refusal of the `stop` while the capture runs on, an unexpected answer, or a
    /// broken session.
    pub fn finish(&mut self, file: &str, reservation: &str) -> Result<Option<Outcome>, Error> {
        let refused = match self.stop(file, Some(reservation)) {
            Ok(st) => return Ok(Some(Outcome::Done(st.totals))),
            Err(e @ Error::Agent { .. }) => e,
            Err(e) => return Err(e),
        };
        match self.follow(file)? {
            Followed::Running(_) => Err(refused),
            Followed::Ended(outcome) => Ok(outcome),
        }
    }

    /// Ends the reservation `id`; one that has ended already is fine. `abort` ends the wait.
    ///
    /// # Errors
    /// No answer, an unexpected one, [`Error::Aborted`], or a broken session.
    pub fn end_reservation(&mut self, id: &str, abort: Option<&AtomicBool>) -> Result<(), Error> {
        match self.release(id, abort) {
            // the agent refuses only the release of a reservation that is not held
            Err(Error::Agent { .. }) => Ok(()),
            released => released,
        }
    }

    /// Deletes the agent's copy of `file` after a verified fetch. A copy that another client has
    /// deleted is fine, and so is one that another client still fetches: it is left to that one.
    ///
    /// # Errors
    /// Any other `error` of the agent, an unexpected answer, or a broken session.
    pub fn discard(&mut self, file: &str) -> Result<(), Error> {
        match self.delete(file) {
            Err(Error::Agent { msg, .. })
                if msg == proto::no_such_file(file) || msg.starts_with(&proto::in_use(file)) =>
            {
                Ok(())
            }
            result => result,
        }
    }
}
