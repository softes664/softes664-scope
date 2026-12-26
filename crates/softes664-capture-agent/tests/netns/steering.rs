// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The packet steering of the receive queues, which only the superuser of the host may write: the
//! kernel asks for the right outside every user namespace (`store_rps_map`).

use std::path::PathBuf;

use softes664_capture_agent::driver::KnownDriver;
use softes664_capture_agent::system::Setting;

use super::*;

/// The settings, their files and a value that is not 0.
const STEERING: [(Setting, &str, &str); 2] = [
    (Setting::RpsCpus, "rps_cpus", "1"),
    (Setting::RpsFlowCnt, "rps_flow_cnt", "32"),
];

/// The file `name` of every receive queue of the interface.
fn queue_files(name: &str) -> Vec<PathBuf> {
    let queues = format!("/sys/class/net/{OWN}/queues");
    let mut files: Vec<PathBuf> = fs::read_dir(&queues)
        .unwrap_or_else(|error| panic!("read of {queues}: {error}"))
        .map(|queue| queue.expect("entry of queues").path())
        .filter(|queue| {
            queue
                .file_name()
                .unwrap()
                .as_encoded_bytes()
                .starts_with(b"rx-")
        })
        .map(|queue| queue.join(name))
        .collect();
    files.sort();
    assert!(!files.is_empty(), "{queues}: expected a receive queue");
    files
}

/// Whether each of `files` holds something else than zeros.
fn on(files: &[PathBuf]) -> Vec<bool> {
    let is_on = |file: &PathBuf| {
        let text = fs::read_to_string(file)
            .unwrap_or_else(|error| panic!("read of {}: {error}", file.display()));
        text.trim().bytes().any(|byte| !matches!(byte, b'0' | b','))
    };
    files.iter().map(is_on).collect()
}

/// The script has made the interface and set both files of its queue as the superuser; this runs
/// in a user namespace below, without that right.
mod refusal {
    use super::*;

    /// Verifies: TOR-CAPAG-017 (fails)
    #[test]
    #[ignore = "needs the superuser of the host: tools/test-recorder-netns.sh"]
    fn steering_is_found_and_its_change_refused_without_the_right() {
        assert_own_namespace();
        let mut system = system();
        for (setting, name, _) in STEERING {
            let files = queue_files(name);
            assert!(
                on(&files).contains(&true),
                "{name}: expected the value the script has set"
            );
            let right = worked("read of the steering", system.is_right(setting));
            assert!(!right, "{name} not 0: expected it to be found wrong");
            assert_errno(name, system.correct(KnownDriver::Igb, setting), libc::EPERM);
            assert!(on(&files).contains(&true), "{name}: expected no change");
        }
    }
}

/// As the superuser.
mod change {
    use super::*;

    /// Verifies: TOR-CAPAG-017 (holds)
    #[test]
    #[ignore = "needs the superuser of the host: tools/test-recorder-netns.sh"]
    fn steering_of_the_last_queue_alone_is_switched_off() {
        let _pair = Pair::with("numrxqueues 2 numtxqueues 2");
        let mut system = system();
        for (setting, name, value) in STEERING {
            let files = queue_files(name);
            let last = files.last().unwrap();
            fs::write(last, value)
                .unwrap_or_else(|error| panic!("write of {}: {error}", last.display()));
            assert_eq!(on(&files).last(), Some(&true), "{name} after the write");
            let right = worked("read of the steering", system.is_right(setting));
            assert!(!right, "{name} {value}: expected it to be found wrong");
            worked(
                "change of the steering",
                system.correct(KnownDriver::Igb, setting),
            );
            assert!(!on(&files).contains(&true), "{name}: expected 0 everywhere");
            let right = worked("read of the steering", system.is_right(setting));
            assert!(right, "{name} 0: expected it to be found right");
        }
    }
}
