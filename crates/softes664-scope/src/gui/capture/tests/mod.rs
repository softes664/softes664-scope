// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::RecvTimeoutError;
use std::time::Instant;

use super::machine::{Asked, Channel, EndSystem, Line, Refused, Tone};
use super::own::{Found, Own, Taken};
use super::steady::Steady;
use super::*;
use crate::agent::test_bins;
use crate::remote::address::Address;
use crate::remote::client::{self, CaptureTable, Place};
use crate::remote::proto::{
    self, Event, FileInfo, Finished, Network, PortInfo, RefusedPort, Running, Start,
};
use crate::test_data::table_of;

mod chooser;
mod commands;
mod count;
mod dialog;
mod live;
mod machine;
mod max_size;
mod own;
mod refused;
mod stalled;
pub(in crate::gui) mod states;
mod words;
mod worker;

fn data(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/data")
        .join(name)
}

const ADDRESS: &str = "unix:///run/agent.sock";
const CAPTURE: &str = "20261211T101500Z-es-1";
/// Its recording of channel A.
const RECORDING: &str = "20261211T101500Z-es-1-A.pcapng";

fn port(name: &str, end_system: &str, net: Network, link: bool) -> PortInfo {
    PortInfo {
        name: name.into(),
        end_system: end_system.into(),
        network: net,
        link,
    }
}

/// `es-1` with channels B and A in the order of the file, between them `es-2` with channel A.
fn ports() -> Vec<PortInfo> {
    vec![
        port("eth2", "es-1", Network::B, true),
        port("eth3", "es-2", Network::A, true),
        port("eth1", "es-1", Network::A, true),
    ]
}

/// A dialog that connects to [`ADDRESS`].
fn connecting() -> Machine {
    let mut m = Machine::new(Ok(PathBuf::from("/out")));
    m.address = ADDRESS.into();
    m.connect().unwrap();
    m
}

/// The agent has answered: its lists, and what became of the own capture.
fn answer(m: &mut Machine, found: Found) {
    m.on(Report::Connected {
        ports: ports(),
        taken: Vec::new(),
        max_capture_mb: 2000,
        found,
    });
}

/// No own capture was found.
fn nothing() -> Found {
    Found::Nothing(Vec::new())
}

/// Where the files of the captures without a session go.
fn place() -> Place {
    Place::under("/out".into())
}

/// The own capture `running` was found, in the reservation `r-1`.
fn found(running: Running) -> Found {
    found_at(running, Steady::now())
}

/// [`found`] by a command sent at `heard`.
fn found_at(running: Running, heard: Steady) -> Found {
    let id = "r-1".into();
    Found::Running {
        id,
        running: Box::new(running),
        heard,
        stopping: false,
        place: place(),
    }
}

/// The End System `end_system` in use by alice@laptop.
fn taken_by_alice(end_system: &str) -> Taken {
    Taken {
        end_system: end_system.into(),
        by: Some(("alice@laptop".into(), "board test".into())),
    }
}

fn connected() -> Machine {
    let mut m = connecting();
    answer(&mut m, nothing());
    m
}

fn good_table(mbps: u32) -> Box<CaptureTable> {
    Box::new(CaptureTable::decode(table_of(mbps)).unwrap())
}

/// `es-1` with both channels and a table: ready to start.
fn ready() -> Machine {
    let mut m = connected();
    m.choose_end_system("es-1");
    choose_table(&mut m, "new.bin", Ok(good_table(100)));
    m
}

thread_local! {
    /// The folder of the tables that a test chooses, for as long as its thread runs.
    static TABLES: tempfile::TempDir = tempfile::tempdir().unwrap();
}

/// Chooses the table file `name`, whose reading gave `read`; a good one is there for the Start, too.
fn choose_table(m: &mut Machine, name: &str, read: Result<Box<CaptureTable>, Vec<Line>>) {
    let path = TABLES.with(|dir| dir.path().join(name));
    if let Ok(table) = &read {
        fs::write(&path, table.bytes()).unwrap();
    }
    m.set_table(ChosenTable { path, read });
}

