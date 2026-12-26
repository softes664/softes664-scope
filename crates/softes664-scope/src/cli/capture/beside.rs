// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! `capture --pcap` and `--recording`: the files of each port, fetched beside the capture file.

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use super::ended::Ended;
use crate::remote::client::{self, Error, Session};
use crate::remote::proto::{Beside, CAPTURE_SUFFIX, FileInfo, Network, Outcome};

/// The files of a capture beside its own: the agent's name of each and where it goes beside `dest`.
/// They are those its outcome lists; when that is not known, the pcaps of the networks asked for and
/// those recordings of them that `stored` has, the files on the agent.
///
/// # Errors
/// A file whose name is not that of the capture and a network.
pub(super) fn places(
    e: &Ended,
    stored: &[FileInfo],
    dest: &Path,
) -> Result<Vec<(String, PathBuf)>, String> {
    let stem = e.file.strip_suffix(CAPTURE_SUFFIX).unwrap_or(e.file);
    let mut places = Vec::new();
    for (kind, what) in [(Beside::Pcap, "pcap"), (Beside::Recording, "recording")] {
        if !e.asked(kind) {
            continue;
        }
        let names = match e.outcome {
            Some(outcome) => listed(kind, outcome),
            None => sought(kind, e, stem, stored),
        };
        for name in names {
            let suffix = Network::ALL
                .into_iter()
                .flat_map(|net| kind.suffixes(net))
                .find(|suffix| name.strip_prefix(stem) == Some(suffix))
                .ok_or_else(|| {
                    format!("the agent named the {what} {name:?}, not one of {}", e.file)
                })?;
            places.push((name, client::beside_dest(dest, &suffix)));
        }
    }
    Ok(places)
}

/// The channels whose recording was asked for and is not among `places`, when the outcome of `e`, which
/// would say why, is not known.
pub(super) fn unfound(e: &Ended, places: &[(String, PathBuf)]) -> Vec<String> {
    let has = |net: Network| {
        let suffixes = Beside::Recording.suffixes(net);
        let ends = |name: &str| suffixes.iter().any(|s| name.ends_with(s.as_str()));
        places.iter().any(|(name, _)| ends(name))
    };
    let asked = e.beside.iter().filter(|_| e.outcome.is_none());
    asked
        .filter(|&&(kind, net)| kind == Beside::Recording && !has(net))
        .map(|(_, net)| format!("no recording of channel {net} is on the agent"))
        .collect()
}

/// The files of `kind` that `outcome` lists.
fn listed(kind: Beside, outcome: &Outcome) -> Vec<String> {
    let files = match kind {
        Beside::Pcap => outcome.totals().map(|t| &t.pcap),
        Beside::Recording => outcome.recorded().map(|r| &r.recording),
    };
    let files = files.into_iter().flatten();
    files.map(|f| f.name.clone()).collect()
}

/// The files of `kind` to look for when nobody knows how the capture `e` with the stem `stem` ended. A
/// recording is only sought under a name that is there: it may have either of two.
fn sought(kind: Beside, e: &Ended, stem: &str, stored: &[FileInfo]) -> Vec<String> {
    let nets = e.beside.iter().filter(|(k, _)| *k == kind);
    let names = nets.flat_map(|&(_, net)| kind.suffixes(net));
    names
        .map(|suffix| format!("{stem}{suffix}"))
        .filter(|name| kind == Beside::Pcap || stored.iter().any(|f| f.name == *name))
        .collect()
}

/// A file fetched: the agent's name, where it went, its size and sha256.
pub(super) struct Got {
    pub name: String,
    pub fetched: client::Fetched,
}

