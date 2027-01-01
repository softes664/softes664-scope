// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The environment a capture was made in: the text of `shb_os` (TOR-CAPAG-014) and the boot of the
//! host (TOR-CAPAG-035).
//!
//! Input: the bytes of the os-release file, the kernel release and what the driver says of itself.
//! Output: the text `NAME VERSION; Linux RELEASE; driver NAME VERSION firmware FIRMWARE`, without
//! a field the os-release file does not hold.
//!
//! The os-release file is read by os-release(5): one assignment a line, the values quoted and
//! escaped as in a shell, the last one of a field counting. A line that is no such assignment is
//! passed over.

use std::fmt;

/// What the driver of the interface says of itself (`ethtool -i`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Driver {
    /// Its name.
    pub name: String,
    /// Its version.
    pub version: String,
    /// The version of the firmware of the card.
    pub firmware: String,
}

/// The fields of the os-release file that a capture names; `None` for one it does not hold.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OsRelease {
    /// `NAME`, the operating system.
    pub name: Option<String>,
    /// `VERSION`; no other field stands for it.
    pub version: Option<String>,
}

impl OsRelease {
    /// Reads `bytes`, a whole os-release file; what is no UTF-8 is replaced, since the capture
    /// holds only UTF-8 (draft-ietf-opsawg-pcapng-06, 3.6.3).
    ///
    /// Implements: TOR-CAPAG-014
    #[must_use]
    pub fn decode(bytes: &[u8]) -> OsRelease {
        let text = String::from_utf8_lossy(bytes);
        let mut os = OsRelease {
            name: None,
            version: None,
        };
        for line in text.lines() {
            let Some((key, value)) = line.trim_start_matches([' ', '\t']).split_once('=') else {
                continue;
            };
            let field = match key {
                "NAME" => &mut os.name,
                "VERSION" => &mut os.version,
                _ => continue,
            };
            if let Some(value) = shell_value(value) {
                *field = Some(value);
            }
        }
        os
    }
}

/// The groups of digits of a boot id, joined by hyphens.
const BOOT_ID_GROUPS: [usize; 5] = [8, 4, 4, 4, 12];

/// The id the kernel gave itself at its start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BootId(String);

impl BootId {
    /// The id that `text` is, the whole file of the kernel: groups of lower case hex digits and at
    /// most the end of a line. `None` for any other text, which no reader of a capture would take.
    ///
    /// Implements: TOR-CAPAG-035
    #[must_use]
    pub fn decode(text: &str) -> Option<BootId> {
        let text = text.strip_suffix('\n').unwrap_or(text);
        let is_digit = |byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f');
        let is_id = text.split('-').map(str::len).eq(BOOT_ID_GROUPS)
            && text.bytes().all(|byte| byte == b'-' || is_digit(byte));
        is_id.then(|| BootId(text.to_owned()))
    }
}

impl fmt::Display for BootId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// The value that a shell assigns for `text`, the rest of the line behind `NAME=`; `None` when a
/// quote or an escape does not end on the line.
///
/// Implements: TOR-CAPAG-014
fn shell_value(text: &str) -> Option<String> {
    let mut value = String::new();
    let mut quote = None;
    let mut chars = text.chars();
    while let Some(character) = chars.next() {
        match (quote, character) {
            (Some(open), _) if character == open => quote = None,
            (Some('"'), '\\') => {
                let escaped = chars.next()?;
                // In double quotes a backslash before any other character is one itself.
                if !matches!(escaped, '$' | '`' | '"' | '\\') {
                    value.push('\\');
                }
                value.push(escaped);
            }
            (None, '"' | '\'') => quote = Some(character),
            (None, '\\') => value.push(chars.next()?),
            (None, _) if character.is_ascii_whitespace() => break,
            _ => value.push(character),
        }
    }
    quote.is_none().then_some(value)
}

/// The text of `shb_os`: the operating system, the release of its kernel (`uname -r`) and the
/// driver.
///
/// Implements: TOR-CAPAG-014
#[must_use]
pub fn shb_os(os: &OsRelease, kernel_release: &str, driver: &Driver) -> String {
    let system: Vec<&str> = [&os.name, &os.version]
        .into_iter()
        .flatten()
        .map(String::as_str)
        .filter(|field| !field.is_empty())
        .collect();
    let system = if system.is_empty() {
        String::new()
    } else {
        format!("{}; ", system.join(" "))
    };
    format!(
        "{system}Linux {kernel_release}; driver {} {} firmware {}",
        driver.name, driver.version, driver.firmware
    )
}

#[cfg(test)]
mod tests;
