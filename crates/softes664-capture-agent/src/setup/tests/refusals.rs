// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Every refusal of the set-up: its cause named, no file left, a file already there as it was.

use super::*;
use crate::config::cases::{REPEATED, SENDING, malformed};
use crate::output::OutputFile;
use crate::sim::{Event, Trouble};
use crate::system::PciIds;
use crate::test_util::read_only_folder;

/// A file of 100 bytes at the output path.
fn theirs() -> There {
    There::Other(vec![0x5A; 100])
}

/// Verifies: TOR-CAPAG-006 (fails), TOR-CAPAG-003 (holds), TOR-CAPAG-024 (holds)
#[test]
fn a_configuration_file_not_of_the_form_refuses_with_nothing_changed() {
    for case in malformed() {
        let run = run_with(Host::new(), None, &case.text);
        run.assert_refused(&["configuration", &format!("line {}", case.line)]);
        run.assert_nothing_changed();
    }
    let run = run_with(Host::new(), None, &format!("{CFG_1}{REPEATED}"));
    run.assert_refused(&["configuration", "line 4", CARD, "adapter"]);
    run.assert_nothing_changed();
}

/// TVP-CAPAG-005 and 006: a file without the line, a file without any; and one whose line of the card is
/// for sending.
///
/// Verifies: TOR-CAPAG-010 (fails), TOR-CAPAG-003 (holds)
#[test]
fn no_line_of_the_card_and_the_mode_refuses() {
    for config in [lines(1, 3), String::new(), SENDING.to_owned()] {
        for mode in [None, Some(Mode::Adapter)] {
            let run = run_with(Host::new(), mode, &config);
            run.assert_refused(&[CARD, "adapter"]);
            assert!(!run.has(Call::Create));
        }
    }
}

/// The card is that of the system: the one of CFG-1 without a line for mode host.
///
/// Verifies: TOR-CAPAG-007 (holds), TOR-CAPAG-010 (fails)
#[test]
fn the_line_has_to_be_of_the_card_in_the_system() {
    let mut host = Host::new();
    host.pci = Some(PciIds {
        vendor: 0x8086,
        device: 0x150E,
    });
    run(host, Some(Mode::Host)).assert_refused(&["8086:150e", "host"]);
}

/// Changes a host.
type Spoil = fn(&mut Host);

/// TVP-CAPAG-007, 008, 010, 029 and 039, and another driver, which no test case runs and a review
/// shows; with the words of the line.
const STATES: [(Spoil, &[&str]); 6] = [
    (|host| host.exists = false, &["p1a", "exist"]),
    (|host| host.up = false, &["p1a", "not up"]),
    (|host| host.pci = None, &["p1a", "PCI device"]),
    (|host| host.xdp = true, &["p1a", "XDP"]),
    (
        |host| host.virtual_functions = 1,
        &["p1a", "virtual functions"],
    ),
    (
        |host| host.card.driver = "e1000e",
        &["p1a", "e1000e", "igb"],
    ),
];

/// Settings are wrong as well, so that a change would show.
///
/// Verifies: TOR-CAPAG-007 (fails), TOR-CAPAG-011 (fails), TOR-CAPAG-017 (fails),
/// TOR-CAPAG-024 (holds), TOR-CAPAG-003 (holds)
#[test]
fn a_wrong_state_of_the_interface_refuses_with_nothing_changed() {
    for (spoil, words) in STATES {
        let mut host = Host::new();
        host.card.queues = 2;
        host.card
            .on
            .extend(["rx-gro", "rx-vlan-hw-parse", "rx-all"]);
        spoil(&mut host);
        let run = run(host, None);
        run.assert_refused(words);
        run.assert_nothing_changed();
        assert_eq!(run.host().card.restarts, 0);
        assert_eq!(run.host().there, There::Nothing);
    }
}

