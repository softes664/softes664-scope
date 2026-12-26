// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! How a capture ended: what is said of it before its files are fetched, and why `capture` then
//! ends with status 1.

use crate::remote::proto::{Beside, Network, Outcome, Recorded, Totals, fmt_drops};

/// A capture that has ended, for its fetch.
pub(super) struct Ended<'a> {
    pub file: &'a str,
    /// `None` when the agent no longer knows.
    pub outcome: Option<&'a Outcome>,
    /// The files asked for beside it.
    pub beside: &'a [(Beside, Network)],
}

impl Ended<'_> {
    /// Files of `kind` were asked for.
    pub fn asked(&self, kind: Beside) -> bool {
        self.beside.iter().any(|&(k, _)| k == kind)
    }

    /// What the capture file holds; `None` when that is not known or the file is not there.
    pub fn totals(&self) -> Option<&Totals> {
        self.outcome.and_then(Outcome::totals)
    }

    /// The error of the stop when the capture has no file for it; `None` also when it may have one.
    pub fn without_file(&self) -> Option<&str> {
        match self.outcome? {
            Outcome::Failed {
                error, kept: None, ..
            } => Some(error),
            _ => None,
        }
    }

    /// Says on stderr what the file holds, which ports failed, in the form in which the agent's errors
    /// `said` were printed while the capture ran and without those, and why the stop failed.
    pub fn say(&self, said: &[String]) {
        if let Some(totals) = self.totals() {
            let frames: u64 = totals.frames.values().sum();
            elog!(
                "stopped {}: {frames} frames, {} bytes, drops: {}",
                self.file,
                totals.size,
                fmt_drops(&totals.drops)
            );
            let failed = totals.failed.iter();
            let failed = failed.map(|(port, why)| format!("port {port}: {why}"));
            for failure in failed.filter(|f| !said.contains(f)) {
                elog!("agent: {failure}");
            }
        }
        if let Some(Outcome::Failed { error, .. }) = self.outcome {
            elog!("stopped: {error}");
        }
    }

    /// For the record of a run, a line each: the sha256 of the agent's configuration file and when
    /// each step of the capture was done. Empty without the recordings.
    pub fn record(&self) -> Vec<String> {
        self.recorded().map_or_else(Vec::new, record)
    }

    fn recorded(&self) -> Option<&Recorded> {
        self.outcome.and_then(Outcome::recorded)
    }

    /// Why the capture did not end well although every file was fetched. With files beside the
    /// capture file that is also a port that failed, one whose drops are unknown or that has no
    /// recording, and an end that is not known. Empty when it ended well.
    pub fn verdict(&self) -> Vec<String> {
        let mut why = Vec::new();
        if !self.beside.is_empty() {
            if self.outcome.is_none() {
                why.push(
                    "how the capture ended is not known (another capture of its End System ended \
                     since)"
                        .to_owned(),
                );
            }
            if let Some(t) = self.totals() {
                let failed = t.failed.iter();
                why.extend(failed.map(|(port, r)| format!("port {port} failed: {r}")));
                let unknown = t.drops.iter().filter(|(_, d)| d.is_none());
                why.extend(
                    unknown.map(|(port, _)| format!("the drops of port {port} are unknown")),
                );
            }
        }
        if self.asked(Beside::Recording) {
            let missing = self.recorded().map(|r| r.recording_missing.iter());
            let missing = missing.into_iter().flatten();
            why.extend(missing.map(|(port, r)| format!("port {port} has no recording: {r}")));
        }
        match self.outcome {
            Some(Outcome::Failed { kept: Some(_), .. }) => {
                why.push("not every card was put back (see above)".to_owned());
            }
            Some(Outcome::Failed { kept: None, .. }) => {
                why.push("the capture failed (see above)".to_owned());
            }
            Some(Outcome::Done(_)) | None => {}
        }
        why
    }
}

/// [`Ended::record`] of `recorded`.
fn record(recorded: &Recorded) -> Vec<String> {
    let steps = &recorded.steps;
    let port =
        |what: &str, (port, at): (&String, &String)| format!("port {port}: recorder {what} {at}");
    let mut lines = vec![
        format!("agent.toml sha256 {}", recorded.agent_toml_sha256),
        format!("cards set {}", steps.cards_set),
    ];
    lines.extend(steps.started.iter().map(|s| port("started", s)));
    lines.extend(steps.ended.iter().map(|s| port("ended", s)));
    lines.extend(
        steps
            .cards_back
            .iter()
            .map(|at| format!("cards put back {at}")),
    );
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::remote::proto::Steps;

    const PCAP: &[(Beside, Network)] = &[(Beside::Pcap, Network::A)];
    const RECORDING: &[(Beside, Network)] = &[(Beside::Recording, Network::A)];

    fn verdict(outcome: Option<&Outcome>, beside: &[(Beside, Network)]) -> Vec<String> {
        let file = "s-es.scope.pcapng";
        Ended {
            file,
            outcome,
            beside,
        }
        .verdict()
    }

    #[test]
    fn a_capture_ends_well_only_with_every_port() {
        let mut t = Totals {
            drops: [("a".to_owned(), Some(0)), ("b".to_owned(), Some(2))].into(),
            ..Totals::default()
        };
        assert_eq!(verdict(Some(&Outcome::Done(t.clone())), PCAP), [""; 0]);
        t.drops.insert("b".into(), None);
        t.failed
            .insert("a".into(), "the recorder stopped: no link".into());
        let why = [
            "port a failed: the recorder stopped: no link",
            "the drops of port b are unknown",
        ];
        for beside in [PCAP, RECORDING] {
            assert_eq!(verdict(Some(&Outcome::Done(t.clone())), beside), why);
            assert!(verdict(None, beside)[0].contains("not known"));
        }
        // asked for the capture file alone, it is what it is
        assert_eq!(verdict(Some(&Outcome::Done(t)), &[]), [""; 0]);
        assert_eq!(verdict(None, &[]), [""; 0]);
    }

    fn recorded() -> Recorded {
        let at = |s: &str| [("pa".to_owned(), s.to_owned())].into();
        Recorded {
            recording_missing: [("pa".to_owned(), "it was empty".to_owned())].into(),
            agent_toml_sha256: "ab".into(),
            steps: Steps {
                cards_set: "T1".into(),
                started: at("T2"),
                ended: at("T3"),
                cards_back: None,
            },
            ..Recorded::default()
        }
    }

    #[test]
    fn a_port_without_a_recording_and_a_failed_capture_are_named() {
        let failed = Outcome::Failed {
            error: "disk".into(),
            kept: None,
            recorded: Some(Box::new(recorded())),
        };
        let why = [
            "port pa has no recording: it was empty",
            "the capture failed (see above)",
        ];
        assert_eq!(verdict(Some(&failed), RECORDING), why);
    }

    /// A step that was not done has no line.
    #[test]
    fn the_record_of_a_run_has_a_line_per_step() {
        let mut lines = vec![
            "agent.toml sha256 ab",
            "cards set T1",
            "port pa: recorder started T2",
            "port pa: recorder ended T3",
        ];
        let mut r = recorded();
        assert_eq!(record(&r), lines);
        r.steps.cards_back = Some("T4".into());
        lines.push("cards put back T4");
        assert_eq!(record(&r), lines);
    }
}
