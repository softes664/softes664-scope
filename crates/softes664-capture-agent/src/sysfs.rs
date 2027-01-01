// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! What the files of the system say of the interface, its card and the system: `/sys/class/net`,
//! `/proc/sys/kernel/osrelease`, `/proc/sys/kernel/random/boot_id` and `/etc/os-release`
//! (TOR-CAPAG-007, 011, 014, 017, 021, 027, 028, 035).
//!
//! Input: the root of the file system and the name of the interface. Output: the PCI ids, the number
//! of virtual functions, the packet steering, the loss count and the carrier, the two release
//! texts, the boot id. A file that cannot be read or holds something else is an error that names it.
//!
//! The files of the loss count and the carrier stay open: once the interface is gone every read of
//! them is an error, also when another one has its name.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use crate::ends::OsError;
use crate::environment::BootId;
use crate::sys::again;
use crate::system::{PCI_ID_DIGITS, PciIds};

/// The most a file with one number holds: 20 digits and the end of the line.
const NUMBER_BYTES: usize = 32;
/// The digits of one group of a mask of processors, 32 bits, as `show_rps_map` of
/// `net/core/net-sysfs.c` prints it (`%*pb`).
const MASK_GROUP_DIGITS: usize = 8;

/// A setting that spreads the frames of a queue over processors, a file in each receive queue
/// (TOR-CAPAG-017).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Steering {
    /// `rps_cpus`, a mask of processors.
    Cpus,
    /// `rps_flow_cnt`, a number of flows.
    Flows,
}

impl Steering {
    /// The name of its file.
    fn file(self) -> &'static str {
        match self {
            Steering::Cpus => "rps_cpus",
            Steering::Flows => "rps_flow_cnt",
        }
    }

    /// Whether the text of its file means that nothing is steered; `None` when it is no such text.
    ///
    /// Implements: TOR-CAPAG-017
    fn is_off(self, text: &str) -> Option<bool> {
        let text = text.strip_suffix('\n').unwrap_or(text);
        match self {
            Steering::Cpus => {
                let group = |group: &str| {
                    (1..=MASK_GROUP_DIGITS).contains(&group.len())
                        && group.bytes().all(|digit| digit.is_ascii_hexdigit())
                };
                text.split(',')
                    .all(group)
                    .then(|| text.bytes().all(|byte| matches!(byte, b'0' | b',')))
            }
            Steering::Flows => number::<u64>(text).map(|count| count == 0),
        }
    }
}

/// The number that `text` is, decimal digits and at most the end of a line.
fn number<T: FromStr>(text: &str) -> Option<T> {
    let digits = text.strip_suffix('\n').unwrap_or(text);
    // `from_str` would take a sign.
    let is_number = digits.bytes().all(|byte| byte.is_ascii_digit());
    is_number.then(|| digits.parse().ok()).flatten()
}

/// The PCI id that `text` is, as `/sys` prints it: `0x8086`.
///
/// Implements: TOR-CAPAG-007
fn pci_id(text: &str) -> Option<u16> {
    let digits = text.strip_suffix('\n')?.strip_prefix("0x")?;
    let is_id =
        digits.len() == PCI_ID_DIGITS && digits.bytes().all(|digit| digit.is_ascii_hexdigit());
    is_id
        .then(|| u16::from_str_radix(digits, 16).ok())
        .flatten()
}

/// The error of a file that holds something else than it should.
#[expect(
    clippy::unnecessary_debug_formatting,
    reason = "the quotes and escapes show where it ends and what is no UTF-8"
)]
fn wrong(path: &Path, text: &str) -> OsError {
    OsError {
        what: format!("read of {path:?}"),
        why: format!("it holds {text:?}"),
    }
}

/// The failure of a read of the file at `path`.
fn unread(path: &Path, error: &io::Error) -> OsError {
    OsError::of_file("read of", path, error)
}