/// TVP-CAPAG-040, and TVP-CAPAG-025, where the configuration file has no line either: the output
/// path is looked at first.
///
/// Verifies: TOR-CAPAG-033 (fails), TOR-CAPAG-003 (holds), TOR-CAPAG-024 (holds)
#[test]
fn an_output_path_that_is_taken_or_nowhere_refuses_with_nothing_changed() {
    for config in [CFG_1.to_owned(), lines(1, 3)] {
        for there in [theirs(), There::Other(Vec::new())] {
            let mut host = Host::new();
            host.card.on.push("rx-gro");
            host.there = there.clone();
            let run = run_with(host, None, &config);
            run.assert_refused(&["output", "run/x1.pcapng", "exists"]);
            run.assert_nothing_changed();
            assert_eq!(run.host().there, there);
        }
        let mut host = Host::new();
        host.folder = false;
        let run = run_with(host, None, &config);
        run.assert_refused(&["output", "run/x1.pcapng"]);
        run.assert_nothing_changed();
    }
}

/// On a real folder, whose mode the program is told by the system.
///
/// Verifies: TOR-CAPAG-033 (fails), TOR-CAPAG-003 (holds), TOR-CAPAG-024 (holds)
#[test]
fn a_folder_that_may_not_be_written_refuses_with_nothing_changed() {
    let folder = tempfile::tempdir().unwrap();
    let mut request = request(None, folder.path(), CFG_1);
    request.output = read_only_folder(folder.path()).join("x1.pcapng");
    let mut host = Host::new();
    host.card.on.push("rx-gro");
    let (mut sim, _, host) = host.run();
    let mut output = OutputFile::new(&request.output);
    let answer = make(&request, &mut sim, &mut output);
    let run = Run { answer, host, sim };
    run.assert_refused(&["output", "x1.pcapng", "denied"]);
    run.assert_nothing_changed();
}

/// Between the look and the making of the file. One that comes later is tested with the real output
/// file (`output`).
///
/// Verifies: TOR-CAPAG-033 (fails), TOR-CAPAG-003 (holds)
#[test]
fn a_file_that_comes_to_the_path_stays() {
    let base = run(Host::new(), None);
    base.recording();
    let mut host = Host::new();
    let at_ns = base.host().log[base.place(Call::OpenSocket)].0;
    host.at(at_ns + 1, Event::FileAppears(vec![0x5A; 100]));
    let before = run(host, None);
    before.assert_refused(&["output", "exists"]);
    assert_eq!(before.host().there, theirs());
}

/// TVP-CAPAG-016 (g) and 030; the other ways are tested with the settings.
///
/// Verifies: TOR-CAPAG-017 (fails), TOR-CAPAG-003 (holds), TOR-CAPAG-024 (holds)
#[test]
fn a_setting_that_stays_wrong_refuses_before_the_socket() {
    let mut gro = Host::new();
    gro.net_admin = false;
    gro.card.on.push("rx-gro");
    let mut cpus = Host::new();
    cpus.steering = vec![[1, 0]];
    let mut flows = Host::new();
    flows.steering = vec![[0, 1]];
    for (host, word) in [(gro, "GRO"), (cpus, "rps_cpus"), (flows, "rps_flow_cnt")] {
        let run = run(host, None);
        run.assert_refused(&[word]);
        assert!(!run.has(Call::OpenSocket), "{word}");
        assert!(!run.has(Call::Create), "{word}");
    }
}

/// Read backs that Linux always grants (no test case runs their refusals, a review shows them).
///
/// Verifies: TOR-CAPAG-011 (fails), TOR-CAPAG-017 (fails), TOR-CAPAG-003 (holds)
#[test]
fn a_request_of_the_socket_without_effect_refuses() {
    let mut promiscuous = Host::new();
    promiscuous.promiscuous_not_kept = true;
    let mut outgoing = Host::new();
    outgoing.outgoing_not_ignored = true;
    for (host, words) in [
        (promiscuous, &["p1a", "promiscuous"][..]),
        (outgoing, &["outgoing"]),
    ] {
        let run = run(host, None);
        run.assert_refused(words);
        assert!(!run.has(Call::Create), "{words:?}");
    }
}

/// How the cause begins when `call` fails.
fn cause_of(call: Call) -> &'static str {
    match call {
        // TVP-CAPAG-044 (b).
        Call::OsRelease => "reading the name of the operating system failed",
        Call::BootId => "reading the boot id of the system failed",
        Call::IsRight(_) => "setting",
        Call::Look | Call::Create => "making the output file failed",
        Call::Link | Call::Card | Call::Clock => "start read failed",
        Call::Bind => "bind failed",
        Call::SetStampFilterAll => "mode adapter is requested, but the system grants mode host",
        _ => "set-up failed",
    }
}