/// Fetches each file of `places`, verified by its sha256; gives those fetched and the names of
/// those that somebody took meanwhile.
///
/// # Errors
/// Any other failure of a fetch, [`Error::Aborted`] among them: the files not fetched yet stay
/// on the agent.
pub(super) fn fetch(
    s: &mut Session,
    places: Vec<(String, PathBuf)>,
    abort: &AtomicBool,
) -> Result<(Vec<Got>, Vec<String>), Error> {
    let mut got = Vec::new();
    let mut gone = Vec::new();
    for (name, to) in places {
        elog!("fetching {name}");
        match s.fetch(&name, &to, abort) {
            Ok(fetched) => got.push(Got { name, fetched }),
            Err(Error::Gone(_)) => gone.push(name),
            Err(e) => return Err(e),
        }
    }
    Ok((got, gone))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::remote::proto::{Recorded, Totals};

    const FILE: &str = "s-es.scope.pcapng";
    const PCAPS: &[(Beside, Network)] = &[(Beside::Pcap, Network::A), (Beside::Pcap, Network::B)];
    const RECORDINGS: &[(Beside, Network)] = &[
        (Beside::Recording, Network::A),
        (Beside::Recording, Network::B),
    ];

    fn infos(names: &[&str]) -> Vec<FileInfo> {
        let info = |name: &&str| FileInfo {
            name: (*name).into(),
            size: 1,
        };
        names.iter().map(info).collect()
    }

    fn done(pcaps: &[&str], recordings: &[&str]) -> Outcome {
        Outcome::Done(Totals {
            pcap: infos(pcaps),
            recorded: Some(Box::new(Recorded {
                recording: infos(recordings),
                ..Recorded::default()
            })),
            ..Totals::default()
        })
    }

    /// [`places`] beside `/o/out.scope.pcapng`, with `stored` on the agent.
    fn places_of(
        outcome: Option<&Outcome>,
        beside: &[(Beside, Network)],
        stored: &[&str],
    ) -> Result<Vec<(String, String)>, String> {
        let e = Ended {
            file: FILE,
            outcome,
            beside,
        };
        let places = places(&e, &infos(stored), Path::new("/o/out.scope.pcapng"))?;
        let shown = places
            .into_iter()
            .map(|(n, to)| (n, to.display().to_string()));
        Ok(shown.collect())
    }

    fn pair(name: &str, to: &str) -> (String, String) {
        (name.to_owned(), to.to_owned())
    }

    #[test]
    fn the_pcaps_are_named_after_the_capture() {
        let want = [
            pair("s-es-A.pcap", "/o/out-A.pcap"),
            pair("s-es-B.pcap", "/o/out-B.pcap"),
        ];
        assert_eq!(places_of(None, PCAPS, &[]).unwrap(), want);
        let one = done(&["s-es-B.pcap"], &[]);
        assert_eq!(places_of(Some(&one), PCAPS, &[]).unwrap(), want[1..]);
        for bad in ["t-es-A.pcap", "s-es-2-A.pcap"] {
            let err = places_of(Some(&done(&[bad], &[])), PCAPS, &[]).unwrap_err();
            assert!(err.contains(bad), "{err}");
        }
    }

    /// A recording keeps the end that says whether it is whole; when the outcome is not known, it is
    /// taken from the files on the agent.
    #[test]
    fn the_recordings_are_those_the_agent_has() {
        let names = ["s-es-A.pcapng", "s-es-B.pcapng.failed"];
        let want = [
            pair(names[0], "/o/out-A.pcapng"),
            pair(names[1], "/o/out-B.pcapng.failed"),
        ];
        let known = done(&["s-es-A.pcap"], &names);
        assert_eq!(places_of(Some(&known), RECORDINGS, &[]).unwrap(), want);
        let stored = [
            "s-es-2-A.pcapng",
            names[0],
            FILE,
            "s-es-A.pcap",
            names[1],
            "t-A.pcapng",
        ];
        assert_eq!(places_of(None, RECORDINGS, &stored).unwrap(), want);
        assert_eq!(places_of(None, RECORDINGS, &[]).unwrap(), []);
        assert_eq!(
            places_of(None, &RECORDINGS[1..], &stored).unwrap(),
            want[1..]
        );
        let e = Ended {
            file: FILE,
            outcome: None,
            beside: RECORDINGS,
        };
        let there = [(names[0].to_owned(), PathBuf::new())];
        let missing = ["no recording of channel B is on the agent"];
        assert_eq!(unfound(&e, &there), missing);
        let bad = done(&[], &["s-es-2-A.pcapng"]);
        assert!(places_of(Some(&bad), RECORDINGS, &[]).is_err());
    }
}
