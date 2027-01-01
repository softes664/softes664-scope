// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! What is judged of the ports, the recorder and its configuration file, with cards made of files.

use std::fs::{self, Permissions};
use std::num::NonZeroU32;
use std::os::unix::fs::MetadataExt as _;

use softes664_capture_agent::config::Sending;

use super::super::ports::Port;
use super::*;
use crate::remote::proto::Network;
use crate::test_data::{CARD, pci_card, recordable_card, recorder_line};

/// The card of [`CARD`] with another device id.
const OTHER_CARD: (&str, &str) = ("8086", "1516");

/// A driver that the recorder does not know, and a card of it.
const OTHER_DRIVER: &str = "e1000e";
const ITS_CARD: (&str, &str) = ("8086", "10d3");

/// The recorder's configuration file that the packaging gives.
const PACKAGED: &[u8] = include_bytes!("../../../../../packaging/capture-recorder.conf");

/// A folder with the ports `cap0` and `cap1`, whose cards the recorder can record with, the recorder
/// and its configuration file.
struct Host {
    _dir: tempfile::TempDir,
    file: FileConfig,
}

impl Host {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let path = |name: &str| dir.path().join(name);
        fs::write(path("recorder"), b"").unwrap();
        fs::set_permissions(path("recorder"), Permissions::from_mode(0o755)).unwrap();
        fs::write(path("recorder.conf"), recorder_line(CARD, "adapter")).unwrap();
        let port = |name: &str, network| Port {
            name: name.into(),
            end_system: "es-1".into(),
            network,
        };
        let file = FileConfig {
            socket: path("agent.sock"),
            data_dir: path("home"),
            recorder: path("recorder"),
            recorder_config: path("recorder.conf"),
            sysfs: path("sys"),
            sender_run: path("sender"),
            max_capture_mb: NonZeroU32::MIN,
            ports: vec![port("cap0", Network::A), port("cap1", Network::B)],
        };
        let host = Self { _dir: dir, file };
        for port in ["cap0", "cap1"] {
            recordable_card(&host.port(port));
        }
        host
    }

    /// The folder of `port` in sysfs.
    fn port(&self, port: &str) -> PathBuf {
        ports::dir(&self.file.sysfs, port)
    }

    /// The lines of its faults.
    fn lines(&self) -> Vec<String> {
        faults(&self.file).iter().map(Fault::to_string).collect()
    }

    /// Takes the card of `port` away.
    fn take(&self, port: &str) {
        fs::remove_dir_all(self.port(port)).unwrap();
    }
}

/// Of a card with the driver [`OTHER_DRIVER`] on `port`.
fn not_supported(port: &str) -> String {
    format!(
        "port {port}: this network card is not supported (8086:10d3): its driver is \
         {OTHER_DRIVER}, the recorder needs {}",
        KnownDriver::names()
    )
}

/// Every known driver counts, asked of the recorder: no name of one is written here.
#[test]
fn cards_of_a_known_driver_with_their_line_have_no_fault() {
    let host = Host::new();
    for driver in KnownDriver::ALL {
        pci_card(&host.port("cap0"), driver.name(), CARD);
        assert_eq!(host.lines(), [""; 0], "{driver:?}");
    }
}

#[test]
fn a_card_of_another_driver_is_not_supported() {
    let host = Host::new();
    pci_card(&host.port("cap0"), OTHER_DRIVER, ITS_CARD);
    assert_eq!(host.lines(), [not_supported("cap0")]);

    fs::remove_file(host.port("cap0").join("device/driver")).unwrap();
    let words =
        not_supported("cap0").replace(&format!("its driver is {OTHER_DRIVER}"), "it has no driver");
    assert_eq!(host.lines(), [words]);
}

/// A line for the stamps of the kernel is none for those of the card.
#[test]
fn a_card_without_a_line_is_named_with_the_file() {
    let host = Host::new();
    pci_card(&host.port("cap1"), KnownDriver::ALL[0].name(), OTHER_CARD);
    let words = format!(
        "port cap1: this network card is not set up for recording: card 8086:1516 has no line for \
         mode adapter in {}",
        host.file.recorder_config.display()
    );
    let line = recorder_line(CARD, "adapter");
    for more in [String::new(), recorder_line(OTHER_CARD, "host")] {
        fs::write(&host.file.recorder_config, line.clone() + &more).unwrap();
        assert_eq!(host.lines(), [words.as_str()], "{more}");
    }
    let both = line + &recorder_line(OTHER_CARD, "adapter");
    fs::write(&host.file.recorder_config, both).unwrap();
    assert_eq!(host.lines(), [""; 0]);
}

#[test]
fn an_interface_without_a_pci_card_is_told() {
    let host = Host::new();
    let device = host.port("cap0").join("device");
    fs::remove_file(device.join("subsystem")).unwrap();
    std::os::unix::fs::symlink("/sys/bus/usb", device.join("subsystem")).unwrap();
    let words = ["port cap0: this is no PCI network card"];
    assert_eq!(host.lines(), words);
    // As of a virtual interface.
    fs::remove_dir_all(device).unwrap();
    assert_eq!(host.lines(), words);
}

#[test]
fn a_card_whose_ids_cannot_be_read_is_told() {
    let host = Host::new();
    let vendor = host.port("cap0").join("device/vendor");
    let start = format!(
        "port cap0: this network card cannot be identified: {}: ",
        vendor.display()
    );
    for text in ["8086\n", "0x80\n", "0x+086\n", ""] {
        fs::write(&vendor, text).unwrap();
        let lines = host.lines();
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert!(lines[0].starts_with(&start), "{text:?}: {lines:?}");
    }
}

