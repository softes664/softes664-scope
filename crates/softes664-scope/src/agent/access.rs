// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! What the agent itself needs for the recorder to record on its ports: the rights of its process,
//! which the recorder inherits, among them that to run the recorder, the clock of each card, and
//! packet steering that is off or can be switched off. Looked at when the agent starts, never by
//! `agent --check`, which another user runs. Nothing is written.

use std::ffi::CString;
use std::fs::{self, OpenOptions};
use std::io;
use std::os::unix::ffi::OsStrExt as _;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};

use super::config::FileConfig;
use super::phc;
use super::ports::{self, DEFAULT_SYSFS};

/// The state of this process, with its rights.
const STATUS: &str = "/proc/self/status";

/// The rights the recorder needs, each with its number (`linux/capability.h`).
const RIGHTS: [(u32, &str); 2] = [(13, "CAP_NET_RAW"), (12, "CAP_NET_ADMIN")];

/// What the agent may not do, a line each, for the ports of `file` whose card is there now: its
/// rights first, then the recorder, then the ports in file order. Empty when no card is there.
pub fn denied(file: &FileConfig) -> Vec<String> {
    let there = file.there();
    if there.is_empty() {
        return Vec::new();
    }
    let status = fs::read_to_string(STATUS).unwrap_or_default();
    let mut lines: Vec<String> = missing_rights(&file.sysfs, &status).into_iter().collect();
    // one that is not there or that nobody may run is a fault of the configuration (`super::faults`)
    let recorder = &file.recorder;
    let is_program = |m: fs::Metadata| m.is_file() && m.permissions().mode() & 0o111 != 0;
    if recorder.metadata().is_ok_and(is_program)
        && let Err(why) = may_run(recorder)
    {
        lines.push(format!(
            "the agent may not run the recorder {}: {why}",
            recorder.display()
        ));
    }
    for name in there {
        if let Err(why) = phc::check(&file.sysfs, name) {
            lines.push(format!("port {name}: its clock cannot be read: {why}"));
        }
        lines.extend(
            steered(&file.sysfs, name)
                .into_iter()
                .filter(|s| !can_write(&s.path))
                .map(|s| {
                    format!(
                        "port {name}: {s} and cannot be changed: {}",
                        s.path.display()
                    )
                }),
        );
    }
    lines
}

/// One line for the [`RIGHTS`] that are missing among the effective ones in `status`, the text of
/// [`STATUS`]. They are looked at only for the real cards, those of the sysfs root
/// [`DEFAULT_SYSFS`].
fn missing_rights(sysfs: &Path, status: &str) -> Option<String> {
    if sysfs != Path::new(DEFAULT_SYSFS) {
        return None;
    }
    let effective = status
        .lines()
        .find_map(|line| line.strip_prefix("CapEff:"))
        .and_then(|mask| u64::from_str_radix(mask.trim(), 16).ok());
    let Some(effective) = effective else {
        return Some(format!(
            "the rights of the agent are not known: {STATUS} does not tell them"
        ));
    };
    let missing: Vec<&str> = RIGHTS
        .iter()
        .filter(|(number, _)| effective & (1 << number) == 0)
        .map(|(_, name)| *name)
        .collect();
    match missing.as_slice() {
        [] => None,
        [one] => Some(format!("the right {one} is missing")),
        more => Some(format!("the rights {} are missing", more.join(" and "))),
    }
}

/// A setting that spreads the frames of a port's first receive queue over processors.
#[derive(Debug, PartialEq, Eq)]
pub struct Steered {
    /// The name of its file.
    setting: &'static str,
    /// Its file.
    pub path: PathBuf,
}

impl std::fmt::Display for Steered {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} of its first receive queue is not 0", self.setting)
    }
}

/// The packet steering of the first receive queue of the interface `name` that is on. The other
/// queues do not count: the recorder sets one queue first, and they go away with it. A file that is
/// not there or holds no such value is left to the recorder, which refuses it.
pub fn steered(sysfs: &Path, name: &str) -> Vec<Steered> {
    let queue = ports::dir(sysfs, name).join("queues/rx-0");
    [
        ("rps_cpus", is_mask as fn(&str) -> bool),
        ("rps_flow_cnt", is_count),
    ]
    .into_iter()
    .filter_map(|(setting, is_value)| {
        let path = queue.join(setting);
        let text = fs::read_to_string(&path).ok()?;
        let value = text.strip_suffix('\n').unwrap_or(&text);
        let is_on = is_value(value) && !value.bytes().all(|b| matches!(b, b'0' | b','));
        is_on.then_some(Steered { setting, path })
    })
    .collect()
}

/// `value` is a mask of processors as the kernel prints it: groups of up to 8 hex digits.
fn is_mask(value: &str) -> bool {
    value
        .split(',')
        .all(|g| (1..=8).contains(&g.len()) && g.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// `value` is a decimal number.
fn is_count(value: &str) -> bool {
    !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit())
}

/// The system lets this process run the program at `path`, and so its guards, which have the same
/// rights.
///
/// # Errors
/// Why not.
#[expect(
    unsafe_code,
    reason = "libc FFI (faccessat), each block with its SAFETY comment"
)]
fn may_run(path: &Path) -> io::Result<()> {
    let path = CString::new(path.as_os_str().as_bytes())?;
    // SAFETY: faccessat(2) with a NUL-terminated path that outlives the call.
    let rc = unsafe {
        libc::faccessat(
            libc::AT_FDCWD,
            path.as_ptr(),
            libc::X_OK,
            // the rights that count when a program is run, not those of the real user
            libc::AT_EACCESS,
        )
    };
    if rc == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

/// The file at `path` can be opened for writing; nothing is written and it is not cut.
fn can_write(path: &Path) -> bool {
    OpenOptions::new().write(true).open(path).is_ok()
}

#[cfg(test)]
mod tests;
