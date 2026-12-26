// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The settings on the simulated host: each one wrong alone, all right, and each way in which one
//! stays wrong.

use super::*;
use crate::ends::Refusal;
use crate::sim::{Call, Host, Trouble};
use crate::system::Setting;

/// Every setting with a word that names it in the line of a refusal.
const ALL: [(Setting, &str); 8] = [
    (Setting::Queues, "one receive queue"),
    (Setting::Gro, "GRO"),
    (Setting::Lro, "LRO"),
    (Setting::VlanStrip, "VLAN stripping"),
    (Setting::RxFcs, "rx-fcs"),
    (Setting::RxAll, "rx-all"),
    (Setting::RpsCpus, "rps_cpus"),
    (Setting::RpsFlowCnt, "rps_flow_cnt"),
];

/// A host on which the superuser runs the program and the driver lets every feature change.
fn free_host() -> Host {
    let mut host = Host::new();
    host.superuser = true;
    host.card.changeable.extend(["rx-lro", "rx-fcs"]);
    host
}

/// Sets `setting` of `host` wrong.
fn spoil(host: &mut Host, setting: Setting) {
    match setting {
        Setting::Queues => {
            host.card.queues = 2;
            host.steering = vec![[0, 0]; 2];
        }
        Setting::Gro => host.card.on.push("rx-gro"),
        Setting::Lro => host.card.on.push("rx-lro"),
        Setting::VlanStrip => host.card.on.push("rx-vlan-hw-parse"),
        Setting::RxFcs => host.card.on.push("rx-fcs"),
        Setting::RxAll => host.card.on.push("rx-all"),
        Setting::RpsCpus => host.steering = vec![[1, 0]],
        Setting::RpsFlowCnt => host.steering = vec![[0, 1]],
    }
}

/// What `make` answers on `host`, and the calls it made.
fn made(host: Host) -> (Result<(), Refusal>, Vec<Call>) {
    let (mut sim, _, host) = host.run();
    let answer = make(KnownDriver::Igb, &mut sim);
    let calls = host.borrow().calls();
    (answer, calls)
}

/// The settings that `calls` changed.
fn changed(calls: &[Call]) -> Vec<Setting> {
    let change = |call: &Call| match call {
        Call::Correct(setting) => Some(*setting),
        _ => None,
    };
    calls.iter().filter_map(change).collect()
}

/// Asserts that `host` is refused for the setting that `word` names, for a reason with `why`, and
/// that nothing but `tried` was changed.
fn assert_refused(host: Host, word: &str, why: &str, tried: &[Setting]) {
    let (answer, calls) = made(host);
    let refusal = answer.unwrap_err();
    assert!(matches!(refusal, Refusal::Setting { .. }), "{refusal:?}");
    let line = refusal.to_string();
    assert!(line.contains(word), "{word:?} is not in {line:?}");
    assert!(line.contains(why), "{why:?} is not in {line:?}");
    assert_eq!(changed(&calls), tried, "{line}");
}

/// As TVP-CAPAG-032.
///
/// Verifies: TOR-CAPAG-017 (holds)
#[test]
fn settings_that_are_right_are_only_read() {
    let (answer, calls) = made(Host::new());
    assert_eq!(answer, Ok(()));
    for (setting, _) in ALL {
        assert!(calls.contains(&Call::IsRight(setting)), "{setting:?}");
    }
    assert_eq!(changed(&calls), []);
}

/// As TVP-CAPAG-016 (a) to (f), and the packet steering where it can be written.
///
/// Verifies: TOR-CAPAG-017 (holds)
#[test]
fn one_wrong_setting_is_the_only_one_changed_and_all_are_read_back() {
    for (wrong, _) in ALL {
        let mut host = free_host();
        spoil(&mut host, wrong);
        let (answer, calls) = made(host);
        assert_eq!(answer, Ok(()), "{wrong:?}");
        assert_eq!(changed(&calls), [wrong]);
        let change = calls.iter().position(|call| *call == Call::Correct(wrong));
        let after = &calls[change.unwrap()..];
        for (setting, _) in ALL {
            assert!(after.contains(&Call::IsRight(setting)), "{setting:?}");
        }
    }
}

/// Verifies: TOR-CAPAG-017 (holds)
#[test]
fn all_settings_wrong_are_all_made() {
    let mut host = free_host();
    for (setting, _) in ALL {
        spoil(&mut host, setting);
    }
    host.steering = vec![[3, 0], [0, 7]];
    let (mut sim, _, host) = host.run();
    assert_eq!(make(KnownDriver::Igb, &mut sim), Ok(()));
    let host = host.borrow();
    assert_eq!(host.card.queues, 1);
    assert_eq!(host.steering, [[0, 0]]);
    for name in ["rx-gro", "rx-lro", "rx-vlan-hw-parse", "rx-fcs", "rx-all"] {
        assert!(!host.card.on.contains(&name), "{name}");
    }
}

