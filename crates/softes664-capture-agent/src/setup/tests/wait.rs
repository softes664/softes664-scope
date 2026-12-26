// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The wait for the link of TOR-CAPAG-024: how long it lasts by when the carrier comes and goes,
//! and what a stop request or a failed read ends in it. All times are from the last read back, at
//! which the wait begins.

use super::*;
use crate::sim::{Event, MS, Trouble};

/// The longest that the reads and looks of the program take beside the wait.
const SLACK_NS: u64 = 15 * MS;

/// A host whose link is not there yet.
fn without_link() -> Host {
    let mut host = Host::new();
    (host.card.link, host.card.link_speed, host.card.carrier) = (false, 0, false);
    host
}

/// When the wait begins on `host` in `mode`.
fn begin_ns(host: Host, mode: Mode) -> u64 {
    let run = run(host, Some(mode));
    run.recording();
    let last = match mode {
        Mode::Adapter => Call::StampFilterIsAll,
        Mode::Host => Call::IgnoreOutgoing,
    };
    run.host().log[run.place(last)].0
}

/// Runs the set-up in `mode` with the events `script`, their times in ms from the begin of the
/// wait. Returns the run and that begin.
fn run_script(host: fn() -> Host, mode: Mode, script: &[(u64, Event)]) -> (Run, u64) {
    let begin_ns = begin_ns(host(), mode);
    let mut host = host();
    for (at_ms, event) in script {
        host.at(begin_ns + at_ms * MS, event.clone());
    }
    (run(host, Some(mode)), begin_ns)
}

/// Asserts that the wait with `script` ends in both modes after `expected_ms`, and that file, start
/// reads and bind come after it.
#[track_caller]
fn assert_waits(host: fn() -> Host, script: &[(u64, Event)], expected_ms: u64) {
    for mode in [Mode::Adapter, Mode::Host] {
        let (run, begin_ns) = run_script(host, mode, script);
        run.recording();
        let after = [Call::Create, Call::Card, Call::Bind].map(|call| {
            let at_ns = run.host().log[run.place(call)].0;
            at_ns - begin_ns
        });
        let expected = expected_ms * MS..=expected_ms * MS + SLACK_NS;
        for ns in after {
            assert!(expected.contains(&ns), "{mode}: {after:?}, {script:?}");
        }
        assert!(after.is_sorted(), "{mode}: {after:?}");
    }
}

/// Verifies: TOR-CAPAG-024 (holds)
#[test]
fn with_the_carrier_present_the_window_opens_1_s_later() {
    assert_waits(Host::new, &[], 1000);
}

/// Verifies: TOR-CAPAG-024 (holds)
#[test]
fn the_window_opens_1_s_after_the_carrier_came() {
    for at_ms in [5, 1400, 2900] {
        assert_waits(without_link, &[(at_ms, Event::LinkUp)], at_ms + 1000);
    }
}

/// Verifies: TOR-CAPAG-024 (holds)
#[test]
fn without_the_carrier_the_window_opens_after_3_s() {
    assert_waits(without_link, &[], 3000);
    // One that comes only then is not waited for.
    assert_waits(without_link, &[(3100, Event::LinkUp)], 3000);
}

/// Verifies: TOR-CAPAG-024 (holds)
#[test]
fn a_carrier_lost_in_the_second_begins_it_anew() {
    let script = [(500, Event::CarrierGone), (800, Event::LinkUp)];
    assert_waits(Host::new, &script, 1800);
    // Back before the next look: only the loss count shows it.
    let script = [(500, Event::CarrierGone), (500, Event::LinkUp)];
    assert_waits(Host::new, &script, 1500);
}

/// Verifies: TOR-CAPAG-024 (holds)
#[test]
fn the_wait_never_lasts_longer_than_4_s() {
    // A link that does not settle.
    let mut script = Vec::new();
    for at_ms in (300..8000).step_by(600) {
        script.push((at_ms, Event::CarrierGone));
        script.push((at_ms + 300, Event::LinkUp));
    }
    assert_waits(Host::new, &script, 4000);
    // One that comes late, goes and comes back or not.
    let late = [(2900, Event::LinkUp), (3200, Event::CarrierGone)];
    assert_waits(without_link, &late, 4000);
    let back = [&late[..], &[(3500, Event::LinkUp)]].concat();
    assert_waits(without_link, &back, 4000);
}

/// Verifies: TOR-CAPAG-003 (holds), TOR-CAPAG-024 (fails)
#[test]
fn a_stop_in_the_wait_refuses_at_once_and_makes_no_file() {
    let hosts: [(fn() -> Host, u64); 4] = [
        (without_link, 2),
        (without_link, 1500),
        (Host::new, 2),
        (Host::new, 700),
    ];
    for (host, at_ms) in hosts {
        for mode in [Mode::Adapter, Mode::Host] {
            let (run, begin_ns) = run_script(host, mode, &[(at_ms, Event::Stop)]);
            run.assert_refused(&["stop"]);
            for call in [Call::Create, Call::Card, Call::Bind] {
                assert!(!run.has(call), "{call:?}");
            }
            let ended_ns = run.host().now_ns - begin_ns;
            assert!(ended_ns < at_ms * MS + SLACK_NS, "{mode}: {ended_ns}");
        }
    }
}

/// Verifies: TOR-CAPAG-003 (holds), TOR-CAPAG-024 (fails)
#[test]
fn a_link_that_cannot_be_read_in_the_wait_refuses_as_the_start_read_does() {
    for before in [0, 20] {
        let mut host = Host::new();
        host.trouble(Call::Link, before, Trouble::Fails);
        let run = run(host, None);
        run.assert_refused(&["start read failed", "Link"]);
        assert!(!run.host().has_unused_troubles());
        assert!(!run.has(Call::Create));
    }
    // As when the interface is set down.
    let (run, _) = run_script(Host::new, Mode::Adapter, &[(300, Event::SetDown)]);
    run.assert_refused(&["start read failed"]);
    assert!(!run.has(Call::Create));
}
