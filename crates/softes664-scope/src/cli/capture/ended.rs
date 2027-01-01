// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! How a capture ended: what is said of it before its files are fetched, and why `capture` then
//! does not end with status 0.

use scope_file::capture::Note;

use crate::remote::proto::{Finished, fmt_counts};

/// Says on stderr how a capture ended (`finished`: `None` when the agent no longer knows): that it reached
/// its maximum size, what was counted, or that a recorder may still run, which ports failed, in the form in
/// which the agent's errors were printed while the capture ran, and which cards were not put back. The
/// maximum size and the failures in `said` are not printed again; those that are go into it.
pub(super) fn say(finished: Option<&Finished>, said: &mut Vec<String>) {
    let Some(f) = finished else { return };
    let capture = &f.capture;
    if let Some(mb) = f.reached_max_mb {
        let full =
            format!("{capture} reached the size limit set for it, {mb} MB: the agent stopped it");
        if !said.contains(&full) {
            elog!("{full}");
            said.push(full);
        }
    }
    if f.waits.is_none() {
        let frames: Option<u64> = f.frames.values().copied().sum();
        elog!(
            "stopped {capture}: {} frames, {} bytes, drops: {}",
            frames.map_or("unknown".into(), |n| n.to_string()),
            f.size(),
            fmt_counts(&f.drops)
        );
    }
    for (port, why) in &f.failed {
        let failure = format!("port {port}: {why}");
        if !said.contains(&failure) {
            elog!("agent: {failure}");
            said.push(failure);
        }
    }
    if let Some(waits) = &f.waits {
        elog!("stopped: {capture} is not finished: {waits}");
    }
    if let Some(cards) = &f.cards {
        elog!("stopped: {capture} is finished and kept, but {cards}");
    }
}

/// Why a capture did not end well although all that there is was fetched: a port that failed, whose
/// drops are unknown or that has no recording, a card that was not put back, an end at a maximum size that
/// was not asked for (`own_max`: `--max-size` was given), an end that is not known (`None`). Empty when it
/// ended well, be it without a note.
pub(super) fn verdict(finished: Option<&Finished>, own_max: bool) -> Vec<String> {
    let Some(f) = finished else {
        let why =
            "how the capture ended is not known (another capture of its End System ended since)";
        return vec![why.to_owned()];
    };
    let failed = f.failed.iter();
    let mut why: Vec<String> = failed
        .map(|(port, r)| format!("port {port} failed: {r}"))
        .collect();
    let unknown = f.drops.iter().filter(|(_, d)| d.is_none());
    why.extend(unknown.map(|(port, _)| format!("the drops of port {port} are unknown")));
    let missing = f.without_recording();
    why.extend(missing.map(|(port, r)| format!("port {port} has no recording: {r}")));
    if f.cards.is_some() {
        why.push("not every card was put back (see above)".to_owned());
    }
    if let Some(mb) = f.reached_max_mb.filter(|_| !own_max) {
        why.push(format!(
            "the size limit set by the capture machine, {mb} MB, ended the capture (--max-size gives another)"
        ));
    }
    why
}

/// What `note` has for the record of a run, a line each: the sha256 of the agent's configuration file and
/// when each step of the capture was done.
pub(super) fn record(note: &Note) -> Vec<String> {
    let mut lines = vec![
        format!("agent.toml sha256 {}", note.agent_toml_sha256),
        format!("cards set {}", note.cards_set),
    ];
    let started = note.ports.iter().map(|p| (&p.port, "started", &p.started));
    let ended = note.ports.iter();
    let ended = ended.filter_map(|p| Some((&p.port, "ended", p.ended.as_ref()?)));
    let steps = started.chain(ended);
    lines.extend(steps.map(|(port, what, at)| format!("port {port}: recorder {what} {at}")));
    let back = note.cards_back.iter();
    lines.extend(back.map(|at| format!("cards put back {at}")));
    lines
}

#[cfg(test)]
mod tests {
    use scope_core::model::Net;
    use scope_file::capture::{FORMAT, Port};

    use super::*;
    use crate::remote::proto::NOTE;

    /// Only a missing note leaves the end a good one.
    #[test]
    fn a_capture_ends_well_only_with_every_port_and_card() {
        let good = Finished {
            drops: [("a".to_owned(), Some(0)), ("b".to_owned(), Some(2))].into(),
            missing: [(NOTE.to_owned(), "disk".to_owned())].into(),
            ..Finished::default()
        };
        assert_eq!(verdict(Some(&good), false), [""; 0]);
        let mut bad = good;
        bad.drops.insert("b".into(), None);
        let failed = "the recorder stopped: no link".to_owned();
        bad.failed.insert("a".into(), failed);
        bad.missing.insert("b".into(), "it was empty".into());
        bad.cards = Some("port a: not switched off again: no".into());
        let why = [
            "port a failed: the recorder stopped: no link",
            "the drops of port b are unknown",
            "port b has no recording: it was empty",
            "not every card was put back (see above)",
        ];
        assert_eq!(verdict(Some(&bad), false), why);
        assert!(verdict(None, false)[0].contains("not known"));
    }

    /// The end at the maximum size is a good one only for who asked for it; a card counts either way.
    #[test]
    fn the_maximum_size_of_the_machine_is_no_good_end() {
        let mut full = Finished {
            drops: [("a".to_owned(), Some(0))].into(),
            reached_max_mb: Some(2000),
            ..Finished::default()
        };
        let machine = "the size limit set by the capture machine, 2000 MB, ended the capture \
                       (--max-size gives another)";
        assert_eq!(verdict(Some(&full), true), [""; 0]);
        assert_eq!(verdict(Some(&full), false), [machine]);
        full.cards = Some("port a: not switched off again: no".into());
        let card = "not every card was put back (see above)";
        assert_eq!(verdict(Some(&full), true), [card]);
        assert_eq!(verdict(Some(&full), false), [card, machine]);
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
        let mut note = Note {
            format: FORMAT,
            agent: "0.3.0".into(),
            end_system: "es-1".into(),
            speed_mbps: 100,
            ports: vec![Port {
                network: Net::A,
                port: "pa".into(),
                started: "T2".into(),
                ended: Some("T3".into()),
                failed: None,
            }],
            clocks: None,
            cards_set: "T1".into(),
            cards_back: None,
            reached_max_mb: None,
            agent_toml_sha256: "ab".into(),
        };
        assert_eq!(record(&note), lines);
        note.cards_back = Some("T4".into());
        lines.push("cards put back T4");
        assert_eq!(record(&note), lines);
    }
}