/// The text of the file at `path`.
fn text(path: &Path) -> Result<String, OsError> {
    fs::read_to_string(path).map_err(|error| unread(path, &error))
}

/// The files of the system for one interface.
#[derive(Debug)]
pub struct Sysfs {
    root: PathBuf,
    interface: PathBuf,
}

impl Sysfs {
    /// The files below `root` (`/`) for the interface `name`.
    #[must_use]
    pub fn new(root: &Path, name: &str) -> Sysfs {
        Sysfs {
            root: root.to_owned(),
            interface: root.join("sys/class/net").join(name),
        }
    }

    /// The PCI ids of the interface; `None` when it has no device or one of another bus.
    ///
    /// # Errors
    /// The files cannot be read or hold no id.
    ///
    /// Implements: TOR-CAPAG-007
    pub fn pci_ids(&self) -> Result<Option<PciIds>, OsError> {
        let subsystem = self.interface.join("device/subsystem");
        match fs::read_link(&subsystem) {
            Ok(bus) if bus.file_name().is_some_and(|bus| bus == "pci") => {}
            Ok(_) => return Ok(None),
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(unread(&subsystem, &error)),
        }
        let id = |file| {
            let path = self.interface.join(file);
            let text = text(&path)?;
            pci_id(&text).ok_or_else(|| wrong(&path, &text))
        };
        Ok(Some(PciIds {
            vendor: id("device/vendor")?,
            device: id("device/device")?,
        }))
    }

