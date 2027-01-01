// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The states of the dialog that `tools/render-dialog.sh` draws: each a real [`Machine`] with the
//! events that lead to it.

use super::*;
use crate::gui::capture::commands::{Look, Popup};
use crate::gui::capture::terminal::Terminal;
use crate::gui::capture::words;
use crate::order::Which;
use crate::remote::proto::{self, CardFault, CardLeft};

/// The states, by the name the script takes.
pub const STATES: [&str; 47] = [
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
    "starting",
    "running",
    "taken-up",
    "stopping",
    "stop-refused",
    "fetching",
    "card-left",
    "stopped-early",
    "failed-at-stop",
    "port-and-card",
    "at-maximum",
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
    "table-none",
    "table-chosen",
    "commands",
    "script",
    "script-ending",
    "script-failed",
    "script-second",
];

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
        taken: Vec::new(),
        max_capture_mb: 2000,
        found: nothing(),
    });
}

/// Connected, with `name` and its table chosen.
fn chosen(m: &mut Machine, name: &str) {
    connect(m, None);
    m.choose_end_system(name);
    choose_table(m, &format!("{name}.table.bin"), Ok(good_table(100)));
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

/// The path of a table that is too long for its field; its name is not.
pub const LONG_PATH: &str =
    "/srv/boards/flight-control-computer/left-channel/integration/2026-12-30/es-1.table.bin";

/// The state `name` is about the row of the table, to which one scrolls in a low window.
pub fn scrolled(name: &str) -> bool {
    name.starts_with("table-")
}

/// What the agent says of a capture neither card of which it could put back.
fn no_card_back() -> String {
    let cards = ["eth1", "eth2"].map(|port| CardLeft {
        port: port.into(),
        fault: CardFault::Restore,
        error: std::io::Error::from_raw_os_error(libc::EIO).to_string(),
    });
    proto::cards_left(&cards)
}

/// Where [`CAPTURE`] goes in `temp`, with a part of it there already.
fn half_copied(temp: &Path) -> PathBuf {
    let dest = temp.join(RECORDING);
    let part = fs::File::create(client::part_path(&dest)).unwrap();
    part.set_len(12_300_000).unwrap();
    dest
}

/// The state `name` of a capture that starts, runs or was stopped; the file it shows the progress of goes
/// to `temp`.
fn capturing(m: &mut Machine, name: &str, temp: &Path) {
    match name {
        "starting" => {
            chosen(m, "es-1");
            m.start().expect("ready to start");
        }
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
            let files = vec![half_copied(temp)];
            let size = 45_600_000;
            m.on(Report::Fetching { size, files });
        }
        "card-left" => {
            started(m);
            m.stop().expect("it runs");
            let beside = words::card_left(&no_card_back());
            // a capture that opens, as the viewer does so with it
            let path = data("sabre_tx100.scope.pcapng");
            m.on(Report::Fetched { path, beside });
        }
        "at-maximum" => {
            started(m);
            m.on(Report::Stopped(Box::new(Finished {
                reached_max_mb: Some(2000),
                ..Finished::default()
            })));
            let path = data("sabre_tx100.scope.pcapng");
            let beside = Vec::new();
            m.on(Report::Fetched { path, beside });
        }
        "stopped-early" => {
            started(m);
            m.stop().expect("it runs");
            let cause = "the clock of the card moved by 1843207 ns against the host in \
                         250113846 ns";
            m.on(Report::Stopped(failed_at_stop(
                70_912,
                &[("eth1", cause)],
                &[],
            )));
            let path = data("sabre_tx100.scope.pcapng");
            let beside = Vec::new();
            m.on(Report::Fetched { path, beside });
        }
        "failed-at-stop" | "port-and-card" => {
            started(m);
            m.stop().expect("it runs");
            let cause = "the recorder stopped: the carrier is absent at the end read";
            m.on(Report::Stopped(failed_at_stop(
                70_912,
                &[("eth1", cause)],
                &["eth1"],
            )));
            let beside = if name == "port-and-card" {
                words::card_left(&no_card_back())
            } else {
                Vec::new()
            };
            let path = data("sabre_tx100.scope.pcapng");
            m.on(Report::Fetched { path, beside });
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

/// The capture of the dialog is here, its recording at `path`, with `beside` to say.
pub fn copied(d: &mut Dialog, path: &Path, beside: &[&str]) {
    let beside = beside.iter().map(|text| Line::error(*text)).collect();
    let path = path.into();
    d.m.on(Report::Fetched { path, beside });
}

/// The first script of the capture runs, or the second, or all is over; `text` is in the terminal.
pub fn script(d: &mut Dialog, which: Which, lasts: Option<u64>, text: &str, told: &[&str]) {
    let name = match which {
        Which::Before => "before.sh",
        Which::After => "after.sh",
    };
    let mut terminal = Terminal::default();
    terminal.text = text.into();
    let popup = Popup {
        which,
        name: name.into(),
        lasts: lasts.map(Duration::from_secs),
        ending: false,
        terminal,
        prompts: ["$ ~/before.sh", "$ ~/after.sh"].map(str::to_owned).into(),
        told: told.iter().map(|&line| line.to_owned()).collect(),
    };
    d.made_up = Some(Look {
        at_work: lasts.is_some(),
        popup: Some(popup),
    });
}

/// A command of the capture is still to run, none runs now.
pub fn at_work(d: &mut Dialog) {
    d.made_up = Some(Look {
        at_work: true,
        popup: None,
    });
}

/// Its commands have ended well.
pub fn commands_ended(d: &mut Dialog) {
    d.made_up = None;
}

/// The dialog in the state `name` of the commands: typed, the first one runs, was cancelled, or has failed and the
/// second has ended too or goes on.
fn commands(d: &mut Dialog, name: &str) {
    const ON: &str = "$ ~/before.sh\nswitching the board on\nloading the software: 10 %\n\
                      loading the software: 40 %\n";
    let m = &mut d.m;
    chosen(m, "es-1");
    (m.before, m.after) = ("~/before.sh".into(), "~/after.sh".into());
    if name == "commands" {
        return d.unfolded.turn_more();
    }
    m.start().expect("ready to start");
    if name == "script" || name == "script-ending" {
        script(d, Which::Before, Some(4), ON, &[]);
        let popup = d.made_up.as_mut().and_then(|look| look.popup.as_mut());
        popup.expect("a popup").ending = name == "script-ending";
        return;
    }
    m.on(Report::Refused(Vec::new()));
    let text = format!(
        "{ON}the board does not answer\n$ ~/after.sh\nswitching the board off\nthe board is off\n"
    );
    let told = "The script before.sh failed: exit status 3. No capture was made.";
    let lasts = (name == "script-second").then_some(9);
    script(d, Which::After, lasts, &text, &[told]);
}

/// The capture of the dialog is not here because of `why`, and is not tried again.
pub fn not_copied(d: &mut Dialog, why: &str) {
    d.m.on(Report::Over);
    d.m.on(Report::NotCopied(vec![Line::error(why)]));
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
    };
    match name {
        "ended-away" => {
            let files = vec![half_copied(temp)];
            let size = 45_600_000;
            let frames = ["eth1", "eth2"].map(|p| (p.to_owned(), Some(70_912)));
            back(Found::Ended { line: ended, size });
            m.on(Report::Stopped(Box::new(Finished {
                frames: frames.into(),
                ..Finished::default()
            })));
            m.on(Report::Fetching { size, files });
        }
        "file-gone" => {
            back(Found::Ended {
                line: ended,
                size: 45_600_000,
            });
            let gone = client::Error::Gone(RECORDING.into());
            m.on(Report::Over);
            m.on(Report::Failed(words::not_copied(&gone, Vec::new(), false)));
        }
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
        "table-chosen" => {
            chosen(m, "es-1");
            let (path, read) = (LONG_PATH.into(), Ok(good_table(100)));
            m.set_table(ChosenTable { path, read });
        }
        "one-channel" => chosen(m, "es-2"),
        "es-list" => {
            chosen(m, "es-2");
            d.unfolded.turn_list(true);
        }
        "more-options" => {
            chosen(m, "es-1");
            d.unfolded.turn_more();
        }
        "commands" | "script" | "script-ending" | "script-failed" | "script-second" => {
            commands(&mut d, name);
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
        "starting" | "running" | "taken-up" | "stopping" | "stop-refused" | "fetching"
        | "card-left" | "stopped-early" | "failed-at-stop" | "port-and-card" | "at-maximum" => {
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
            choose_table(m, "es-2.table.bin", Err(why));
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
            choose_table(m, LONG, Ok(good_table(100)));
        }
        "table-none" => {
            connect(m, None);
            m.choose_end_system("es-1");
        }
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
        beside: Vec::new(),
    });
    d
}
