// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The files of the system, in a folder made by each test with the layout of `/sys`, `/proc` and
//! `/etc` (`Documentation/filesystems/sysfs.rst`, `net/core/net-sysfs.c`).

use std::os::unix::fs::{PermissionsExt, symlink};

use tempfile::TempDir;

use super::*;

/// A folder that stands for `/` with the interface `eth7`, a PCI card as igb shows it.
struct Root {
    folder: TempDir,
}

impl Root {
    /// The interface with nothing in its folder.
    fn bare() -> Root {
        let folder = tempfile::tempdir().unwrap();
        fs::create_dir_all(folder.path().join("sys/class/net/eth7")).unwrap();
        Root { folder }
    }

    /// The interface of an I350 with two receive queues, all steering off.
    fn igb() -> Root {
        let root = Root::bare();
        root.device("pci", "0x8086\n", "0x1521\n");
        root.write("device/sriov_numvfs", "0\n");
        for queue in ["rx-0", "rx-1", "tx-0"] {
            root.write(&format!("queues/{queue}/rps_cpus"), "00\n");
            root.write(&format!("queues/{queue}/rps_flow_cnt"), "0\n");
        }
        root.write("carrier_down_count", "3\n");
        root.write("carrier", "1\n");
        root
    }

    /// Gives the interface a device of the subsystem `subsystem`, a link as in `/sys`.
    fn device(&self, subsystem: &str, vendor: &str, device: &str) {
        self.write("device/vendor", vendor);
        self.write("device/device", device);
        let link = self.interface("device/subsystem");
        symlink(format!("../../../../bus/{subsystem}"), link).unwrap();
    }

    /// The path of `file` in the folder of the interface.
    fn interface(&self, file: &str) -> PathBuf {
        self.folder.path().join("sys/class/net/eth7").join(file)
    }

