// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! What a capture that has ended still owes because a recorder of it may still run: its cards are
//! not put back and its files not touched, since a card that is set may restart its clock under
//! that recorder. The agent looks before every command and at its own end and makes up for it.

use super::Agent;
use super::capture::Left;
use super::speed::Changed;
use crate::remote::proto;

/// Said of what is refused meanwhile.
const AGAIN: &str = "try again when it has ended";

/// A capture with something left to do.
pub(super) struct Owed {
    pub end_system: String,
    /// Its file; `None` for one that never started.
    pub file: Option<String>,
    /// Why its end failed.
    pub why: String,
    pub left: Left,
    pub cards: Changed,
}

impl Agent {
    /// Keeps `owed` for later; gives the message of the end that failed.
    pub(super) fn owe(&mut self, owed: Owed) -> String {
        let ports: Vec<&str> = owed.cards.ports().collect();
        let mut said = format!(
            "{}; the recorder of port {} may still run: until it has ended, the cards of the \
             capture are not put back ({}) and its files stay as they are",
            owed.why,
            owed.left.ports(),
            ports.join(", ")
        );
        if let Some(names) = owed.left.names() {
            said = format!("{said}; then they are kept as {names}");
        }
        elog!("agent: {said}");
        self.owed.push(owed);
        said
    }

    /// Makes up for what is owed where every recorder has ended by now. What became of a capture is
    /// said on stderr and by its entry in `last`.
    pub(super) fn make_up(&mut self) {
        let owed = std::mem::take(&mut self.owed);
        let (over, still): (Vec<Owed>, Vec<Owed>) =
            owed.into_iter().partition(|o| o.left.is_over());
        self.owed = still;
        for owed in over {
            let mut said = format!(
                "the recorder of port {} has ended by now: ",
                owed.left.ports()
            );
            let (files, recorded) = owed.left.settle();
            said.push_str(&files);
            let cards = owed.cards.put_back();
            if let Err(cards) = &cards {
                said = format!("{said}; {cards}");
            }
            elog!("agent: {said}");
            if let Some(file) = &owed.file {
                let error = format!("{}; {said}", owed.why);
                let back = cards.is_ok();
                self.captures
                    .made_up(&owed.end_system, file, error, recorded, back);
            }
        }
    }

    /// The same at the end of the agent; cards under a recorder that may still run stay as they are.
    pub(super) fn leave_owed(&mut self) {
        self.make_up();
        for Owed { left, cards, .. } in std::mem::take(&mut self.owed) {
            let ports: Vec<&str> = cards.ports().collect();
            elog!(
                "agent: port {}: the recorder may still run; not put back: the cards of {}",
                left.ports(),
                ports.join(", ")
            );
            cards.leave();
        }
    }

    /// Refuses a start on `port` as long as its card is still to be put back.
    pub(super) fn port_not_owed(&self, port: &str) -> Result<(), String> {
        let mut owed = self.owed.iter();
        let owed = owed.find(|o| o.cards.ports().any(|p| p == port));
        owed.map_or(Ok(()), |o| {
            Err(format!(
                "port {port}: its card is {}; {AGAIN}",
                o.waits_for()
            ))
        })
    }
}

impl Owed {
    /// Why its cards are as they are, after "is" or "are".
    fn waits_for(&self) -> String {
        format!(
            "not put back yet, as the recorder of port {} may still run",
            self.left.ports()
        )
    }

    /// As `status` shows it.
    pub(super) fn told(&self) -> proto::Owed {
        proto::Owed {
            end_system: self.end_system.clone(),
            why: format!("its cards are {}", self.waits_for()),
        }
    }
}

/// Refuses a reservation of `end_system` as long as a capture of it is among the `owed`. No method of
/// [`Agent`]: its reservations are borrowed meanwhile.
pub(super) fn not_owed(owed: &[Owed], end_system: &str) -> Result<(), String> {
    let owed = owed.iter().find(|o| o.end_system == end_system);
    owed.map_or(Ok(()), |o| {
        Err(format!("{end_system}: {}; {AGAIN}", o.told().why))
    })
}
