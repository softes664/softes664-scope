// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The chips with the verdicts of the analyzer. No painting.

use std::time::Instant;

use egui::Color32;
use scope_core::judgement::{Dictionary, FORM, Kind, Reasons, Role, Verdict};
use scope_file::results::{Bound, Outcome, Results, Slot};

use super::capture::fmt_elapsed;
use super::palette as pal;
use super::timeline::Look;
use crate::verdict::{self, NEWER};

mod stages;

pub use stages::{NOT_INSTALLED, Stage, Stages};

/// How the chip of a result looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    /// Every check passed.
    Pass,
    /// A fault of the transmission.
    Fault,
    /// No verdict.
    NoVerdict,
    /// An input file with a defect.
    File,
    /// The run goes on.
    Running,
    /// There is no result of the open files.
    Dim,
}

impl Tone {
    /// (ground, text) of a chip; `None` for one without a ground.
    #[must_use]
    pub fn colours(self) -> (Option<Color32>, Color32) {
        let as_frame = |look: Look| {
            let (_, main, text) = look.colours();
            (Some(main), text)
        };
        match self {
            Self::Pass => (None, pal::VALUE_OK),
            Self::Fault => as_frame(Look::Red),
            Self::NoVerdict => as_frame(Look::Grey),
            Self::File => (Some(pal::ALERT_DARK), pal::ALERT_TEXT),
            Self::Running => (None, pal::TEXT),
            Self::Dim => (None, pal::TEXT_DIM),
        }
    }

    /// The tone of what a reason of `kind` says.
    #[must_use]
    pub fn of(kind: Kind) -> Self {
        match kind {
            Kind::Failure => Self::Fault,
            Kind::NotJudged => Self::NoVerdict,
            Kind::InputError => Self::File,
        }
    }
}

/// What a run without a result of the open files says.
const NO_RESULT: &str = "no result";

/// The chip of one result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chip {
    pub slot: Slot,
    pub text: String,
    /// What stands under the pointer.
    pub hint: String,
    pub tone: Tone,
    /// The result has reasons to list.
    pub reasons: bool,
    /// The run goes on since then.
    pub since: Option<Instant>,
}

impl Chip {
    /// Its text at `now`, with the time that the run took so far.
    #[must_use]
    pub fn text_at(&self, now: Instant) -> String {
        match self.since {
            Some(since) => format!("{} {}", self.text, fmt_elapsed(now - since)),
            None => self.text.clone(),
        }
    }
}

/// What the run of `slot` judged, in words.
#[must_use]
pub fn slot_name(slot: Slot) -> &'static str {
    match slot {
        Slot::A => "Network A",
        Slot::B => "Network B",
        Slot::Ab => "A and B compared",
    }
}

/// What is said where the times of the schedule in the result of `slot` cannot be right for the recording.
#[must_use]
pub fn no_schedule(slot: Slot) -> String {
    format!("{}: schedule cannot be shown", slot_name(slot))
}

/// A chip for each result of the open capture, each run of the analyzer that has given none, with the
/// words of its stage in `stages`, and each file that cannot be used, whose hint says why. There is none
/// for a result without a file, and the result of other files counts as such.
#[must_use]
pub fn chips(results: &Results, stages: &Stages) -> Vec<Chip> {
    let slots = results.slots().iter();
    slots
        .filter_map(|(slot, outcome)| {
            let file = results.file_name(*slot);
            let stage = stages.of(*slot);
            let outcome = outcome.as_ref().filter(|_| stage.is_none());
            let dim = |what: &str, hint: &str| (what.to_owned(), hint.to_owned(), Tone::Dim);
            let (what, mut hint, tone) = match outcome {
                _ if let Some(stage) = stage => match stage {
                    Stage::Waits => dim("waits", ""),
                    Stage::Running(_) => ("running".to_owned(), String::new(), Tone::Running),
                    Stage::NoResult(why) => dim("analyzer gave no result", why),
                },
                Some(Outcome::Shown(bound)) => verdict(bound, &file),
                outcome => dim(NO_RESULT, &not_shown(outcome?, &file)?),
            };
            if let Some(unsaved) = stages.unsaved(*slot).filter(|_| stage.is_none()) {
                hint = format!("{hint}\n{unsaved}");
            }
            Some(Chip {
                slot: *slot,
                text: format!("{}: {what}", slot_name(*slot)),
                hint,
                tone,
                reasons: matches!(outcome, Some(Outcome::Shown(b)) if has_reasons(b)),
                since: match stage {
                    Some(Stage::Running(since)) => Some(*since),
                    _ => None,
                },
            })
        })
        .collect()
}

fn has_reasons(bound: &Bound) -> bool {
    bound.reasons().is_some_and(|r| !r.list().is_empty())
}

/// Text, hint and tone for the result `bound` of the open files, from the file `file`.
fn verdict(bound: &Bound, file: &str) -> (String, String, Tone) {
    let judgement = &bound.judgement;
    let reasons = bound.reasons();
    let mut hint: Vec<String> = Vec::new();
    let tone = match &judgement.verdict {
        Verdict::Pass => Tone::Pass,
        Verdict::Fail => Tone::Fault,
        Verdict::Error(cause) => {
            let list = reasons.map_or_default(Reasons::list);
            let defect = reasons.zip(list.iter().find(|r| r.kind == Kind::InputError));
            let what = defect.map(|(reasons, reason)| {
                let code = reasons.code(reason);
                let known = Dictionary::embedded().code(code);
                known.map_or(code, |c| c.description.as_str()).to_owned()
            });
            let tone = match what {
                Some(_) => Tone::File,
                None => Tone::NoVerdict,
            };
            hint.extend(what);
            hint.push(format!("ERROR {cause}"));
            tone
        }
    };
    if reasons.is_none() {
        hint.push(format!(
            "{NEWER} (form {}); this viewer knows form {FORM}",
            judgement.form
        ));
    }
    hint.push(match &judgement.tool {
        Some(version) => format!("scope-analyze {version}, {file}"),
        None => file.to_owned(),
    });
    (verdict::text(bound), hint.join("\n"), tone)
}

/// Why the file `file` cannot be used; `None` for a result, of the open files or of others.
fn not_shown(outcome: &Outcome, file: &str) -> Option<String> {
    Some(match outcome {
        Outcome::Shown(_) | Outcome::OtherFiles { .. } => return None,
        Outcome::Cut => format!("{file} has no last line: it was not written to its end"),
        Outcome::Damaged(line) => format!("{file}: line {line} is not of the form"),
        Outcome::NotAResult => format!("{file} is no result file of the analyzer"),
        Outcome::Unreadable(why) => format!("{file}: {why}"),
        Outcome::AnotherRun(slot) => {
            let of = match slot {
                Slot::A => "of network A",
                Slot::B => "of network B",
                Slot::Ab => "of the comparison",
            };
            format!("{file} holds the result {of}")
        }
        Outcome::Newer(form) => {
            format!("{file}: form {form} does not tell this viewer which network was judged")
        }
    })
}

/// An input file of the analyzer, in words.
#[must_use]
pub fn role(role: Role) -> &'static str {
    match role {
        Role::Table => "the table",
        Role::Capture => "the recording",
        Role::CaptureA => "the recording of A",
        Role::CaptureB => "the recording of B",
    }
}

#[cfg(test)]
pub(crate) mod real;
#[cfg(test)]
pub(crate) mod states;
#[cfg(test)]
mod tests;
