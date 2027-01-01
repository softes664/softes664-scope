// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The ends of a run: the exit status and the one line of every cause.

use std::ffi::OsString;

use super::*;
use crate::request::Opt;
use crate::test_util::os_error;

/// A cause with the words its line must hold.
type Named<T> = (T, &'static [&'static str]);

/// The causes of a refusal that the request, the configuration file and the output file give.
fn refusals_of_the_files() -> Vec<Named<Refusal>> {
    let card = "8086:1521".to_owned();
    vec![
        (Refusal::NoRecorder, &["Linux"]),
        (
            Refusal::Request(RequestError::Missing(Opt::Config)),
            &["--config"],
        ),
        (Refusal::Stopped, &["stop"]),
        (
            Refusal::ConfigUnread(os_error()),
            &["configuration file failed", "FILE"],
        ),
        (
            Refusal::ConfigForm {
                line: 3,
                why: "two spaces".to_owned(),
            },
            &["configuration", "line 3", "two spaces"],
        ),
        (
            Refusal::ConfigRepeated {
                line: 4,
                card: card.clone(),
                mode: Mode::Adapter,
            },
            &["configuration", "line 4", "8086:1521", "adapter"],
        ),
        (
            Refusal::ConfigSendingRepeated {
                line: 6,
                card: card.clone(),
            },
            &["configuration", "line 6", "8086:1521", "sending"],
        ),
        (
            Refusal::NoAdapter(os_error()),
            &["adapter is requested", "grants mode host", "FILE"],
        ),
        (
            Refusal::NoConfigLine {
                card: card.clone(),
                mode: Mode::Adapter,
                no_adapter: None,
            },
            &["configuration file", "no line", "8086:1521", "adapter"],
        ),
        (
            Refusal::NoConfigLine {
                card,
                mode: Mode::Host,
                no_adapter: Some(os_error()),
            },
            &[
                "configuration file",
                "no line",
                "8086:1521",
                "mode host",
                "adapter is not granted",
                "FILE",
            ],
        ),
        (
            Refusal::OutputExists {
                path: PathBuf::from("run/x1.pcapng"),
            },
            &["output", "run/x1.pcapng", "exists"],
        ),
        (
            Refusal::OutputNotMade(os_error()),
            &["output file failed", "FILE"],
        ),
        (
            Refusal::FileLeft {
                cause: Box::new(Refusal::Stopped),
                error: os_error(),
            },
            &["stop", "output file", "FILE"],
        ),
    ]
}

/// The causes of a refusal that the system gives. `eth0` is the interface.
fn refusals_of_the_system() -> Vec<Named<Refusal>> {
    let interface = "eth0".to_owned();
    vec![
        (
            Refusal::NoPciDevice {
                interface: interface.clone(),
            },
            &["eth0", "PCI device"],
        ),
        (
            Refusal::NoInterface {
                interface: interface.clone(),
            },
            &["eth0", "exist"],
        ),
        (
            Refusal::InterfaceDown {
                interface: interface.clone(),
            },
            &["eth0", "not up"],
        ),
        (
            Refusal::OtherDriver {
                interface: interface.clone(),
                driver: "e1000e".to_owned(),
            },
            &["eth0", "e1000e", "igb"],
        ),
        (
            Refusal::VirtualFunctions {
                interface: interface.clone(),
                count: 2,
            },
            &["eth0", "virtual functions", "2"],
        ),
        (
            Refusal::NotPromiscuous {
                interface: interface.clone(),
            },
            &["eth0", "promiscuous"],
        ),
        (
            Refusal::OsReleaseUnread(os_error()),
            &["operating system failed", "FILE"],
        ),
        (
            Refusal::BootIdUnread(os_error()),
            &["boot id", "failed", "FILE"],
        ),
        (
            Refusal::StampFilter {
                interface: interface.clone(),
            },
            &["eth0", "stamp", "all frames"],
        ),
        (
            Refusal::Setting {
                setting: "rps_cpus 0".to_owned(),
                why: "permission denied".to_owned(),
            },
            &["rps_cpus 0 failed", "permission denied"],
        ),
        (Refusal::OutgoingNotIgnored, &["outgoing"]),
        (Refusal::XdpProgram { interface }, &["eth0", "XDP"]),
        (Refusal::SetUp(os_error()), &["set-up failed", "FILE"]),
        (Refusal::CountersTooLarge, &["counters", "card", "64 bits"]),
        (
            Refusal::StartRead(os_error()),
            &["start read failed", "FILE"],
        ),
        (Refusal::Bind(os_error()), &["bind failed", "FILE"]),
    ]
}

