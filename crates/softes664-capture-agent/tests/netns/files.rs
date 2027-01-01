// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The files of the interface in the `/sys` of the namespace, and the folder of the output file.

use std::os::unix::fs::PermissionsExt;

use softes664_capture_agent::output::{Output, OutputFile};
use softes664_capture_agent::system::Setting;

use super::calls::clock_ns;
use super::*;

/// Verifies: TOR-CAPAG-027 (holds), TOR-CAPAG-018 (holds)
#[test]
#[ignore = "needs a network namespace: tools/test-recorder-netns.sh"]
fn a_loss_of_the_carrier_is_counted_and_read() {
    let _pair = Pair::new();
    let mut system = system();
    let first = worked("link", system.link());
    assert!(first.carrier, "both ends up: expected a carrier: {first:?}");
    ip(&format!("link set {PEER} down"));
    let lost = worked("link", system.link());
    assert!(!lost.carrier, "peer down: expected no carrier: {lost:?}");
    assert_eq!(lost.count, first.count + 1, "{first:?}, then {lost:?}");
    ip(&format!("link set {PEER} up"));
    let back = worked("link", system.link());
    assert!(back.carrier, "peer up again: expected a carrier: {back:?}");
    assert_eq!(back.count, lost.count, "{lost:?}, then {back:?}");
    assert!(
        first.before_ns <= first.after_ns
            && first.after_ns <= first.carrier_after_ns
            && first.carrier_after_ns < lost.before_ns,
        "times out of order: {first:?}, then {lost:?}"
    );
}

/// Verifies: TOR-CAPAG-021 (fails)
#[test]
#[ignore = "needs a network namespace: tools/test-recorder-netns.sh"]
fn a_link_that_cannot_be_read_is_an_error_also_when_the_interface_is_made_again() {
    let pair = Pair::new();
    let mut system = system();
    worked("link", system.link());
    ip(&format!("link set {OWN} down"));
    // `carrier_show` answers so for an interface that is down.
    assert_errno("carrier while down", system.link(), libc::EINVAL);

    drop(pair);
    assert_errno("link of an interface gone", system.link(), libc::ENODEV);
    let _pair = Pair::new();
    assert_errno("link of one made again", system.link(), libc::ENODEV);
}

/// Verifies: TOR-CAPAG-007 (fails), TOR-CAPAG-011 (holds), TOR-CAPAG-014 (holds),
/// TOR-CAPAG-017 (holds)
#[test]
#[ignore = "needs a network namespace: tools/test-recorder-netns.sh"]
fn a_veth_has_no_card_and_no_steering() {
    let _pair = Pair::new();
    let mut system = system();
    assert_eq!(worked("PCI ids", system.pci_ids()), None, "PCI ids");
    let functions = worked("virtual functions", system.virtual_functions());
    assert_eq!(functions, 0, "virtual functions");
    for setting in [Setting::RpsCpus, Setting::RpsFlowCnt] {
        let right = worked("steering", system.is_right(setting));
        assert!(right, "{setting:?}: expected 0 on a new interface");
    }
    let release = worked("kernel release", system.kernel_release());
    assert!(
        release.starts_with(|first: char| first.is_ascii_digit()),
        "kernel release: expected a version, got {release:?}"
    );
    let text = worked("os-release", system.os_release());
    assert!(!text.is_empty(), "os-release: expected text, got none");
}

/// Verifies: TOR-CAPAG-035 (holds), TOR-CAPAG-036 (holds)
#[test]
#[ignore = "needs a network namespace: tools/test-recorder-netns.sh"]
fn the_boot_and_the_raw_clock_are_those_of_the_kernel() {
    assert_own_namespace();
    let mut system = system();
    let boot = worked("boot id", system.boot_id());
    let text = fs::read_to_string("/proc/sys/kernel/random/boot_id").unwrap();
    assert_eq!(boot.to_string(), text.trim_end());
    let before_ns = clock_ns(libc::CLOCK_MONOTONIC_RAW);
    let raw_ns = worked("raw clock", system.raw_ns());
    let after_ns = clock_ns(libc::CLOCK_MONOTONIC_RAW);
    assert!(
        (before_ns..=after_ns).contains(&raw_ns),
        "{raw_ns} is not from {before_ns} to {after_ns}"
    );
}

/// The tests are the superuser of their namespace, so nothing but the storage stands against the file.
///
/// Verifies: TOR-CAPAG-033 (fails), TOR-CAPAG-024 (fails)
#[test]
#[ignore = "needs a network namespace: tools/test-recorder-netns.sh"]
fn a_read_only_storage_refuses_the_output_file_at_the_look() {
    assert_own_namespace();
    let folder = tempfile::tempdir().unwrap();
    let at = folder.path().display();
    run_program("mount", &format!("-t tmpfs -o ro tmpfs {at}"));
    let mut output = OutputFile::new(&folder.path().join("x1.pcapng"));
    let answers = [output.look(), output.create()];
    run_program("umount", &at.to_string());
    for answer in answers {
        let errno = answer.map_err(|error| error.raw_os_error());
        assert_eq!(errno, Err(Some(libc::EROFS)), "a read-only storage");
    }
}

/// The mode of the folder alone does not refuse: its superuser makes a file in it all the same.
///
/// Verifies: TOR-CAPAG-033 (holds)
#[test]
#[ignore = "needs a network namespace: tools/test-recorder-netns.sh"]
fn a_folder_that_the_rights_of_the_program_open_is_let_pass() {
    assert_own_namespace();
    let folder = tempfile::tempdir().unwrap();
    let closed = fs::Permissions::from_mode(0o555);
    fs::set_permissions(folder.path(), closed).unwrap();
    let mut output = OutputFile::new(&folder.path().join("x1.pcapng"));
    output.look().expect("look in a folder of mode 0555");
    output.create().expect("a file in a folder of mode 0555");
}
