// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The states of the dialog that `tools/render-dialog.sh` draws: each a real [`Machine`] with the
//! events that lead to it.

use super::*;
use crate::gui::capture::form::List;
use crate::gui::capture::words;
use crate::remote::proto::{self, CardFault, CardLeft};

/// The states, by the name the script takes.
pub const STATES: [&str; 48] = [
    "not-connected",
    "bad-address",
    "connecting",
    "connected",
    "one-channel",
    "es-list",
    "more-options",
    "no-link",
    "in-use",
    "in-use-long",
    "captured",
    "running",
    "taken-up",
    "stopping",
    "stop-refused",
    "fetching",
    "card-left",
    "stopped-early",
    "failed-at-stop",
    "port-and-card",
    "error-connect",
    "error-table",
    "error-start",
    "error-recorder",
    "error-recorder-only",
    "error-gone",
    "start-refused",
    "other-version",
    "goes-on",
    "goes-on-over",
    "connection-lost",
    "connect-again",
    "start-lost",
    "stop-lost",
    "ended-away",
    "file-gone",
    "may-be-recorded",
    "long-names",
    "tables-open",
    "tables-typed",
    "tables-none",
    "tables-exact",
    "table-here",
    "table-machine",
    "table-long-here",
    "table-long-machine",
    "table-folder",
    "table-folder-long",
];

/// A path of the capture machine for a table in the pictures.
fn at(name: &str) -> String {
    format!("/srv/scope/tables/{name}")
}

/// 100 tables in five folders. `tx_100` stands in the name of four and in the folder of one, which
/// is listed before most of them; three names are there twice.
pub fn many_tables() -> Vec<TableInfo> {
    let kinds = [
        "idle", "burst", "jitter", "restart", "two_nets", "long", "short", "mixed",
    ];
    let name = |rate: &str, kind: &str| format!("{rate}_{kind}.table.bin");
    let mut paths = vec![
        "/srv/builds/nightly/tx_100_idle.table.bin".into(),
        "/srv/builds/tx_100_review/replay.table.bin".into(),
        "/srv/builds/release/es_1_idle.table.bin".into(),
        "/srv/builds/nightly/rx_250_long.table.bin".into(),
    ];
    for rate in ["tx_10", "tx_100", "tx_250", "rx_10", "rx_100", "rx_250"] {
        paths.extend(kinds.iter().enumerate().map(|(i, kind)| {
            let few = rate == "tx_100" && i >= 3;
            at(&name(if few { "tx_500" } else { rate }, kind))
        }));
    }
    for rate in ["es_1", "es_2", "es_3", "es_4", "loop", "echo"] {
        paths.extend(kinds.map(|kind| format!("/srv/builds/weekly/{}", name(rate, kind))));
    }
    paths.iter().map(|p| table_info(p, 0)).collect()
}

/// Connected to a capture machine with [`many_tables`], the End System chosen and no table yet,
/// the list of the tables open.
fn tables_open(d: &mut Dialog) {
    connect(&mut d.m, None);
    d.m.tables = many_tables();
    d.m.choose_end_system("es-1");
    d.unfolded.turn(Some(List::Tables));
}

/// Connected to an agent with three End Systems, or with one of a long name.
fn connect(m: &mut Machine, long: Option<&str>) {
    m.connect().expect("an address");
    let first = long.unwrap_or("es-1");
    m.on(Report::Connected {
        ports: vec![
            port("eth1", first, Network::A, true),
            port("eth2", first, Network::B, true),
            port("eth3", "es-2", Network::A, true),
            port("eth4", "es-3", Network::A, true),
            port("eth5", "es-3", Network::B, true),
        ],
        tables: vec![
            table_info(&at("es-1.table.bin"), 9),
            table_info(&at("es-2.table.bin"), 5),
        ],
        taken: Vec::new(),
        found: nothing(),
    });
}

/// Connected, with `name` and its table chosen.
fn chosen(m: &mut Machine, name: &str) {
    connect(m, None);
    m.choose_end_system(name);
    let path = at(&format!("{name}.table.bin"));
    choose_table(m, &path, Ok(good_table(100)));
}

/// A capture of `es-1` that this dialog started, 65 s old.
fn started(m: &mut Machine) {
    chosen(m, "es-1");
    m.start().expect("ready to start");
    begun(m);
    m.on(Report::Status(running(65_000, 1152, &[])));
}

/// The name of a table that is too long for its field.
pub const LONG: &str = "flight-control-computer-left-channel-001-integration.table.bin";

