// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Puts the machine back as the notes say it was (TOR-CAPAG-042): at the end of a sending, however
//! it came, and after a program that was killed.

use softes664_capture_agent::ends::OsError;

use crate::host::Host;
use crate::locks::RunFolder;
use crate::notes::{self, Note, Was};
use crate::port::has_our_qdisc;

/// What was not put back, for people. Nothing in it: everything is as it was.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Outcome {
    /// What failed. What it leaves changed stays noted, and the port marked, for another try.
    pub left: Vec<String>,
    /// The ports that are no longer there, with nothing to put back.
    pub gone: Vec<String>,
}

/// Puts back what is noted in `run`, whose lock the caller holds. No [`Clocks`](crate::clocks) may
/// run any more, as they restart a card after a cut. What fails does not keep the rest
/// from being put back; every note of such a port is kept, because another try has to switch the port
/// off and on again. A port whose notes do not end with [`Was::Rate`] was not changed yet: nothing of it
/// is touched. Without notes only marks that were left alone go.
///
/// # Errors
/// The notes cannot be read, and nothing was changed.
///
/// Implements: TOR-CAPAG-042
pub fn put_back(run: &RunFolder, host: &mut impl Host) -> Result<Outcome, OsError> {
    let path = run.notes();
    let noted = notes::read(&path)?;
    let mut outcome = Outcome::default();
    let mut kept: Vec<Note> = Vec::new();
    let mut ports: Vec<&str> = Vec::new();
    for port in noted.iter().map(|note| &*note.port) {
        if !ports.contains(&port) {
            ports.push(port);
        }
    }
    for port in ports {
        let of_port = || noted.iter().filter(|note| note.port == port);
        if host.index(port) == Ok(None) {
            outcome.gone.push(port.to_owned());
            continue;
        }
        let was: Vec<&Was> = of_port().map(|note| &note.was).collect();
        if !matches!(was.last(), Some(Was::Rate(_))) {
            continue;
        }
        let failed = put_back_port(port, &was, host);
        if !failed.is_empty() {
            kept.extend(of_port().cloned());
        }
        let named = failed.into_iter().map(|why| format!("port {port}: {why}"));
        outcome.left.extend(named);
    }
    // Last: a mark without a note is taken away by the next call, a port without its mark is free. When
    // the old notes stay, so do all marks, as another try changes these ports again.
    let rest = notes::replace(&path, &kept).and_then(|()| run.marked());
    match rest {
        Ok(marked) => {
            let is_kept = |port: &String| kept.iter().any(|note| note.port == *port);
            for port in marked.iter().filter(|port| !is_kept(port)) {
                let failed = run.unmark(port).err();
                outcome.left.extend(failed.map(|why| why.to_string()));
            }
        }
        Err(why) => outcome.left.push(why.to_string()),
    }
    Ok(outcome)
}

/// Puts `port` back, which was `was`, noted in the order of the changes; gives what failed.
fn put_back_port(port: &str, was: &[&Was], host: &mut impl Host) -> Vec<OsError> {
    let mut failed = Vec::new();
    let mut done = |answer: Result<(), OsError>| failed.extend(answer.err());
    done(host.set_on(port, false));
    for was in was.iter().rev() {
        match was {
            Was::Ethtool { part, words } => done(host.set_ethtool(port, *part, words)),
            Was::Qdiscs {} => done(match has_our_qdisc(port, host) {
                Ok(true) => host.remove_qdiscs(port),
                Ok(false) => Ok(()),
                Err(error) => Err(error),
            }),
            Was::On(_) | Was::Rate(_) => {}
        }
    }
    if was.contains(&&Was::On(true)) {
        done(host.set_on(port, true));
    }
    // Behind the restart, which loses it.
    for was in was {
        if let Was::Rate(rate) = was {
            done(host.set_clock_rate(port, *rate));
        }
    }
    failed
}

#[cfg(test)]
mod tests;
