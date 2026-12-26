// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The question to the system whether a file may be made in a folder (TOR-CAPAG-024, 033), which
//! `std` does not offer: the mode of the folder alone tells neither the rights of the program nor
//! whether the storage is read-only. The `unsafe` call is in [`may_make_in`].

use std::ffi::CString;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

/// Asks whether the credentials in force may make a file in `folder`, and makes none. The answer
/// is of the moment, and a file server can give another one when the file is made. It goes by the
/// effective credentials, as the making of a file does; access(2) takes the real ones and leaves the
/// capabilities out.
///
/// # Errors
/// The answer of the system: `EACCES` without the right, `EROFS` on a read-only storage
/// (access(2)); any other error says that the question could not be answered.
///
/// Implements: TOR-CAPAG-024, TOR-CAPAG-033
#[expect(unsafe_code, reason = "std does not ask for the rights of the program")]
pub fn may_make_in(folder: &Path) -> io::Result<()> {
    let name = CString::new(folder.as_os_str().as_bytes())?;
    // SAFETY: `name` ends with a zero byte and lives through the call, which only reads it.
    let answer = unsafe {
        libc::faccessat(
            libc::AT_FDCWD,
            name.as_ptr(),
            libc::W_OK | libc::X_OK,
            libc::AT_EACCESS,
        )
    };
    super::done(answer)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::read_only_folder;

    /// Verifies: TOR-CAPAG-033 (holds)
    #[test]
    fn a_folder_of_the_program_is_granted_and_nothing_is_made_in_it() {
        let folder = tempfile::tempdir().unwrap();
        may_make_in(folder.path()).unwrap();
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 0);
    }

    /// Verifies: TOR-CAPAG-033 (fails), TOR-CAPAG-024 (fails)
    #[test]
    fn a_folder_without_the_right_or_not_there_is_an_error() {
        let folder = tempfile::tempdir().unwrap();
        let errno = |path: &Path| may_make_in(path).unwrap_err().raw_os_error();
        let closed = read_only_folder(folder.path());
        assert_eq!(errno(&closed), Some(libc::EACCES));
        assert_eq!(errno(&folder.path().join("none")), Some(libc::ENOENT));
    }
}
