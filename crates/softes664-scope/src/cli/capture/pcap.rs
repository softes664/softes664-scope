// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! `capture --pcap`: tcpdump's own pcap of each port, fetched beside the capture file, and whether
//! every port ended well.

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use crate::remote::client::{self, Error, Session};
use crate::remote::proto::{self, CAPTURE_SUFFIX, Network, Totals, pcap_suffix};

/// The pcaps of the capture `file`: the agent's name of each (those `totals` lists, else those of
/// the networks `nets`) and where it goes beside `dest`.
///
/// # Errors
/// A pcap whose name is not that of `file` and a network.
pub(super) fn places(
    file: &str,
    totals: Option<&Totals>,
    nets: &[Network],
    dest: &Path,
) -> Result<Vec<(String, PathBuf)>, String> {
    let names: Vec<String> = match totals {
        Some(t) => t.pcap.iter().map(|f| f.name.clone()).collect(),
        None => nets
            .iter()
            .map(|&net| proto::pcap_name(file, net))
            .collect(),
    };
    let stem = file.strip_suffix(CAPTURE_SUFFIX).unwrap_or(file);
    names
        .into_iter()
        .map(|name| {
            let suffix = name.strip_prefix(stem);
            let net = [Network::A, Network::B]
                .into_iter()
                .find(|&net| suffix == Some(pcap_suffix(net).as_str()))
                .ok_or_else(|| format!("the agent named the pcap {name:?}, not one of {file}"))?;
            Ok((name, client::pcap_dest(dest, net)))
        })
        .collect()
}

/// A pcap fetched: the agent's name, where it went, its size and sha256.
pub(super) struct Got {
    pub name: String,
    pub fetched: client::Fetched,
}

/// Fetches each pcap of `places`, verified by its sha256; gives those fetched and the names of
/// those that somebody took meanwhile.
///
/// # Errors
/// Any other failure of a fetch, [`Error::Aborted`] among them: the pcaps not fetched yet stay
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

/// Why the capture did not end well for `--pcap`, after every file was fetched: a port failed, the
/// drops of a port are unknown, how it ended is not known, or a pcap of `gone` was taken.
///
/// # Errors
/// What went wrong, in one line.
pub(super) fn verdict(totals: Option<&Totals>, gone: &[String]) -> Result<(), String> {
    let mut why = Vec::new();
    match totals {
        Some(t) => {
            why.extend(
                t.failed
                    .iter()
                    .map(|(port, r)| format!("port {port} failed: {r}")),
            );
            let unknown = t.drops.iter().filter(|(_, d)| d.is_none());
            why.extend(unknown.map(|(port, _)| format!("the drops of port {port} are unknown")));
        }
        None => why.push(
            "how the capture ended is not known (another capture of its End System ended since)"
                .to_owned(),
        ),
    }
    why.extend(
        gone.iter()
            .map(|name| Error::Gone(name.clone()).to_string()),
    );
    if why.is_empty() {
        Ok(())
    } else {
        Err(why.join("; "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::remote::proto::FileInfo;

    #[test]
    fn the_pcaps_are_named_after_the_capture() {
        let file = "s-es.scope.pcapng";
        let dest = Path::new("/o/out.scope.pcapng");
        let both = [Network::A, Network::B];
        let derived = places(file, None, &both, dest).unwrap();
        let want = [
            ("s-es-A.pcap".to_owned(), PathBuf::from("/o/out-A.pcap")),
            ("s-es-B.pcap".to_owned(), PathBuf::from("/o/out-B.pcap")),
        ];
        assert_eq!(derived, want);
        let totals = |name: &str| Totals {
            pcap: vec![FileInfo {
                name: name.into(),
                size: 1,
            }],
            ..Totals::default()
        };
        let listed = places(file, Some(&totals("s-es-B.pcap")), &both, dest).unwrap();
        assert_eq!(listed, want[1..]);
        for bad in ["t-es-A.pcap", "s-es-2-A.pcap"] {
            let err = places(file, Some(&totals(bad)), &both, dest).unwrap_err();
            assert!(err.contains(bad), "{err}");
        }
    }

    #[test]
    fn a_capture_ends_well_only_with_every_port() {
        let mut t = Totals {
            drops: [("a".to_owned(), Some(0)), ("b".to_owned(), Some(2))].into(),
            ..Totals::default()
        };
        assert_eq!(verdict(Some(&t), &[]), Ok(()));
        t.drops.insert("b".into(), None);
        t.failed
            .insert("a".into(), "tcpdump ended with exit status: 1".into());
        let why = verdict(Some(&t), &["x-A.pcap".into()]).unwrap_err();
        assert_eq!(
            why,
            "port a failed: tcpdump ended with exit status: 1; the drops of port b are unknown; \
             x-A.pcap: the file is no longer on the agent (another client fetched it)"
        );
        assert!(verdict(None, &[]).unwrap_err().contains("not known"));
    }
}
