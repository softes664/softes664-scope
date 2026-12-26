// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Capture ports of the host: what is cabled to what, and the interface state and the card under
//! sysfs.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use softes664_capture_agent::system::{PCI_ID_DIGITS, PciIds};
use toml::Spanned;

pub use crate::remote::proto::Network;

/// The sysfs root of the host.
pub const DEFAULT_SYSFS: &str = "/sys";

/// Longest Linux interface name (`IFNAMSIZ` - 1).
const MAX_NAME_LEN: usize = 15;

/// One capture port.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Port {
    /// Host interface name.
    pub name: String,
    /// The End System the cable goes to.
    pub end_system: String,
    /// Network of the port.
    pub network: Network,
}

/// The port name `name` of the file `text`, after the ports `before` it.
///
/// # Errors
/// A message naming the line of a name that is no interface name or is listed twice.
pub(super) fn checked_name(
    text: &str,
    name: Spanned<String>,
    before: &[Port],
) -> Result<String, String> {
    let line = line_of(text, name.span().start);
    let name = name.into_inner();
    if !valid_name(&name) {
        return Err(format!(
            "line {line}: port name {name:?} is no interface name (1 to {MAX_NAME_LEN} of \
             A-Z a-z 0-9 _ . -, not . or ..)"
        ));
    }
    if before.iter().any(|p| p.name == name) {
        return Err(format!("line {line}: port {name:?} listed twice"));
    }
    Ok(name)
}

/// The folder of interface `name` under the sysfs root `sysfs`.
#[must_use]
pub fn dir(sysfs: &Path, name: &str) -> PathBuf {
    sysfs.join("class/net").join(name)
}

/// Interface `name` exists under the sysfs root `sysfs`.
#[must_use]
pub fn present(sysfs: &Path, name: &str) -> bool {
    dir(sysfs, name).is_dir()
}

/// Interface `name` under the sysfs root `sysfs` has a link: it is there and its `operstate` is
/// `up`.
#[must_use]
pub fn link(sysfs: &Path, name: &str) -> bool {
    fs::read_to_string(dir(sysfs, name).join("operstate")).is_ok_and(|s| s.trim() == "up")
}

/// The PCI card of an interface.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PciCard {
    pub ids: PciIds,
    /// The name of its driver; `None` without one.
    pub driver: Option<String>,
}

/// The PCI card of interface `name` under the sysfs root `sysfs`; `None` when the interface has no
/// device or one of another bus.
///
/// # Errors
/// A message naming the file that cannot be read or holds no id.
pub fn pci_card(sysfs: &Path, name: &str) -> Result<Option<PciCard>, String> {
    let device = dir(sysfs, name).join("device");
    if link_target(&device.join("subsystem"))?.as_deref() != Some("pci") {
        return Ok(None);
    }
    let id = |file: &str| {
        let path = device.join(file);
        let text = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        pci_id(&text).ok_or_else(|| format!("{}: {text:?} is no PCI id", path.display()))
    };
    Ok(Some(PciCard {
        ids: PciIds {
            vendor: id("vendor")?,
            device: id("device")?,
        },
        driver: link_target(&device.join("driver"))?,
    }))
}

/// The last part of what the link at `path` points to; `None` without the link.
fn link_target(path: &Path) -> Result<Option<String>, String> {
    match fs::read_link(path) {
        Ok(to) => Ok(to.file_name().map(|n| n.to_string_lossy().into_owned())),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

/// The PCI id that `text` is, as sysfs shows it: `0x8086`.
fn pci_id(text: &str) -> Option<u16> {
    let digits = text.trim_end().strip_prefix("0x")?;
    let is_id = digits.len() == PCI_ID_DIGITS && digits.bytes().all(|d| d.is_ascii_hexdigit());
    is_id
        .then(|| u16::from_str_radix(digits, 16).ok())
        .flatten()
}

/// The MAC of interface `name` under the sysfs root `sysfs` (`address`, `aa:bb:cc:dd:ee:ff`);
/// `None` when it is unreadable or not six hex octets.
#[must_use]
pub fn mac(sysfs: &Path, name: &str) -> Option<[u8; 6]> {
    let text = fs::read_to_string(dir(sysfs, name).join("address")).ok()?;
    let mut octets = [0u8; 6];
    let mut parts = text.trim().split(':');
    for o in &mut octets {
        let part = parts.next()?;
        if part.len() != 2 || !part.bytes().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        *o = u8::from_str_radix(part, 16).ok()?;
    }
    parts.next().is_none().then_some(octets)
}

/// An interface name that is safe as one path component.
fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_NAME_LEN
        && name != "."
        && name != ".."
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
}

/// 1-based line of byte offset `pos` in `text`.
#[expect(
    clippy::naive_bytecount,
    reason = "a line count for an error message does not need the bytecount crate"
)]
fn line_of(text: &str, pos: usize) -> usize {
    text.as_bytes()[..pos.min(text.len())]
        .iter()
        .filter(|&&b| b == b'\n')
        .count()
        + 1
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn operstate_from_fake_sysfs() {
        let sys = tempfile::tempdir().unwrap();
        let net = sys.path().join("class/net");
        for (port, operstate) in [
            ("up0", Some("up\n")),
            ("down0", Some("down\n")),
            ("bare", None),
        ] {
            fs::create_dir_all(net.join(port)).unwrap();
            if let Some(s) = operstate {
                fs::write(net.join(port).join("operstate"), s).unwrap();
            }
        }
        let state = |port| (present(sys.path(), port), link(sys.path(), port));
        assert_eq!(state("up0"), (true, true));
        assert_eq!(state("down0"), (true, false));
        assert_eq!(state("bare"), (true, false));
        assert_eq!(state("gone"), (false, false));
    }

    #[test]
    fn mac_from_fake_sysfs() {
        let sys = tempfile::tempdir().unwrap();
        let net = sys.path().join("class/net");
        for (port, address) in [
            ("good", Some("00:1b:21:3c:4d:5e\n")),
            ("upper", Some("00:1B:21:3C:4D:5E")),
            ("short", Some("00:1b:21:3c:4d\n")),
            ("junk", Some("zz:1b:21:3c:4d:5e\n")),
            ("long", Some("00:1b:21:3c:4d:5e:66\n")),
            ("bare", None),
        ] {
            fs::create_dir_all(net.join(port)).unwrap();
            if let Some(a) = address {
                fs::write(net.join(port).join("address"), a).unwrap();
            }
        }
        let good = Some([0x00, 0x1b, 0x21, 0x3c, 0x4d, 0x5e]);
        assert_eq!(mac(sys.path(), "good"), good);
        assert_eq!(mac(sys.path(), "upper"), good);
        for port in ["short", "junk", "long", "bare", "absent"] {
            assert_eq!(mac(sys.path(), port), None, "{port}");
        }
    }
}
