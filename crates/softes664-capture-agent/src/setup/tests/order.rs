// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The order of TOR-CAPAG-024, read from the log of the calls.

use super::*;
use crate::pcapng::walk;
use crate::sha256;
use crate::sim::{Event, MS};
use crate::system::Setting;
use crate::test_util::OS_WITHOUT_VERSION;

/// The steps of TOR-CAPAG-024, in the words and the order of its text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Step {
    /// "the checks that change nothing"
    Checks,
    /// "then the settings of 017 with read backs"
    Settings,
    /// "then the promiscuous request of 011, the stamp filter of 015, the stamping option, the
    /// ring or buffer of 026, the socket option of 017"
    Requests,
    /// "the other read backs and refusals"
    ReadBacks,
    /// "a wait for the carrier", in the draft of the text that has it
    Wait,
    /// "then the file of 033"
    File,
    /// "then the start reads"
    StartReads,
    /// "and last the bind"
    Bind,
}

/// The step that `call` belongs to, the calls `before` having been made. The state of the interface
/// is read among the checks and, once the socket is open, for the promiscuity count.
fn step(call: Call, before: &[Call]) -> Step {
    let socket_open = before.contains(&Call::OpenSocket);
    let waits = before.contains(&Call::Link) && !before.contains(&Call::Create);
    match call {
        Call::StopRequested if !before.contains(&Call::Create) => Step::Wait,
        Call::Link => Step::Wait,
        Call::Sleep(_) if waits => Step::Wait,
        Call::LinkState if socket_open => Step::ReadBacks,
        Call::PciIds
        | Call::LinkState
        | Call::VirtualFunctions
        | Call::Driver
        | Call::OsRelease
        | Call::KernelRelease
        | Call::BootId
        | Call::Look => Step::Checks,
        Call::IsRight(_) | Call::Correct(_) => Step::Settings,
        Call::OpenSocket
        | Call::AskPromiscuous
        | Call::SetStampFilterAll
        | Call::AskStamps(_)
        | Call::Sleep(_)
        | Call::MakeRing
        | Call::IgnoreOutgoing => Step::Requests,
        Call::StampFilterIsAll => Step::ReadBacks,
        Call::Create => Step::File,
        Call::Card | Call::Clock => Step::StartReads,
        // The stop is looked at when nothing else is left to do.
        Call::StopRequested | Call::Bind => Step::Bind,
        other => panic!("{other:?} is no part of the set-up"),
    }
}

/// Verifies: TOR-CAPAG-024 (holds)
#[test]
fn the_set_up_goes_in_the_order_of_024() {
    for mode in [None, Some(Mode::Adapter), Some(Mode::Host)] {
        let mut host = Host::new();
        host.card.queues = 2;
        host.steering = vec![[0, 0]; 2];
        host.card.on.extend(["rx-gro", "rx-all"]);
        let run = run(host, mode);
        run.recording();
        let calls = run.calls();
        let mut steps: Vec<Step> = calls
            .iter()
            .enumerate()
            .map(|(i, call)| step(*call, &calls[..i]))
            .collect();
        assert!(steps.is_sorted(), "{calls:?}");
        steps.dedup();
        assert_eq!(steps.len(), 8, "{steps:?}");
        assert_eq!(calls.last(), Some(&Call::Bind));
        assert_eq!(calls.iter().filter(|c| **c == Call::Bind).count(), 1);
    }
}

/// Verifies: TOR-CAPAG-024 (holds), TOR-CAPAG-011 (holds)
#[test]
fn the_requests_go_in_the_order_of_024() {
    let run = run(Host::new(), None);
    run.recording();
    let begin = run.place(Call::OpenSocket);
    let expected = [
        Call::OpenSocket,
        Call::AskPromiscuous,
        Call::SetStampFilterAll,
        Call::AskStamps(Mode::Adapter),
        Call::MakeRing,
        Call::IgnoreOutgoing,
    ];
    assert_eq!(run.calls()[begin..][..expected.len()], expected);
}