/// A new queue count can bring queues with the default steering of the system, so the steering is
/// made after it.
///
/// Verifies: TOR-CAPAG-017 (holds)
#[test]
fn the_steering_of_a_new_queue_is_made_too() {
    let mut host = free_host();
    host.card.queues = 2;
    host.steering = Vec::new();
    host.new_queue_cpus = 6;
    let (mut sim, _, host) = host.run();
    assert_eq!(make(KnownDriver::Igb, &mut sim), Ok(()));
    assert_eq!(host.borrow().steering, [[0, 0]]);
}

/// TVP-CAPAG-030 (a) and (b): the rights of the use do not write the packet steering.
///
/// Verifies: TOR-CAPAG-017 (fails), TOR-CAPAG-003 (holds)
#[test]
fn packet_steering_that_cannot_be_written_refuses() {
    for (setting, word) in [
        (Setting::RpsCpus, "rps_cpus"),
        (Setting::RpsFlowCnt, "rps_flow_cnt"),
    ] {
        let mut host = Host::new();
        spoil(&mut host, setting);
        let before = host.steering.clone();
        let (mut sim, _, host) = host.run();
        let line = make(KnownDriver::Igb, &mut sim).unwrap_err().to_string();
        assert!(line.contains(word), "{line}");
        assert!(line.contains("permission denied"), "{line}");
        assert_eq!(host.borrow().steering, before);
    }
}

/// TVP-CAPAG-016 (g): GRO on and no right to change it; the same for each other setting that asks
/// the driver.
///
/// Verifies: TOR-CAPAG-017 (fails), TOR-CAPAG-003 (holds)
#[test]
fn a_change_the_kernel_refuses_refuses() {
    for (setting, word) in &ALL[..6] {
        let mut host = free_host();
        host.net_admin = false;
        spoil(&mut host, *setting);
        assert_refused(host, word, "not permitted", &[*setting]);
    }
}

/// Two queues on a card without MSI-X, which igb does not change.
///
/// Verifies: TOR-CAPAG-017 (fails), TOR-CAPAG-003 (holds)
#[test]
fn a_queue_count_that_igb_does_not_change_refuses() {
    let mut host = Host::new();
    host.card.msix = false;
    spoil(&mut host, Setting::Queues);
    assert_refused(host, "one receive queue", "invalid", &[Setting::Queues]);
}

/// A fixed feature that is on (no test case runs this, it is shown by review): the kernel accepts
/// the request and the feature stays.
///
/// Verifies: TOR-CAPAG-017 (fails), TOR-CAPAG-003 (holds)
#[test]
fn a_fixed_feature_that_is_on_refuses() {
    for (setting, word) in [(Setting::Lro, "LRO"), (Setting::RxFcs, "rx-fcs")] {
        let mut host = Host::new();
        spoil(&mut host, setting);
        assert_refused(host, word, "still", &[setting]);
    }
}

/// Any setting not kept after an accepted change (no test case runs this, it is shown by review).
///
/// Verifies: TOR-CAPAG-017 (fails), TOR-CAPAG-003 (holds)
#[test]
fn a_setting_that_is_not_kept_refuses() {
    for (setting, word) in ALL {
        let mut host = free_host();
        host.not_kept = vec![setting];
        spoil(&mut host, setting);
        assert_refused(host, word, "still", &[setting]);
    }
}

/// A feature the kernel does not name cannot be shown to be off.
///
/// Verifies: TOR-CAPAG-017 (fails), TOR-CAPAG-003 (holds)
#[test]
fn a_feature_without_its_name_refuses() {
    for (name, word) in [
        ("rx-gro", "GRO"),
        ("rx-lro", "LRO"),
        ("rx-vlan-hw-parse", "VLAN stripping"),
        ("rx-fcs", "rx-fcs"),
        ("rx-all", "rx-all"),
    ] {
        let mut host = Host::new();
        host.card.without = Some(name);
        assert_refused(host, word, name, &[]);
    }
}

/// Verifies: TOR-CAPAG-017 (fails), TOR-CAPAG-003 (holds)
#[test]
fn a_setting_that_cannot_be_read_refuses() {
    for (i, (setting, word)) in ALL.into_iter().enumerate() {
        // At the first read and at the read back.
        for before in [0, 1] {
            let mut host = Host::new();
            host.trouble(Call::IsRight(setting), before, Trouble::Fails);
            let (answer, calls) = made(host);
            let line = answer.unwrap_err().to_string();
            assert!(line.contains(word), "{line}");
            assert_eq!(calls.len(), i + 1 + before * ALL.len(), "{line}");
        }
    }
}
