// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! A client's own capture, known by its name. It runs in a reservation: only a client with the
//! reservation's id stops it, and it ends with the reservation at the latest. Once it has ended,
//! any client may fetch its files, delete them and start the next capture.

use std::sync::atomic::AtomicBool;

use super::session::{Error, Session};
use crate::remote::proto::{self, Finished, Running};

/// Where a capture stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Followed {
    /// It runs.
    Running(Running),
    /// It has ended; `None` when the agent no longer knows how, as another capture of its End
    /// System ended since.
    Ended(Option<Finished>),
}

impl Session {
    /// Asks where the capture `capture` stands.
    ///
    /// # Errors
    /// As [`Session::status`].
    pub fn follow(&mut self, capture: &str) -> Result<Followed, Error> {
        let status = self.status(None)?;
        if let Some(running) = status.captures.into_iter().find(|c| c.capture == capture) {
            return Ok(Followed::Running(running));
        }
        let last = status.last.into_iter().find(|l| l.capture == capture);
        Ok(Followed::Ended(last))
    }

    /// Stops the capture `capture` in the reservation `reservation`, unless it has ended already, and
    /// gives how it ended, as [`Followed::Ended`] does. Never stops another capture.
    ///
    /// # Errors
    /// The agent's refusal of the `stop` while the capture runs on, an unexpected answer, or a
    /// broken session.
    pub fn finish(&mut self, capture: &str, reservation: &str) -> Result<Option<Finished>, Error> {
        let refused = match self.stop(capture, Some(reservation)) {
            Ok(finished) => return Ok(Some(finished)),
            Err(e @ Error::Agent { .. }) => e,
            Err(e) => return Err(e),
        };
        match self.follow(capture)? {
            Followed::Running(_) => Err(refused),
            Followed::Ended(finished) => Ok(finished),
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
    /// deleted is fine, and so is one that another client still fetches: it is left to that one. `abort`
    /// ends the wait; the agent may delete the copy all the same.
    ///
    /// # Errors
    /// Any other `error` of the agent, an unexpected answer, [`Error::Aborted`], or a broken session.
    pub fn discard(&mut self, file: &str, abort: Option<&AtomicBool>) -> Result<(), Error> {
        match self.delete(file, abort) {
            Err(Error::Agent { msg, .. })
                if msg == proto::no_such_file(file) || msg.starts_with(&proto::in_use(file)) =>
            {
                Ok(())
            }
            result => result,
        }
    }
}