/// Verifies: TOR-CAPAG-024 (holds), TOR-CAPAG-017 (holds)
#[test]
fn a_port_restart_undoes_nothing_set_after_it() {
    let mut host = Host::new();
    host.card.on.push("rx-all");
    let run = run(host, Some(Mode::Adapter));
    run.recording();
    assert_eq!(run.host().card.restarts, 1);
    let change = run.place(Call::Correct(Setting::RxAll));
    for later in [Call::AskPromiscuous, Call::SetStampFilterAll, Call::Clock] {
        assert!(change < run.place(later), "{later:?}");
    }
}

/// Verifies: TOR-CAPAG-024 (holds), TOR-CAPAG-019 (holds)
#[test]
fn only_frames_after_the_bind_are_received() {
    let base = run(Host::new(), Some(Mode::Adapter));
    base.recording();
    let bind_ns = base.host().log.last().unwrap().0;
    let frame = vec![0; 60];
    let mut host = Host::new();
    for at_ns in (0..bind_ns).step_by(10_000) {
        host.at(at_ns, Event::Frame(frame.clone()));
    }
    host.at(bind_ns + MS, Event::Frame(frame));
    let mut run = run(host, Some(Mode::Adapter));
    run.recording();
    run.sim.sleep_ns(2 * MS);
    assert_eq!(run.sim.ready(), 1);
    assert_eq!(run.sim.drops(), Ok(0));
}

/// Both are made before the bind, and the file is still empty at the bind.
///
/// Verifies: TOR-CAPAG-012 (holds), TOR-CAPAG-013 (holds), TOR-CAPAG-014 (holds)
#[test]
fn the_first_two_blocks_are_ready_at_the_bind_and_not_written() {
    let run = run(Host::new(), None);
    let recording = run.recording();
    assert_eq!(run.host().there, There::Own);
    assert_eq!(run.host().written(), b"");
    let blocks = walk::walk(&recording.first_blocks).unwrap();
    let kinds: Vec<u32> = blocks.iter().map(|block| block.kind).collect();
    assert_eq!(kinds, [0x0A0D_0D0A, 1]);
    assert_eq!(
        blocks[0].text(3),
        "Test Linux 26.04 LTS; Linux 7.0.0-5-generic; \
         driver igb 7.0.0-5-generic firmware 1.63, 0x800009fa"
    );
    assert_eq!(blocks[1].text(2), "p1a");
    assert_eq!(blocks[1].text(15), CARD);
    let expected = format!(
        "softes664-capture/1 {} agent={} config_sha256={}",
        CFG_1.lines().next().unwrap(),
        env!("CARGO_PKG_VERSION"),
        sha256::hex(&sha256::digest(CFG_1.as_bytes())),
    );
    assert_eq!(blocks[1].text(1), expected);
}

/// TVP-CAPAG-044 (a).
///
/// Verifies: TOR-CAPAG-014 (holds)
#[test]
fn an_operating_system_without_a_version_is_recorded() {
    let mut host = Host::new();
    host.os_release = OS_WITHOUT_VERSION.into();
    let run = run(host, None);
    let blocks = walk::walk(&run.recording().first_blocks).unwrap();
    let text = blocks[0].text(3);
    assert!(
        text.starts_with("TVP Linux; Linux 7.0.0-5-generic; "),
        "{text}"
    );
    assert!(!text.contains("99.98"), "{text}");
}

/// Verifies: TOR-CAPAG-019 (holds), TOR-CAPAG-020 (holds), TOR-CAPAG-027 (holds)
#[test]
fn the_recording_counts_from_its_start_reads_and_its_bind() {
    let mut host = Host::new();
    (host.card.losses, host.card.read.missed) = (7, 9);
    let mut run = run(host, Some(Mode::Adapter));
    let bind_ns = run.host().log[run.place(Call::Bind)].0;
    let card_ns = run.host().log[run.place(Call::Card)].0;
    assert_eq!(run.recording().drops, Drops::new(bind_ns));
    assert_eq!(run.recording().start_read_ns, card_ns);
    run.host.borrow_mut().card.waiting.missed = 2;
    let end = run.sim.card(KnownDriver::Igb).unwrap();
    let mut recording = run.answer.unwrap();
    assert_eq!(recording.losses.end(&end.link), Ok(false));
    assert_eq!(recording.losses.total(), Ok(0));
    let totals = recording.windows.end(&end, false).unwrap();
    assert_eq!((totals.drops, totals.damaged), (2, 0));
}
