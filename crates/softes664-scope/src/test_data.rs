// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! What the tests of the binary give the agent: the stand-in card of a port, the configuration of
//! the capture recorder and a configuration table. The integration tests compile this file too.

use std::fs;
use std::os::unix::fs::symlink;
use std::path::Path;

use scope_core::table::H_SPEED;
use scope_file::blocks::{self, Tlv, meta_tag};
use softes664_capture_agent::driver::KnownDriver;

/// A stand-in card that negotiates its speed, up to 1000 Mb/s (`card` in a fake sysfs, see
/// `src/agent/speed.rs`), with every mode up to it supported and advertised.
pub const AUTO: &str = "autoneg=1 speed=1000 duplex=1 port=0 mdix=3 advertised=6f supported=6f";

/// The card of [`AUTO`] with the fixed speed `mbps`.
pub fn fixed(mbps: u32) -> String {
    AUTO.replace("autoneg=1 speed=1000", &format!("autoneg=0 speed={mbps}"))
}

/// The PCI ids of the card of [`recordable_card`].
pub const CARD: (&str, &str) = ("8086", "1521");

/// Makes the interface whose folder in a fake sysfs is `dir` one of a PCI card with the ids `ids`
/// (vendor and device) and the driver `driver`.
pub fn pci_card(dir: &Path, driver: &str, ids: (&str, &str)) {
    let device = dir.join("device");
    fs::create_dir_all(&device).expect("the folder of the card");
    for (link, to) in [
        ("subsystem", "/sys/bus/pci".to_owned()),
        ("driver", format!("/sys/bus/pci/drivers/{driver}")),
    ] {
        let _ = fs::remove_file(device.join(link));
        symlink(to, device.join(link)).expect(link);
    }
    for (file, id) in [("vendor", ids.0), ("device", ids.1)] {
        fs::write(device.join(file), format!("0x{id}\n")).expect(file);
    }
}

/// [`pci_card`] for a card that the capture recorder can record with, with the configuration of
/// [`recorder_keys`]: `dir` is `class/net/PORT` of the fake sysfs. Its clock is `ptp0`, a file that
/// opens and cannot be read as a clock.
pub fn recordable_card(dir: &Path) {
    pci_card(dir, KnownDriver::ALL[0].name(), CARD);
    fs::create_dir_all(dir.join("device/ptp/ptp0")).expect("the clock of the card");
    let devices = dir.ancestors().nth(3).expect("a sysfs root").join("dev");
    fs::create_dir_all(&devices).expect("the folder of the devices");
    fs::write(devices.join("ptp0"), "").expect("the device of the clock");
}

/// The line of a card with the PCI ids `ids` in the capture recorder's configuration file.
pub fn recorder_line(ids: (&str, &str), mode: &str) -> String {
    let (vendor, device) = ids;
    format!(
        "card={vendor}:{device} mode={mode} stamp_acc_ns=100 timebase_ppb=50000 evidence=test\n"
    )
}

/// Writes the capture recorder's configuration file `recorder.conf` with the line of [`CARD`] to
/// `dir`, and gives the keys of an `agent.toml` for it and for the recorder `program`.
pub fn recorder_keys(dir: &Path, program: &Path) -> String {
    let config = dir.join("recorder.conf");
    fs::write(&config, recorder_line(CARD, "adapter")).expect("recorder.conf");
    format!(
        "recorder = '{}'\nrecorder_config = '{}'\n",
        program.display(),
        config.display()
    )
}

/// The table `tx_100` with the link speed `mbps`.
pub fn table_of(mbps: u32) -> Vec<u8> {
    let mut bytes = include_bytes!("../../../tests/data/tx_100.table.bin").to_vec();
    bytes[H_SPEED..H_SPEED + 4].copy_from_slice(&mbps.to_be_bytes());
    bytes
}

/// The sample capture `sabre_tx100` with a tag 15 in its `meta` block that says that the computer
/// stamped the frames.
#[cfg_attr(
    not(feature = "gui"),
    allow(
        dead_code,
        reason = "without the viewer only the integration tests use it"
    )
)]
pub fn stamped_by_the_computer() -> Vec<u8> {
    let sample = include_bytes!("../../../tests/data/sabre_tx100.scope.pcapng");
    let len_at = |p: usize| {
        let len = sample[p + 4..p + 8].try_into().expect("four bytes");
        u32::from_le_bytes(len) as usize
    };
    let meta = len_at(0);
    let end = meta + len_at(meta);
    let (kind, mut tlvs) = blocks::parse(&sample[meta + 8..end - 4])
        .expect("a block")
        .expect("ours");
    assert_eq!(kind, blocks::KIND_META);
    tlvs.push(Tlv::new(meta_tag::STAMPS, [1]));
    let block = blocks::block(kind, &tlvs);
    [&sample[..meta], &block, &sample[end..]].concat()
}