    /// The number of virtual functions of the card, 0 when it can have none.
    ///
    /// # Errors
    /// The file cannot be read or holds no number.
    ///
    /// Implements: TOR-CAPAG-011
    pub fn virtual_functions(&self) -> Result<u32, OsError> {
        let path = self.interface.join("device/sriov_numvfs");
        match fs::read_to_string(&path) {
            Ok(text) => number(&text).ok_or_else(|| wrong(&path, &text)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(0),
            Err(error) => Err(unread(&path, &error)),
        }
    }

    /// The files of `steering`, one for each receive queue, in the order of their names.
    ///
    /// Implements: TOR-CAPAG-017
    fn steering_files(&self, steering: Steering) -> Result<Vec<PathBuf>, OsError> {
        let queues = self.interface.join("queues");
        let failed = |error: io::Error| unread(&queues, &error);
        let mut files = Vec::new();
        for queue in fs::read_dir(&queues).map_err(failed)? {
            let queue = queue.map_err(failed)?;
            if queue.file_name().as_encoded_bytes().starts_with(b"rx-") {
                files.push(queue.path().join(steering.file()));
            }
        }
        if files.is_empty() {
            return Err(OsError::of_file(
                "read of",
                &queues,
                &io::Error::other("there is no receive queue"),
            ));
        }
        files.sort();
        Ok(files)
    }

    /// Whether the file at `path` says that nothing is steered.
    ///
    /// Implements: TOR-CAPAG-017
    fn is_off_in(path: &Path, steering: Steering) -> Result<bool, OsError> {
        let text = text(path)?;
        steering.is_off(&text).ok_or_else(|| wrong(path, &text))
    }

    /// Whether no receive queue has its frames spread by `steering`.
    ///
    /// # Errors
    /// There is no receive queue, or a file cannot be read or holds something else.
    ///
    /// Implements: TOR-CAPAG-017
    pub fn steering_is_off(&self, steering: Steering) -> Result<bool, OsError> {
        for path in self.steering_files(steering)? {
            if !Sysfs::is_off_in(&path, steering)? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Switches `steering` off in every receive queue that has it on.
    ///
    /// # Errors
    /// As [`Sysfs::steering_is_off`], or a file cannot be written.
    ///
    /// Implements: TOR-CAPAG-017
    pub fn switch_steering_off(&self, steering: Steering) -> Result<(), OsError> {
        for path in self.steering_files(steering)? {
            if !Sysfs::is_off_in(&path, steering)? {
                OpenOptions::new()
                    .write(true)
                    .truncate(true)
                    .open(&path)
                    .and_then(|mut file| file.write_all(b"0"))
                    .map_err(|error| OsError::of_file("write of", &path, &error))?;
            }
        }
        Ok(())
    }

    /// Opens the files of the loss count and the carrier.
    ///
    /// # Errors
    /// One cannot be opened.
    ///
    /// Implements: TOR-CAPAG-027
    pub fn open_link(&self) -> Result<LinkFiles, OsError> {
        let open = |file| {
            let path = self.interface.join(file);
            match File::open(&path) {
                Ok(file) => Ok(NumberFile { file, path }),
                Err(error) => Err(OsError::of_file("open of", &path, &error)),
            }
        };
        Ok(LinkFiles {
            count: open("carrier_down_count")?,
            carrier: open("carrier")?,
        })
    }

    /// The bytes of `/etc/os-release`.
    ///
    /// # Errors
    /// It cannot be read.
    ///
    /// Implements: TOR-CAPAG-014
    pub fn os_release(&self) -> Result<Vec<u8>, OsError> {
        let path = self.root.join("etc/os-release");
        fs::read(&path).map_err(|error| unread(&path, &error))
    }

    /// The release of the kernel, which uname(2) gives as well.
    ///
    /// # Errors
    /// It cannot be read or is empty.
    ///
    /// Implements: TOR-CAPAG-014
    pub fn kernel_release(&self) -> Result<String, OsError> {
        let path = self.root.join("proc/sys/kernel/osrelease");
        let text = text(&path)?;
        let release = text.trim_end_matches('\n');
        if release.is_empty() {
            Err(wrong(&path, &text))
        } else {
            Ok(release.to_owned())
        }
    }

    /// The id of this boot of the host.
    ///
    /// # Errors
    /// It cannot be read or is none.
    ///
    /// Implements: TOR-CAPAG-035
    pub fn boot_id(&self) -> Result<BootId, OsError> {
        let path = self.root.join("proc/sys/kernel/random/boot_id");
        let text = text(&path)?;
        BootId::decode(&text).ok_or_else(|| wrong(&path, &text))
    }
}

/// An open file with one number that changes.
#[derive(Debug)]
struct NumberFile {
    file: File,
    path: PathBuf,
}

impl NumberFile {
    /// The number the file holds now: a read from its start asks the kernel again.
    fn read<T: FromStr>(&self) -> Result<T, OsError> {
        let mut bytes = [0; NUMBER_BYTES];
        let count = again(|| self.file.read_at(&mut bytes, 0))
            .map_err(|error| unread(&self.path, &error))?;
        let text = String::from_utf8_lossy(bytes.get(..count).unwrap_or_default());
        number(&text).ok_or_else(|| wrong(&self.path, &text))
    }
}

/// The open files of the loss count and the carrier.
#[derive(Debug)]
pub struct LinkFiles {
    count: NumberFile,
    carrier: NumberFile,
}

impl LinkFiles {
    /// The loss count, `carrier_down_count`.
    ///
    /// # Errors
    /// It cannot be read; so it is once the interface is gone.
    ///
    /// Implements: TOR-CAPAG-021, TOR-CAPAG-027
    pub fn count(&self) -> Result<u64, OsError> {
        self.count.read()
    }

    /// Whether the carrier is present.
    ///
    /// # Errors
    /// It cannot be read; so it is while the interface is down.
    ///
    /// Implements: TOR-CAPAG-021, TOR-CAPAG-028
    pub fn carrier(&self) -> Result<bool, OsError> {
        match self.carrier.read::<u8>()? {
            0 => Ok(false),
            1 => Ok(true),
            other => Err(wrong(&self.carrier.path, &other.to_string())),
        }
    }
}

#[cfg(test)]
mod tests;