#[test]
fn a_missing_recorder_is_told_once() {
    let host = Host::new();
    let recorder = &host.file.recorder;
    let words = format!("the recorder is not there: {}", recorder.display());
    fs::remove_file(recorder).unwrap();
    assert_eq!(host.lines(), [words.as_str()]);
    fs::create_dir(recorder).unwrap();
    assert_eq!(host.lines(), [words], "a folder is no program");
}

/// A copy without its right to be run would refuse every start.
#[test]
fn a_recorder_that_nobody_may_run_is_told() {
    let host = Host::new();
    let recorder = &host.file.recorder;
    fs::set_permissions(recorder, Permissions::from_mode(0o644)).unwrap();
    let words = format!("the recorder is not executable: {}", recorder.display());
    assert_eq!(host.lines(), [words]);
}

/// A folder that may not be entered: whether the recorder is there is not known, and not claimed.
#[test]
fn a_recorder_in_a_closed_folder_is_not_called_missing() {
    let mut host = Host::new();
    let folder = host.file.data_dir.join("closed");
    fs::create_dir_all(&folder).unwrap();
    host.file.recorder = folder.join("recorder");
    fs::set_permissions(&folder, Permissions::from_mode(0o000)).unwrap();
    if fs::metadata(&folder).unwrap().uid() == 0 {
        eprintln!(
            "skipped: root may enter {} without a right",
            folder.display()
        );
        return;
    }
    let words = format!(
        "the recorder cannot be looked at: {}: Permission denied",
        host.file.recorder.display()
    );
    let lines = host.lines();
    // so that the folder can be removed
    fs::set_permissions(&folder, Permissions::from_mode(0o700)).unwrap();
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].starts_with(&words), "{lines:?}");
}

/// The recorder's own words follow the file, once for all ports.
#[test]
fn an_unusable_configuration_file_is_told_in_the_recorders_words() {
    let host = Host::new();
    let config = &host.file.recorder_config;
    let words = || {
        let why = RecorderConfig::read(config).unwrap_err();
        format!("{}: {why}", config.display())
    };
    fs::write(config, recorder_line(CARD, "adapter") + "junk\n").unwrap();
    assert!(words().contains("line 2"), "{}", words());
    assert_eq!(host.lines(), [words()]);
    fs::remove_file(config).unwrap();
    assert_eq!(host.lines(), [words()]);
}

/// All at once, in the order of the file; a good port is not named. Without a usable configuration
/// file the ports are judged by the rest alone.
#[test]
fn every_fault_is_named_at_once() {
    let mut host = Host::new();
    pci_card(&host.port("cap0"), OTHER_DRIVER, ITS_CARD);
    pci_card(&host.port("cap1"), KnownDriver::ALL[0].name(), OTHER_CARD);
    let good = Port {
        name: "good".into(),
        end_system: "es-2".into(),
        network: Network::A,
    };
    host.file.ports.insert(1, good);
    recordable_card(&host.port("good"));
    let lines = host.lines();
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert_eq!(lines[0], not_supported("cap0"));
    assert!(lines[1].starts_with("port cap1: "), "{lines:?}");

    fs::remove_file(&host.file.recorder).unwrap();
    fs::write(&host.file.recorder_config, "junk\n").unwrap();
    let lines = host.lines();
    assert_eq!(lines.len(), 3, "{lines:?}");
    assert_eq!(lines[0], not_supported("cap0"));
    assert!(lines[1].contains("the recorder is not there"), "{lines:?}");
    let config = host.file.recorder_config.display().to_string();
    assert!(lines[2].starts_with(&config), "{lines:?}");
}

/// A card that is not there is not judged; with none there, neither is the recorder.
#[test]
fn a_card_that_is_not_there_is_not_judged() {
    let host = Host::new();
    host.take("cap0");
    assert_eq!(host.lines(), [""; 0]);
    pci_card(&host.port("cap1"), OTHER_DRIVER, ITS_CARD);
    assert_eq!(host.lines(), [not_supported("cap1")]);
    fs::remove_file(&host.file.recorder).unwrap();
    fs::remove_file(&host.file.recorder_config).unwrap();
    assert_eq!(host.lines().len(), 3);
    host.take("cap1");
    assert_eq!(host.lines(), [""; 0]);
}

/// A card that is off or has no link is judged like any other, and neither is a fault.
#[test]
fn a_card_that_is_off_or_without_a_link_is_judged() {
    let host = Host::new();
    let port = host.port("cap0");
    for (flags, operstate) in [("0x1002", "down"), ("0x1003", "down")] {
        fs::write(port.join("flags"), flags).unwrap();
        fs::write(port.join("operstate"), operstate).unwrap();
        recordable_card(&port);
        assert_eq!(host.lines(), [""; 0], "{flags} {operstate}");
        pci_card(&port, OTHER_DRIVER, ITS_CARD);
        assert_eq!(host.lines(), [not_supported("cap0")], "{flags}");
    }
}

/// The recorder reads the packaged configuration file and finds in it every model of card that was
/// checked with it: the I350, the I340 and the I210. The I210 is the one that was tried for sending.
#[test]
fn the_packaged_recorder_configuration_has_a_line_for_each_checked_card() {
    let config = RecorderConfig::decode(PACKAGED).unwrap();
    for card in ["8086:1521", "8086:150e", "8086:1533"] {
        assert!(config.line_of(card, Mode::Adapter).is_some(), "{card}");
    }
    let sending = ["8086:1521", "8086:150e", "8086:1533"].map(|card| config.sending_of(card));
    assert_eq!(sending, [None, None, Some(Sending::LaunchTime)]);
}