    fn write(&self, file: &str, text: &str) {
        let path = self.interface(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn text(&self, file: &str) -> String {
        fs::read_to_string(self.interface(file)).unwrap()
    }

    fn files(&self) -> Sysfs {
        Sysfs::new(self.folder.path(), "eth7")
    }
}

/// Verifies: TOR-CAPAG-007 (holds)
#[test]
fn the_card_is_named_by_the_pci_ids_of_its_device() {
    let ids = Root::igb().files().pci_ids().unwrap();
    assert_eq!(
        ids,
        Some(PciIds {
            vendor: 0x8086,
            device: 0x1521
        })
    );
}

/// Verifies: TOR-CAPAG-007 (fails)
#[test]
fn an_interface_without_a_device_or_with_one_of_another_bus_has_no_ids() {
    assert_eq!(Root::bare().files().pci_ids(), Ok(None));
    // A virtio device has a vendor and a device id of its own.
    let root = Root::bare();
    root.device("virtio", "0x1af4\n", "0x0001\n");
    assert_eq!(root.files().pci_ids(), Ok(None));
}

/// Verifies: TOR-CAPAG-007 (fails)
#[test]
fn an_id_of_another_form_is_an_error() {
    for id in [
        "",
        "\n",
        "8086\n",
        "0x808\n",
        "0x18086\n",
        "0x08086\n",
        "0x80g6\n",
        "0x+086\n",
    ] {
        let root = Root::bare();
        root.device("pci", id, "0x1521\n");
        root.files().pci_ids().unwrap_err();
    }
}

/// A file that is there and cannot be read is no interface without a card.
///
/// Verifies: TOR-CAPAG-007 (fails), TOR-CAPAG-011 (fails)
#[test]
fn a_file_of_the_device_that_cannot_be_read_is_an_error_that_names_it() {
    let folder_at = |root: &Root, file| {
        let path = root.interface(file);
        if let Ok(meta) = fs::symlink_metadata(&path) {
            assert!(!meta.is_dir());
            fs::remove_file(&path).unwrap();
        }
        fs::create_dir(&path).unwrap();
    };
    for file in ["device/subsystem", "device/vendor", "device/device"] {
        let root = Root::igb();
        folder_at(&root, file);
        let error = root.files().pci_ids().unwrap_err().to_string();
        assert!(error.contains(file), "{error}");
    }
    let root = Root::igb();
    folder_at(&root, "device/sriov_numvfs");
    let error = root.files().virtual_functions().unwrap_err().to_string();
    assert!(error.contains("sriov_numvfs"), "{error}");
}

/// Verifies: TOR-CAPAG-011 (holds)
#[test]
fn virtual_functions_are_counted_and_a_card_without_the_file_has_none() {
    let root = Root::igb();
    assert_eq!(root.files().virtual_functions(), Ok(0));
    root.write("device/sriov_numvfs", "1\n");
    assert_eq!(root.files().virtual_functions(), Ok(1));
    fs::remove_file(root.interface("device/sriov_numvfs")).unwrap();
    assert_eq!(root.files().virtual_functions(), Ok(0));
}

/// Verifies: TOR-CAPAG-011 (fails)
#[test]
fn a_count_that_is_no_number_is_an_error() {
    let root = Root::igb();
    for text in ["", "\n", "x\n", "-1\n", "+1\n", "1 2\n", "4294967296\n"] {
        root.write("device/sriov_numvfs", text);
        let error = root.files().virtual_functions().unwrap_err();
        assert!(error.to_string().contains("sriov_numvfs"), "{error}");
    }
}

/// Verifies: TOR-CAPAG-017 (holds)
#[test]
fn steering_is_off_when_every_queue_has_a_mask_and_a_count_of_nothing() {
    let root = Root::igb();
    for mask in [
        "0\n",
        "00\n",
        "00000000\n",
        "0,00000000\n",
        "000,00000000,00000000\n",
    ] {
        root.write("queues/rx-1/rps_cpus", mask);
        assert_eq!(
            root.files().steering_is_off(Steering::Cpus),
            Ok(true),
            "{mask:?}"
        );
    }
    assert_eq!(root.files().steering_is_off(Steering::Flows), Ok(true));
    // A transmit queue has no such file; one there would not count.
    root.write("queues/tx-0/rps_cpus", "ff\n");
    assert_eq!(root.files().steering_is_off(Steering::Cpus), Ok(true));
}

/// Verifies: TOR-CAPAG-017 (holds)
#[test]
fn a_mask_or_a_count_in_the_second_queue_alone_is_seen_and_switched_off() {
    for (steering, file, other, on) in [
        (Steering::Cpus, "rps_cpus", "rps_flow_cnt", "1\n"),
        (Steering::Cpus, "rps_cpus", "rps_flow_cnt", "1,00000000\n"),
        (Steering::Cpus, "rps_cpus", "rps_flow_cnt", "0,80000000\n"),
        (Steering::Flows, "rps_flow_cnt", "rps_cpus", "1\n"),
        (Steering::Flows, "rps_flow_cnt", "rps_cpus", "32768\n"),
    ] {
        let root = Root::igb();
        root.write(&format!("queues/rx-1/{file}"), on);
        root.write(&format!("queues/rx-1/{other}"), "0 as it was");
        assert_eq!(root.files().steering_is_off(steering), Ok(false), "{on:?}");
        root.files().switch_steering_off(steering).unwrap();
        assert_eq!(root.files().steering_is_off(steering), Ok(true), "{on:?}");
        // Only what differs is written: a write would leave a 0 without the end of its line.
        let first = format!("queues/rx-0/{file}");
        assert_eq!(root.text(&first), Root::igb().text(&first));
        assert_eq!(root.text(&format!("queues/rx-1/{other}")), "0 as it was");
    }
}

/// Verifies: TOR-CAPAG-017 (fails)
#[test]
fn a_mask_that_cannot_be_written_is_an_error_that_names_its_file() {
    let root = Root::igb();
    let file = root.interface("queues/rx-1/rps_cpus");
    if cfg!(target_os = "linux") {
        // A number that not even the superuser may write (`proc_sys_permission`).
        fs::remove_file(&file).unwrap();
        symlink("/proc/sys/kernel/cap_last_cap", &file).unwrap();
    } else {
        root.write("queues/rx-1/rps_cpus", "1\n");
        fs::set_permissions(&file, fs::Permissions::from_mode(0o444)).unwrap();
    }
    let before = fs::read_to_string(&file).unwrap();
    let error = root
        .files()
        .switch_steering_off(Steering::Cpus)
        .unwrap_err();
    assert!(error.to_string().contains("write of"), "{error}");
    assert!(error.to_string().contains("rx-1/rps_cpus"), "{error}");
    assert_eq!(fs::read_to_string(&file).unwrap(), before);
}

/// Verifies: TOR-CAPAG-017 (fails)
#[test]
fn steering_that_cannot_be_read_is_an_error() {
    // No queue at all, a queue without the file, a text that is no mask or count.
    Root::bare()
        .files()
        .steering_is_off(Steering::Cpus)
        .unwrap_err();
    Root::bare()
        .files()
        .switch_steering_off(Steering::Cpus)
        .unwrap_err();
    let root = Root::bare();
    root.write("queues/tx-0/rps_cpus", "0\n");
    root.files().steering_is_off(Steering::Cpus).unwrap_err();
    let root = Root::igb();
    fs::remove_file(root.interface("queues/rx-1/rps_cpus")).unwrap();
    root.files().steering_is_off(Steering::Cpus).unwrap_err();
    for (steering, file, text) in [
        (Steering::Cpus, "rps_cpus", "\n"),
        (Steering::Cpus, "rps_cpus", "0,,0\n"),
        (Steering::Cpus, "rps_cpus", "0x0\n"),
        (Steering::Cpus, "rps_cpus", "000000000\n"),
        (Steering::Flows, "rps_flow_cnt", "\n"),
        (Steering::Flows, "rps_flow_cnt", "none\n"),
    ] {
        let root = Root::igb();
        root.write(&format!("queues/rx-0/{file}"), text);
        root.files().steering_is_off(steering).unwrap_err();
        root.files().switch_steering_off(steering).unwrap_err();
    }
}

/// Verifies: TOR-CAPAG-027 (holds)
#[test]
fn the_loss_count_and_the_carrier_are_read_anew_each_time() {
    let root = Root::igb();
    let link = root.files().open_link().unwrap();
    assert_eq!((link.count(), link.carrier()), (Ok(3), Ok(true)));
    root.write("carrier_down_count", "4\n");
    root.write("carrier", "0\n");
    assert_eq!((link.count(), link.carrier()), (Ok(4), Ok(false)));
}

/// The files stay those of the interface they were opened for.
///
/// Verifies: TOR-CAPAG-021 (holds)
#[test]
fn a_file_put_in_the_place_of_the_loss_count_is_not_read() {
    let root = Root::igb();
    let link = root.files().open_link().unwrap();
    fs::remove_file(root.interface("carrier_down_count")).unwrap();
    root.write("carrier_down_count", "900\n");
    assert_eq!(link.count(), Ok(3));
}

/// Verifies: TOR-CAPAG-021 (fails)
#[test]
fn a_loss_count_or_a_carrier_that_cannot_be_read_is_an_error() {
    for (count, carrier) in [("", "1\n"), ("3\n", ""), ("three\n", "1\n"), ("3\n", "2\n")] {
        let root = Root::igb();
        root.write("carrier_down_count", count);
        root.write("carrier", carrier);
        let link = root.files().open_link().unwrap();
        assert!(
            link.count().is_err() || link.carrier().is_err(),
            "{count:?} {carrier:?}"
        );
    }
    for file in ["carrier_down_count", "carrier"] {
        let root = Root::igb();
        fs::remove_file(root.interface(file)).unwrap();
        let error = root.files().open_link().unwrap_err();
        assert!(error.to_string().contains(file), "{error}");
    }
    // The kernel answers a read of the carrier of an interface that is down with EINVAL; a folder
    // opens and cannot be read either.
    let root = Root::igb();
    fs::remove_file(root.interface("carrier")).unwrap();
    fs::create_dir(root.interface("carrier")).unwrap();
    let error = root.files().open_link().unwrap().carrier().unwrap_err();
    assert!(error.to_string().contains("carrier"), "{error}");
}

/// Verifies: TOR-CAPAG-014 (holds)
#[test]
fn the_system_is_named_by_its_release_file_and_its_kernel() {
    let root = Root::bare();
    let top = root.folder.path();
    fs::create_dir_all(top.join("proc/sys/kernel")).unwrap();
    fs::create_dir(top.join("etc")).unwrap();
    fs::write(top.join("proc/sys/kernel/osrelease"), "7.0.0-5-generic\n").unwrap();
    fs::write(top.join("etc/os-release"), b"NAME=\"\xFF\"\n").unwrap();
    assert_eq!(
        root.files().kernel_release().as_deref(),
        Ok("7.0.0-5-generic")
    );
    assert_eq!(root.files().os_release(), Ok(b"NAME=\"\xFF\"\n".to_vec()));
}

/// Verifies: TOR-CAPAG-035 (holds), TOR-CAPAG-035 (fails)
#[test]
fn the_boot_id_is_that_of_the_kernel_or_an_error_that_names_its_file() {
    const ID: &str = "0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0";
    let root = Root::bare();
    let error = root.files().boot_id().unwrap_err();
    assert!(error.to_string().contains("random/boot_id"), "{error}");
    let folder = root.folder.path().join("proc/sys/kernel/random");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("boot_id"), format!("{ID}\n")).unwrap();
    assert_eq!(root.files().boot_id().unwrap().to_string(), ID);
    fs::write(folder.join("boot_id"), "none\n").unwrap();
    let error = root.files().boot_id().unwrap_err();
    assert!(error.why.contains("none"), "{error}");
}

/// Verifies: TOR-CAPAG-014 (fails)
#[test]
fn a_release_file_that_cannot_be_read_is_an_error_that_names_it() {
    let root = Root::bare();
    let error = root.files().os_release().unwrap_err();
    assert!(error.to_string().contains("etc/os-release"), "{error}");
    root.files().kernel_release().unwrap_err();
    fs::create_dir_all(root.folder.path().join("proc/sys/kernel")).unwrap();
    fs::write(root.folder.path().join("proc/sys/kernel/osrelease"), "\n").unwrap();
    root.files().kernel_release().unwrap_err();
}
