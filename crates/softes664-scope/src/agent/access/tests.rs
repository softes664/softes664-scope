// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! What the agent may not do, with cards made of files and the text of a process's state.

use std::os::unix::fs::{MetadataExt, PermissionsExt};

use softes664_capture_agent::sysfs::{Steering, Sysfs};

use super::*;
use crate::test_data::recordable_card;

/// A folder with the interface `cap0` where both the agent (`sys` of the folder is its sysfs root)
/// and the recorder (the folder is its root) find it.
struct Host(tempfile::TempDir);

impl Host {
    fn new() -> Self {
        let host = Self(tempfile::tempdir().unwrap());
        fs::write(host.recorder(), "").unwrap();
        fs::set_permissions(host.recorder(), fs::Permissions::from_mode(0o755)).unwrap();
        recordable_card(&ports::dir(&host.sysfs(), "cap0"));
        host.steer("rx-0", "rps_cpus", "00000000,00000000\n");
        host.steer("rx-0", "rps_flow_cnt", "0\n");
        host
    }

    fn sysfs(&self) -> PathBuf {
        self.0.path().join("sys")
    }

    fn recorder(&self) -> PathBuf {
        self.0.path().join("recorder")
    }

    /// Gives the file `setting` of `queue` the text `text`; its path.
    fn steer(&self, queue: &str, setting: &str, text: &str) -> PathBuf {
        let dir = ports::dir(&self.sysfs(), "cap0").join("queues").join(queue);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join(setting);
        fs::write(&path, text).unwrap();
        path
    }

    /// What is denied with the ports `names`.
    fn denied(&self, names: &[&str]) -> Vec<String> {
        let mut text = format!(
            "sysfs = '{}'\nrecorder = '{}'\n",
            self.sysfs().display(),
            self.recorder().display()
        );
        for n in names {
            let port = format!("[[port]]\nname = '{n}'\nend_system = '{n}'\nnetwork = 'A'\n");
            text.push_str(&port);
        }
        denied(&super::super::config::parse(&text).unwrap())
    }
}

/// Takes every right to write away from the file at `path`; false when that means nothing, since
/// the tests run as root, which is said.
fn lock(path: &Path) -> bool {
    take_away(path, 0o444)
}

/// Leaves of the rights to the file at `path` those of `mode`; false as for [`lock`].
fn take_away(path: &Path, mode: u32) -> bool {
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    let counts = fs::metadata(path).unwrap().uid() != 0;
    if !counts {
        eprintln!("skipped: root may use {} without a right", path.display());
    }
    counts
}

#[test]
fn a_good_card_is_denied_nothing() {
    assert_eq!(Host::new().denied(&["cap0"]), [""; 0]);
}

/// The rights as Linux shows them: 13 is `CAP_NET_RAW`, 12 is `CAP_NET_ADMIN`.
#[test]
fn missing_rights_are_one_line() {
    let real = Path::new("/sys");
    let status = |mask: &str| format!("Name:\tx\nCapPrm:\t0000000000003000\nCapEff:\t{mask}\n");
    for (mask, words) in [
        ("0000000000003000", None),
        ("000001ffffffffff", None),
        ("0000000000001000", Some("the right CAP_NET_RAW is missing")),
        (
            "0000000000002000",
            Some("the right CAP_NET_ADMIN is missing"),
        ),
        (
            "0000000000000000",
            Some("the rights CAP_NET_RAW and CAP_NET_ADMIN are missing"),
        ),
    ] {
        assert_eq!(missing_rights(real, &status(mask)).as_deref(), words);
        // Cards made of files need no right.
        assert_eq!(missing_rights(Path::new("/tmp/sys"), &status(mask)), None);
    }
    for text in ["", "CapEff:\tjunk\n"] {
        let why = missing_rights(real, text).unwrap();
        assert!(why.contains(STATUS), "{why}");
    }
}

#[test]
fn a_clock_that_cannot_be_opened_is_told() {
    let host = Host::new();
    let device = host.sysfs().join("dev/ptp0");
    let start = "port cap0: its clock cannot be read: ";
    if take_away(&device, 0o000) {
        let lines = host.denied(&["cap0"]);
        assert_eq!(lines.len(), 1, "{lines:?}");
        let words = format!("{start}{}: Permission denied", device.display());
        assert!(lines[0].starts_with(&words), "{lines:?}");
    }
    fs::remove_file(&device).unwrap();
    let lines = host.denied(&["cap0"]);
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].starts_with(&format!("{start}{}: ", device.display())));
    // A card without a clock.
    let clocks = ports::dir(&host.sysfs(), "cap0").join("device/ptp");
    fs::remove_dir_all(&clocks).unwrap();
    let lines = host.denied(&["cap0"]);
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].starts_with(&format!("{start}{}: ", clocks.display())));
}

