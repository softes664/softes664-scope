// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! [`Order`], the order of a capture and the two commands of the user's own, for the dialog and for
//! `capture`: the first command runs to its end, then the capture is made, then the second command runs.

use std::time::Duration;

/// Without a connection, how long after the last answer of the agent the capture has surely ended: its
/// minute, 20 s in which a dead connection may still bring a command there, 35 s for the longest stop.
pub const AWAY: Duration = Duration::from_secs(120);

/// One of the two commands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Which {
    Before,
    After,
}

impl Which {
    /// `before` or `after`, for a message.
    pub fn word(self) -> &'static str {
        match self {
            Self::Before => "before",
            Self::After => "after",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Stage {
    /// There is none, it has ended, or it is not to run any more.
    #[default]
    Done,
    ToRun,
    Runs,
}

/// How far the commands and their capture are.
#[derive(Debug, Default)]
pub struct Order {
    before: Stage,
    after: Stage,
    /// The first command was started: something may be switched on.
    began: bool,
    /// The agent is asked for the capture: from then on only its end counts.
    asked: bool,
    /// The capture has ended, or none is to be made.
    over: bool,
}

impl Order {
    /// Before a capture with these commands.
    pub fn new(before: bool, after: bool) -> Self {
        let stage = |is_there| if is_there { Stage::ToRun } else { Stage::Done };
        Self {
            before: stage(before),
            after: stage(after),
            ..Self::default()
        }
    }

    /// The command that is to be started now. It counts as running from here on, until [`Order::ended`].
    pub fn take_next(&mut self) -> Option<Which> {
        if self.before == Stage::ToRun {
            (self.before, self.began) = (Stage::Runs, true);
            Some(Which::Before)
        } else if self.over && self.before == Stage::Done && self.after == Stage::ToRun {
            self.after = Stage::Runs;
            Some(Which::After)
        } else {
            None
        }
    }

    /// The command has ended, or could not be started. No capture is made after a first one that is not `good`.
    pub fn ended(&mut self, which: Which, good: bool) {
        match which {
            Which::Before => {
                self.before = Stage::Done;
                self.over |= !good;
            }
            Which::After => self.after = Stage::Done,
        }
    }

    /// Whether the agent can be asked for the capture now; `None` as long as the first command runs. After a
    /// `true` [`Order::cancel`] comes too late.
    pub fn may_start(&mut self) -> Option<bool> {
        if !self.over && self.before != Stage::Done {
            return None;
        }
        self.asked |= !self.over;
        Some(!self.over)
    }

    /// The user wants no capture any more.
    pub fn cancel(&mut self) {
        if !self.asked {
            self.no_capture();
        }
    }

    /// There is no capture: the agent refused it, or was never asked. The second command runs only when the
    /// first one has: else nothing was switched on.
    pub fn no_capture(&mut self) {
        if !self.began {
            (self.before, self.after) = (Stage::Done, Stage::Done);
        }
        self.over = true;
    }

    /// The capture has ended: no recorder needs the link any more.
    pub fn capture_over(&mut self) {
        self.over = true;
    }

    /// No command is started any more.
    #[cfg(feature = "gui")]
    pub fn quit(&mut self) {
        for stage in [&mut self.before, &mut self.after] {
            if *stage == Stage::ToRun {
                *stage = Stage::Done;
            }
        }
        self.over = true;
    }

    /// A command is still to run or to end.
    pub fn at_work(&self) -> bool {
        self.before != Stage::Done || self.after != Stage::Done
    }

    /// The command that runs, or is to run now.
    #[cfg(feature = "gui")]
    pub fn current(&self) -> Option<Which> {
        if self.before != Stage::Done {
            Some(Which::Before)
        } else if self.over && self.after != Stage::Done {
            Some(Which::After)
        } else {
            None
        }
    }

    pub fn is_over(&self) -> bool {
        self.over
    }

    pub fn is_asked(&self) -> bool {
        self.asked
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_command_capture_second_command() {
        let mut o = Order::new(true, true);
        assert_eq!(o.may_start(), None);
        assert_eq!(o.take_next(), Some(Which::Before));
        assert_eq!((o.may_start(), o.take_next()), (None, None));
        o.ended(Which::Before, true);
        assert_eq!((o.take_next(), o.may_start()), (None, Some(true)));
        o.cancel();
        assert_eq!(o.take_next(), None, "the capture runs");
        o.capture_over();
        assert_eq!(o.take_next(), Some(Which::After));
        o.ended(Which::After, true);
        assert!(!o.at_work());
    }

    /// The second command waits for the end of a first one that is cancelled.
    #[test]
    fn without_a_capture_the_second_command_runs_only_behind_the_first() {
        for (before, runs) in [(true, Some(Which::After)), (false, None)] {
            let mut failed = Order::new(before, true);
            let mut cancelled = Order::new(before, true);
            let mut refused = Order::new(before, true);
            for o in [&mut failed, &mut cancelled, &mut refused] {
                assert_eq!(o.take_next().is_some(), before);
            }
            cancelled.cancel();
            assert_eq!(cancelled.may_start(), Some(false));
            assert_eq!(cancelled.take_next(), None);
            cancelled.ended(Which::Before, true);
            failed.ended(Which::Before, false);
            assert_eq!(failed.may_start(), Some(false));
            failed.no_capture();
            refused.ended(Which::Before, true);
            assert_eq!(refused.may_start(), Some(true));
            refused.no_capture();
            for o in [&mut failed, &mut cancelled, &mut refused] {
                assert_eq!(o.take_next(), runs);
            }
        }
        let mut never_begun = Order::new(true, true);
        never_begun.cancel();
        assert!(!never_begun.at_work());
    }
}