/// Every cause of an abort.
fn aborts() -> Vec<Named<Abort>> {
    vec![
        (
            Abort::NoStamp {
                frame: 101,
                mode: Mode::Adapter,
            },
            &["frame 101", "adapter"],
        ),
        (
            Abort::DropsLate {
                elapsed_ns: 60_000_000_001,
            },
            &["drops", "60000000001 ns"],
        ),
        (Abort::CountersTooLarge, &["counters", "card", "64 bits"]),
        (Abort::Unread(os_error()), &["read failed", "FILE"]),
        (Abort::Socket(os_error()), &["socket failed", "FILE"]),
        (
            Abort::CounterFell {
                counter: "rx_errors",
                before: 7,
                now: 5,
            },
            &["rx_errors", "7", "5"],
        ),
        (Abort::NoCarrierAtEnd, &["carrier", "absent", "end"]),
        (Abort::LossInEndRead, &["carrier", "lost", "end"]),
        (Abort::NoSpeedAtEnd, &["speed", "end"]),
        (
            Abort::FrameCut {
                frame: 51,
                wire_bytes: 9000,
                delivered_bytes: 1982,
            },
            &["frame 51", "9000", "1982"],
        ),
        (
            Abort::FrameUnread {
                frame: 52,
                error: os_error(),
            },
            &["frame 52", "FILE"],
        ),
        (
            Abort::TagWithoutAddresses {
                frame: 53,
                frame_bytes: 11,
            },
            &["frame 53", "11", "tag"],
        ),
        (
            Abort::LossLate {
                elapsed_ns: 200_000_001,
            },
            &["loss", "200000001 ns", "too late"],
        ),
        (
            Abort::LossesAtOnce { losses: 7 },
            &["7 losses", "at once", "not certain"],
        ),
        (Abort::LostAgain, &["lost again", "not certain"]),
        (Abort::LinkBack, &["link was back", "not certain"]),
        (
            Abort::MarkTooLarge {
                frame: 54,
                value: 4_294_967_297,
            },
            &["losses before frame 54,", "4294967297"],
        ),
        (
            Abort::TooLarge {
                what: "damaged frames",
                value: 4_294_967_296,
            },
            &["damaged frames", "4294967296"],
        ),
        (
            Abort::ClockStep {
                change_ns: -1_000_000,
                elapsed_ns: 250_000_000,
            },
            &["clock", "-1000000 ns", "250000000 ns"],
        ),
        (
            Abort::ClockUnsteady {
                elapsed_ns: 500_000_000,
            },
            &["clock", "500000000 ns"],
        ),
        (
            Abort::TransmitTimeout { before: 1, now: 2 },
            &["tx_timeout_count", "1", "2"],
        ),
        (Abort::Output(os_error()), &["output file failed", "FILE"]),
    ]
}

/// Asserts that `end` prints one line of `kind` holding `words`, without a control character.
fn assert_line(end: &End, kind: &str, words: &[&str]) {
    let line = end.line().unwrap_or_default();
    let start = format!(
        "softes664-capture-agent {}: {kind}: ",
        env!("CARGO_PKG_VERSION")
    );
    let cause = line.strip_prefix(&start).unwrap_or_default();
    assert!(!cause.is_empty(), "{end:?}: {line:?}");
    assert!(!line.contains(char::is_control), "{line:?}");
    for word in words {
        assert!(cause.contains(word), "{word:?} is not in {line:?}");
    }
}

/// Verifies: TOR-CAPAG-003 (holds)
#[test]
fn every_refusal_ends_with_status_2_and_a_line_naming_its_cause() {
    for (refusal, words) in [refusals_of_the_files(), refusals_of_the_system()].concat() {
        let end = End::Refused(refusal);
        assert_eq!(end.status(), 2, "{end:?}");
        assert_line(&end, "refused", words);
    }
}

/// Verifies: TOR-CAPAG-004 (holds)
#[test]
fn every_abort_ends_with_status_1_and_a_line_naming_its_cause() {
    for (abort, words) in aborts() {
        let end = End::Aborted(abort);
        assert_eq!(end.status(), 1, "{end:?}");
        assert_line(&end, "aborted", words);
    }
}

/// Verifies: TOR-CAPAG-005 (holds)
#[test]
fn a_recording_ends_with_status_0_and_no_line() {
    assert_eq!(End::Recorded.status(), 0);
    assert_eq!(End::Recorded.line(), None);
}

/// Verifies: TOR-CAPAG-003 (holds)
#[test]
fn a_cause_stays_on_one_line() {
    let refusal = Refusal::OutputNotMade(OsError {
        what: "a\nb\r\tc\u{1b}[31m\u{85}\u{2028}\u{2029}\0".to_owned(),
        why: "\u{e9} stays, so does \\ and \"".to_owned(),
    });
    let line = End::Refused(refusal).line().unwrap_or_default();
    assert!(
        line.ends_with(r#"a\nb\r\tc\u{1b}[31m\u{85}\u{2028}\u{2029}\0: é stays, so does \ and ""#),
        "{line:?}"
    );
    let exists = Refusal::OutputExists {
        path: PathBuf::from(OsString::from("run\n/x")),
    };
    assert_line(&End::Refused(exists), "refused", &[r"run\n/x"]);
}