/// The table `name` of this computer, written to `temp`.
pub fn table_here(temp: &Path, name: &str) -> ChosenTable {
    let path = temp.join(name);
    fs::write(&path, table_of(100)).unwrap();
    ChosenTable::here(&path)
}

/// Connected to a capture machine with [`many_tables`] and the tables `more` before them, the first
/// of all chosen.
fn first_of(m: &mut Machine, more: &[String]) {
    connect(m, None);
    m.tables = more.iter().map(|p| table_info(p, 0)).collect();
    m.tables.extend(many_tables());
    m.choose_end_system("es-1");
    let path = m.tables[0].path.clone();
    choose_table(m, &path, Ok(good_table(100)));
}

/// The state `name` is about the closed field of the table, to which one scrolls in a low window.
pub fn scrolled(name: &str) -> bool {
    name.starts_with("table-")
}

/// The state `name` of the closed field of the table; a table of this computer goes to `temp`.
fn closed_field(m: &mut Machine, name: &str, temp: &Path) {
    let mut here = |name| {
        chosen(m, "es-1");
        m.set_table(table_here(temp, name));
    };
    match name {
        "table-here" => here("es-1.table.bin"),
        "table-long-here" => here(LONG),
        "table-machine" => chosen(m, "es-1"),
        "table-long-machine" => first_of(m, &[at(LONG)]),
        "table-folder" => first_of(m, &[]),
        "table-folder-long" => {
            let folders = ["integration-2026-12", "integration-2026-11"];
            first_of(m, &folders.map(|f| at(&format!("{f}/{LONG}"))));
        }
        _ => panic!("{name:?} is none of the states {STATES:?}"),
    }
}

/// The agent's message of a stop that finished [`FILE`] and could put back neither card.
fn no_card_back() -> String {
    let cards = ["eth1", "eth2"].map(|port| CardLeft {
        port: port.into(),
        fault: CardFault::Restore,
        error: std::io::Error::from_raw_os_error(libc::EIO).to_string(),
    });
    proto::kept_but(FILE, &proto::cards_left(&cards))
}

/// Where [`FILE`] goes in `temp`, with a part of it there already.
fn half_copied(temp: &Path) -> PathBuf {
    let dest = temp.join(FILE);
    let part = fs::File::create(client::part_path(&dest)).unwrap();
    part.set_len(12_300_000).unwrap();
    dest
}

/// The state `name` of a capture that runs or was stopped; the file it shows the progress of goes
/// to `temp`.
fn capturing(m: &mut Machine, name: &str, temp: &Path) {
    match name {
        "running" => started(m),
        "taken-up" => {
            m.connect().expect("an address");
            answer(m, found(running(4_000_000, 70_912, &[])));
        }
        "stopping" => {
            started(m);
            m.stop().expect("it runs");
        }
        "stop-refused" => {
            capturing(m, "taken-up", temp);
            m.stop().expect("it runs");
            let msg = "es-1 is reserved by alice@laptop: board test";
            m.on(Report::StopRefused(words::not_stopped(msg)));
        }
        "fetching" => {
            started(m);
            m.stop().expect("it runs");
            let dest = half_copied(temp);
            let size = 45_600_000;
            m.on(Report::Fetching { size, dest });
        }
        "card-left" => {
            started(m);
            m.stop().expect("it runs");
            let card = words::card_left(FILE, &no_card_back());
            // a capture that opens, as the viewer does so with it
            let path = data("sabre_tx100.scope.pcapng");
            m.on(Report::Fetched { path, card });
        }
        "stopped-early" => {
            started(m);
            m.stop().expect("it runs");
            let cause = "the clock of the card moved by 1843207 ns against the host in \
                         250113846 ns";
            m.on(Report::Stopped(totals(70_912, &[("eth1", cause)])));
            let path = data("sabre_tx100.scope.pcapng");
            let card = Vec::new();
            m.on(Report::Fetched { path, card });
        }
        "failed-at-stop" | "port-and-card" => {
            started(m);
            m.stop().expect("it runs");
            let cause = "the recorder stopped: the carrier is absent at the end read";
            m.on(Report::Stopped(totals_at_stop(
                70_912,
                &[("eth1", cause)],
                &["eth1"],
            )));
            let card = if name == "port-and-card" {
                words::card_left(FILE, &no_card_back())
            } else {
                Vec::new()
            };
            let path = data("sabre_tx100.scope.pcapng");
            m.on(Report::Fetched { path, card });
        }
        _ => panic!("{name:?} is none of the states {STATES:?}"),
    }
}