/// Verifies: TOR-CAPAG-024 (fails), TOR-CAPAG-014 (fails), TOR-CAPAG-003 (holds)
#[test]
fn every_call_that_fails_refuses() {
    for mode in [Mode::Adapter, Mode::Host] {
        let base = run(Host::new(), Some(mode));
        base.recording();
        let calls = base.calls();
        for (i, call) in calls.iter().enumerate() {
            if matches!(call, Call::Sleep(_)) {
                continue;
            }
            let before = calls[..i].iter().filter(|other| *other == call).count();
            let mut host = Host::new();
            host.trouble(*call, before, Trouble::Fails);
            let run = run(host, Some(mode));
            run.assert_refused(&[&format!("refused: {}", cause_of(*call))]);
            assert_eq!(run.host().there, There::Nothing, "{call:?}");
            assert_eq!(run.calls()[..=i], calls[..=i], "{call:?}");
        }
    }
}

/// The boot id is asked for before the mode is known, so a request without one needs it too.
///
/// Verifies: TOR-CAPAG-035 (fails), TOR-CAPAG-035 (holds), TOR-CAPAG-003 (holds)
#[test]
fn a_boot_id_that_is_none_refuses_unless_mode_host_is_requested() {
    for mode in [None, Some(Mode::Adapter), Some(Mode::Host)] {
        let mut host = Host::new();
        host.boot_id = "0123\n";
        host.card.queues = 2;
        let run = run(host, mode);
        if mode == Some(Mode::Host) {
            assert_eq!(run.recording().boot, None);
            assert!(!run.has(Call::BootId));
        } else {
            run.assert_refused(&["boot id", "0123"]);
            assert_eq!(run.host().card.queues, 2, "nothing is changed");
            assert!(!run.has(Call::Create));
        }
    }
}

/// TVP-CAPAG-042.
///
/// Verifies: TOR-CAPAG-003 (holds), TOR-CAPAG-024 (holds)
#[test]
fn a_stop_at_every_step_before_the_bind_refuses() {
    for mode in [Mode::Adapter, Mode::Host] {
        let base = run(Host::new(), Some(mode));
        base.recording();
        let log = base.host().log.clone();
        let (bind, before) = log.split_last().unwrap();
        for (at_ns, call) in before {
            let mut host = Host::new();
            host.at(*at_ns + 1, Event::Stop);
            let run = run(host, Some(mode));
            run.assert_refused(&["stop request"]);
            assert!(!run.has(Call::Bind), "{call:?}");
            assert_eq!(run.host().there, There::Nothing, "{call:?}");
        }
        // One that comes with the bind is of the recording.
        let mut host = Host::new();
        host.at(bind.0 + 1, Event::Stop);
        run(host, Some(mode)).recording();
    }
}

/// Verifies: TOR-CAPAG-003 (fails)
#[test]
fn a_file_that_cannot_be_taken_away_is_named_with_the_cause() {
    let base = run(Host::new(), None);
    let card_ns = base.host().log[base.place(Call::Card)].0;
    let mut host = Host::new();
    host.at(card_ns, Event::Stop);
    host.trouble(Call::Remove, 0, Trouble::Fails);
    let line = run(host, None).answer.unwrap_err().to_string();
    for word in [
        "stop request",
        "output file",
        "run/x1.pcapng",
        "still there",
    ] {
        assert!(line.contains(word), "{word:?} is not in {line:?}");
    }
}

/// A text too long for its place in the capture is found while the recording can be refused.
///
/// Verifies: TOR-CAPAG-014 (fails), TOR-CAPAG-003 (holds)
#[test]
fn a_name_too_long_for_the_capture_refuses() {
    let mut host = Host::new();
    host.os_release = format!("NAME={}\n", "x".repeat(70_000)).into_bytes();
    let run = run(host, None);
    run.assert_refused(&["shb_os"]);
    assert!(!run.has(Call::Create));
}