/// The capture [`CAPTURE`] of `es-1` after `elapsed_ms`, with `frames` on each of its ports.
fn running(elapsed_ms: u64, frames: u64, errors: &[&str]) -> Running {
    Running {
        capture: CAPTURE.into(),
        end_system: "es-1".into(),
        ports: vec!["eth1".into(), "eth2".into()],
        elapsed_ms,
        frames: ["eth1", "eth2"]
            .map(|p| (p.to_owned(), Some(frames)))
            .into(),
        size: frames * 100,
        max_mb: 2000,
        errors: errors.iter().map(|e| (*e).to_owned()).collect(),
    }
}

/// A capture that ended with `frames` of `eth1`, and the ports that failed, each with its cause; their
/// drops are not known.
fn finished(frames: u64, failed: &[(&str, &str)]) -> Box<Finished> {
    let why = |&(p, why): &(&str, &str)| (p.to_owned(), why.to_owned());
    Box::new(Finished {
        frames: [("eth1".to_owned(), Some(frames))].into(),
        drops: failed
            .iter()
            .map(|(p, _)| ((*p).to_owned(), None))
            .collect(),
        failed: failed.iter().map(why).collect(),
        ..Finished::default()
    })
}

/// [`finished`] whose ports `at_stop` failed only at the stop.
fn failed_at_stop(frames: u64, failed: &[(&str, &str)], at_stop: &[&str]) -> Box<Finished> {
    Box::new(Finished {
        failed_at_stop: at_stop.iter().map(|&p| p.to_owned()).collect(),
        ..*finished(frames, failed)
    })
}

/// The own capture that a former run of the viewer started, taken up.
fn resumed() -> Machine {
    let mut m = connecting();
    answer(&mut m, found(running(65_000, 500, &[])));
    m
}

/// What a [`Job::Start`] asks for.
fn start_job(m: &mut Machine) -> Asked {
    match m.start() {
        Some(Job::Start(asked)) => *asked,
        job => panic!("{job:?}"),
    }
}

/// Why the recorder refused a port, in its own words.
const CLOCK_DENIED: &str = "start read failed: open of the clock of the card \"/dev/ptp1\": \
                            Permission denied (os error 13)";

/// The agent refused the start because its recorder refused `port`: `cause`.
fn recorder_refused(port: &str, cause: &str) -> Report {
    let why = format!("port {port}: the recorder refused: {cause}");
    port_refused(port, false, why)
}

/// The agent refused the start because `port` is not on the machine.
fn port_gone(port: &str) -> Report {
    let why = format!("port {port} is not present on the host");
    port_refused(port, true, why)
}

fn port_refused(port: &str, gone: bool, why: String) -> Report {
    let port = port.to_owned();
    Report::PortRefused(Refused {
        port: RefusedPort { port, gone },
        why,
        cards: Vec::new(),
    })
}

/// The agent has reserved `es-1` as `id`.
fn reserved(id: &str) -> Report {
    reserved_at(id, Steady::now())
}

/// [`reserved`] by a command sent at `heard`.
fn reserved_at(id: &str, heard: Steady) -> Report {
    let own = Own {
        id: id.into(),
        end_system: "es-1".into(),
        capture: None,
    };
    let place = place();
    Report::Reserved { own, heard, place }
}

/// How an agent refuses a `reserve` with a field that it does not know, as one of an older version
/// does `resumable`.
fn refusal_of_an_older_agent() -> Event {
    let reserve = r#"{"cmd":"reserve","end_systems":["es-1"],"who":"w","why":"y","newer":true}"#;
    proto::parse_command(reserve).expect_err("an unknown field")
}

/// One line of an error.
fn error(text: &str) -> Vec<Line> {
    vec![Line::error(text)]
}

/// The texts of `lines`.
fn texts_of(lines: &[Line]) -> Vec<&str> {
    lines.iter().map(|l| l.text.as_str()).collect()
}

/// What stands under the address now, a time that counts written as `0:ss`.
fn told(m: &Machine) -> Vec<String> {
    let lines = m.lines(Steady::now()).into_iter();
    lines
        .map(|l| match l.text.split_once(" in 0:") {
            Some((before, after)) if l.tone == Tone::Strong => {
                let (seconds, rest) = after.split_at(2);
                assert!((1..60).contains(&seconds.parse().unwrap()), "{}", l.text);
                format!("{before} in 0:ss{rest}")
            }
            _ => l.text,
        })
        .collect()
}

/// The agent has started the capture [`CAPTURE`] in the reservation `r-1`.
fn begun(m: &mut Machine) {
    m.on(reserved("r-1"));
    m.on(Report::Started {
        capture: CAPTURE.into(),
    });
}