/// `es-1` in use by `who` because of `why`.
fn in_use(who: &str, why: &str) -> Vec<Taken> {
    vec![Taken {
        end_system: "es-1".into(),
        by: Some((who.into(), why.into())),
    }]
}

/// A name and a reason near the longest there can be, each with a word too long for a row.
fn long_use() -> Vec<Taken> {
    let who = format!("maintenance-user@{}", "capture-workstation-".repeat(9));
    let why = "a comparison of both networks after the change of the table ".repeat(3);
    in_use(&who, why.trim_end())
}

/// The state `name` of an End System that somebody else uses or a Start that was refused.
fn refused(m: &mut Machine, name: &str) {
    chosen(m, "es-1");
    let refuse = |m: &mut Machine, why: Vec<Line>| {
        m.start().expect("ready to start");
        m.on(Report::Refused(why));
    };
    match name {
        "in-use" => m.on(Report::Taken(vec![taken_by_alice("es-1")])),
        "in-use-long" => m.on(Report::Taken(long_use())),
        "captured" => m.on(Report::Taken(vec![Taken {
            end_system: "es-1".into(),
            by: None,
        }])),
        "error-start" => {
            let why = "port eth1: the recorder did not begin to record within 10 s";
            refuse(m, error(&words::sentence(why)));
        }
        "error-recorder" | "error-recorder-only" => {
            if name == "error-recorder-only" {
                m.toggle(Network::B);
            }
            m.start().expect("ready to start");
            m.on(recorder_refused("eth1", CLOCK_DENIED));
        }
        "error-gone" => {
            m.start().expect("ready to start");
            m.on(port_gone("eth1"));
            let mut ports = ports();
            for p in ports.iter_mut().filter(|p| p.name == "eth1") {
                p.link = false;
            }
            let taken = Vec::new();
            m.on(Report::Links { ports, taken });
        }
        "start-refused" => {
            // somebody was faster
            let taken = long_use();
            m.start().expect("ready to start");
            m.on(Report::Taken(taken));
            m.on(Report::Refused(words::not_reserved("", true)));
        }
        "other-version" => {
            let msg = "bad `reserve`: unknown field `resumable`";
            refuse(m, words::not_reserved(msg, false));
        }
        _ => panic!("{name:?} is none of the states {STATES:?}"),
    }
}

/// What ssh says when it cannot log in.
fn denied() -> client::Error {
    let said = "user@host: Permission denied (publickey).";
    client::Error::Unreachable {
        address: "ssh://user@host".into(),
        why: client::Unreached::SshEnded(said.into()),
    }
}

/// The connection is lost.
fn connection_lost() -> Report {
    let e = client::Error::Closed {
        address: "ssh://user@host".into(),
        said: "Timeout, server host not responding.".into(),
    };
    Report::Failed(words::lost(&e))
}

/// The dialog loses its connection.
pub fn lose(d: &mut Dialog) {
    d.m.on(connection_lost());
}

/// The dialog connects again and finds its capture running.
pub fn take_up(d: &mut Dialog) {
    d.m.connect().expect("an address");
    answer(&mut d.m, found(running(70_000, 1200, &[])));
}

/// The state `name` of the own capture whose connection ended while it counts, at the time given.
fn counting(m: &mut Machine, name: &str) -> Steady {
    let t0 = Steady::now();
    if name == "start-lost" {
        chosen(m, "es-1");
        m.start().expect("ready to start");
        m.on(reserved("r-1"));
    } else {
        started(m);
    }
    m.on(Report::Heard(t0));
    let lost = connection_lost();
    match name {
        "goes-on" | "goes-on-over" => assert!(m.disconnect()),
        "connection-lost" | "start-lost" => m.on(lost),
        "connect-again" => {
            assert!(m.disconnect());
            m.connect().expect("an address");
            m.on(Report::Failed(words::not_connected(&denied())));
        }
        "stop-lost" => {
            m.stop().expect("it runs");
            m.on(lost);
        }
        _ => panic!("{name:?} is none of the states {STATES:?}"),
    }
    let after = if name == "goes-on-over" { 60 } else { 8 };
    t0 + Duration::from_secs(after)
}

