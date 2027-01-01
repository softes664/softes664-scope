// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Files of `/sys` and `/proc` that hold a text or a number.

use std::fs;
use std::io;
use std::path::Path;

use softes664_capture_agent::ends::OsError;

/// The text of the file at `path` without its line feed.
pub(super) fn text(path: &Path) -> io::Result<String> {
    let mut text = fs::read_to_string(path)?;
    text.truncate(text.trim_end().len());
    Ok(text)
}

/// The number in the file at `path`.
pub(super) fn number(path: &Path) -> io::Result<u32> {
    let text = text(path)?;
    text.parse()
        .map_err(|_| io::Error::other(format!("it holds {text:?}")))
}

/// The failure of the read of the file at `path`.
pub(super) fn unread(path: &Path, error: &io::Error) -> OsError {
    OsError::of_file("read of", path, error)
}