/// The rights of others to run the recorder are not those of the agent. One that nobody may run, or
/// that is not there, is a fault of the configuration and not told here.
#[test]
fn a_recorder_that_the_agent_may_not_run_is_told() {
    let host = Host::new();
    if take_away(&host.recorder(), 0o611) {
        let words = format!(
            "the agent may not run the recorder {}: Permission denied",
            host.recorder().display()
        );
        let lines = host.denied(&["cap0"]);
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert!(lines[0].starts_with(&words), "{lines:?}");
    }
    take_away(&host.recorder(), 0o644);
    assert_eq!(host.denied(&["cap0"]), [""; 0]);
    fs::remove_file(host.recorder()).unwrap();
    assert_eq!(host.denied(&["cap0"]), [""; 0]);
}

/// Steering that the recorder can switch off is no fault; the look changes nothing.
#[test]
fn steering_counts_when_it_cannot_be_changed() {
    let host = Host::new();
    for (setting, on, off) in [
        ("rps_cpus", "00000000,0000000f\n", "00000000,00000000\n"),
        ("rps_flow_cnt", "4096\n", "0\n"),
    ] {
        let path = host.steer("rx-0", setting, on);
        assert_eq!(host.denied(&["cap0"]), [""; 0], "{setting}");
        assert_eq!(fs::read_to_string(&path).unwrap(), on);
        if lock(&path) {
            let words = format!(
                "port cap0: {setting} of its first receive queue is not 0 and cannot be changed: {}",
                path.display()
            );
            assert_eq!(host.denied(&["cap0"]), [words]);
        }
        assert_eq!(fs::read_to_string(&path).unwrap(), on);
        fs::remove_file(&path).unwrap();
        lock(&host.steer("rx-0", setting, off));
        assert_eq!(host.denied(&["cap0"]), [""; 0], "{setting} is 0");
    }
}

/// Only the first queue counts: the others go away when the recorder sets one queue.
#[test]
fn steering_of_another_queue_does_not_count() {
    let host = Host::new();
    lock(&host.steer("rx-1", "rps_cpus", "f\n"));
    lock(&host.steer("rx-1", "rps_flow_cnt", "64\n"));
    assert_eq!(steered(&host.sysfs(), "cap0"), []);
    assert_eq!(host.denied(&["cap0"]), [""; 0]);
}

/// The texts are judged as the recorder judges them; what it refuses to judge is left to it.
#[test]
fn steering_is_judged_as_the_recorder_does() {
    let host = Host::new();
    let recorder = Sysfs::new(host.0.path(), "cap0");
    for (setting, steering, texts) in [
        (
            "rps_cpus",
            Steering::Cpus,
            &[
                "0\n",
                "00,00000000\n",
                "f\n",
                "00,00000001\n",
                "",
                "0x1\n",
                "000000001\n",
                "0,\n",
            ][..],
        ),
        (
            "rps_flow_cnt",
            Steering::Flows,
            &["0\n", "00\n", "1\n", "32768\n", "", "-1\n", "f\n", "0,0\n"],
        ),
    ] {
        for text in texts {
            host.steer("rx-0", setting, text);
            let on = steered(&host.sysfs(), "cap0")
                .iter()
                .any(|s| s.setting == setting);
            let is_off = recorder.steering_is_off(steering).unwrap_or(true);
            assert_eq!(on, !is_off, "{setting} {text:?}");
        }
        host.steer("rx-0", setting, "0\n");
    }
}

/// Every fault of every port at once; a card that is not there has none.
#[test]
fn everything_denied_is_told_at_once() {
    let host = Host::new();
    let other = ports::dir(&host.sysfs(), "cap1");
    recordable_card(&other);
    fs::remove_dir_all(other.join("device/ptp")).unwrap();
    let locked = lock(&host.steer("rx-0", "rps_cpus", "1\n"));
    let lines = host.denied(&["cap0", "gone", "cap1"]);
    assert_eq!(lines.len(), 1 + usize::from(locked), "{lines:?}");
    assert!(lines.last().unwrap().starts_with("port cap1: its clock "));
    if locked {
        assert!(lines[0].starts_with("port cap0: rps_cpus "), "{lines:?}");
    }
    assert_eq!(host.denied(&["gone"]), [""; 0]);
}
