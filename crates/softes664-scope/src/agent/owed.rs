// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! What a capture that has ended still owes because a recorder of it may still run: its cards are
//! not put back and its files not touched, since a card that is set may restart its clock under
//! that recorder. The agent looks before every command and at its own end and makes up for it.

use super::Agent;
use super::capture::{Left, now_ns};
use super::speed::Changed;
use crate::remote::proto::{self, Finished, NOTE, utc_time};

/// A capture with something left to do.
pub(super) struct Owed {
    /// Its result as far as it is known; one that never started has only its End System.
    pub finished: Finished,
    pub left: Left,
    pub cards: Changed,
}

impl Agent {
    /// Does what is left to do for a capture that has ended and gives its result; keeps it for later while
    /// a recorder of it may still run, as the result says then.
    pub(super) fn settle_or_owe(&mut self, mut owed: Owed) -> Finished {
        if owed.left.is_over() {
            return owed.settle();
        }
        let ports: Vec<&str> = owed.cards.ports().collect();
        let waits = format!(
            "the recorder of port {} may still run: until it has ended, the cards of the capture are \
             not put back ({}) and its files stay as they are",
            owed.left.ports(),
            ports.join(", ")
        );
        elog!("agent: {waits}");
        owed.finished.waits = Some(waits);
        let finished = owed.finished.clone();
        self.owed.push(owed);
        finished
    }

    /// Makes up for what is owed where every recorder has ended by now; the entry of the capture in
    /// `last` gets the rest of its result.
    pub(super) fn make_up(&mut self) {
        let owed = std::mem::take(&mut self.owed);
        let (over, still): (Vec<Owed>, Vec<Owed>) =
            owed.into_iter().partition(|o| o.left.is_over());
        self.owed = still;
        for owed in over {
            let ports = owed.left.ports();
            elog!("agent: the recorder of port {ports} has ended by now");
            self.captures.made_up(owed.settle());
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
}

impl Owed {
    /// Does what is left to do, every recorder being gone: the files are named, or removed when the
    /// capture never started, then the cards put back and the note written. Gives the result.
    fn settle(self) -> Finished {
        let Self {
            mut finished,
            left,
            cards,
        } = self;
        finished.waits = None;
        let note = left.settle(&mut finished);
        // Only now: the clocks were read for the last time, and a card that is set may reset its clock.
        finished.cards = cards.put_back().err();
        let back = finished.cards.is_none().then(|| utc_time(now_ns()));
        if let Some(Err(why)) = note.map(|note| note.write(back)) {
            finished.missing.insert(NOTE.into(), why);
        }
        finished
    }

    /// As `status` shows it.
    pub(super) fn told(&self) -> proto::Owed {
        proto::Owed {
            end_system: self.finished.end_system.clone(),
            why: format!(
                "its cards are not put back yet, as the recorder of port {} may still run",
                self.left.ports()
            ),
        }
    }
}

/// Refuses a start or a reservation of `end_system` as long as a capture of it is among the `owed`. No method of
/// [`Agent`]: its reservations are borrowed meanwhile.
pub(super) fn not_owed(owed: &[Owed], end_system: &str) -> Result<(), String> {
    let owed = owed.iter().find(|o| o.finished.end_system == end_system);
    owed.map_or(Ok(()), |o| {
        let why = o.told().why;
        Err(format!("{end_system}: {why}; try again when it has ended"))
    })
}