/// The state `name` of the own capture found again after its connection had ended.
fn away(m: &mut Machine, name: &str, temp: &Path) {
    started(m);
    let ended = Line::good(words::ENDED_AWAY);
    let mut back = |found: Found| {
        m.on(Report::Failed(Vec::new()));
        m.connect().expect("an address");
        answer(m, found);
        // the one that `started` chose from
        m.tables = vec![table_info(&at("es-1.table.bin"), 9)];
    };
    match name {
        "ended-away" => {
            let dest = half_copied(temp);
            let frames = [("eth1".to_owned(), 70_912), ("eth2".to_owned(), 70_912)];
            back(Found::Ended {
                line: ended,
                size: 45_600_000,
                dest,
                totals: Some(Totals {
                    frames: frames.into(),
                    ..Totals::default()
                }),
            });
        }
        "file-gone" => back(Found::Nothing(vec![ended, Line::error(words::FILE_GONE)])),
        "may-be-recorded" => back(Found::Nothing(words::may_be_recorded())),
        _ => panic!("{name:?} is none of the states {STATES:?}"),
    }
}

/// The dialog in the state `name`, open. Files it shows the progress of go to `temp`.
pub fn dialog(name: &str, temp: &Path) -> Dialog {
    let mut d = Dialog::new();
    d.show_window();
    d.m = Machine::new(Ok(temp.to_path_buf()));
    let m = &mut d.m;
    m.address = "ssh://user@host".into();
    match name {
        "not-connected" => m.address.clear(),
        "bad-address" => m.address = "http://host".into(),
        "connecting" => {
            m.connect().expect("an address");
        }
        "connected" => chosen(m, "es-1"),
        "one-channel" => chosen(m, "es-2"),
        "es-list" => {
            chosen(m, "es-2");
            d.unfolded.turn(Some(List::EndSystems));
        }
        "more-options" => {
            chosen(m, "es-1");
            d.unfolded.turn_more();
        }
        "no-link" => {
            chosen(m, "es-1");
            m.on(Report::Links {
                ports: vec![
                    port("eth1", "es-1", Network::A, true),
                    port("eth2", "es-1", Network::B, false),
                ],
                taken: Vec::new(),
            });
        }
        "running" | "taken-up" | "stopping" | "stop-refused" | "fetching" | "card-left"
        | "stopped-early" | "failed-at-stop" | "port-and-card" => {
            capturing(m, name, temp);
        }
        "error-connect" => {
            m.connect().expect("an address");
            let e = denied();
            m.on(Report::Failed(words::not_connected(&e)));
        }
        "error-table" => {
            chosen(m, "es-1");
            let why = CaptureTable::decode(table_of(1000)).unwrap_err();
            let why = words::bad_table(why);
            choose_table(m, &at("es-2.table.bin"), Err(why));
        }
        "in-use"
        | "in-use-long"
        | "captured"
        | "error-start"
        | "error-recorder"
        | "error-recorder-only"
        | "error-gone"
        | "start-refused"
        | "other-version" => {
            refused(m, name);
        }
        "goes-on" | "goes-on-over" | "connection-lost" | "connect-again" | "start-lost"
        | "stop-lost" => {
            let now = counting(m, name);
            d.clock = Box::new(move || now);
        }
        "ended-away" | "file-gone" | "may-be-recorded" => away(m, name, temp),
        "long-names" => {
            let long = "flight-control-computer-left-channel-001";
            m.address =
                "ssh://maintenance-user@capture-machine.lab.example.com:2222/run/scope/agent.sock"
                    .into();
            connect(m, Some(long));
            m.choose_end_system(long);
            choose_table(m, &at(LONG), Ok(good_table(100)));
        }
        "tables-open" => tables_open(&mut d),
        "tables-typed" => {
            tables_open(&mut d);
            d.unfolded.search.text = "tx_100".into();
        }
        "tables-none" => {
            tables_open(&mut d);
            d.unfolded.search.text = "tx_999".into();
        }
        "tables-exact" => {
            tables_open(&mut d);
            for name in ["tx_10.bin", "tx_100.bin"] {
                d.m.tables.insert(0, table_info(&at(name), 0));
            }
            d.unfolded.search.text = "tx_10".into();
        }
        _ if scrolled(name) => closed_field(m, name, temp),
        _ => panic!("{name:?} is none of the states {STATES:?}"),
    }
    d
}

/// The dialog whose finished capture was just copied to `path`.
pub fn finished(path: &Path) -> Dialog {
    let mut d = Dialog::new();
    d.show_window();
    d.m.on(Report::Fetched {
        path: path.into(),
        card: Vec::new(),
    });
    d
}
