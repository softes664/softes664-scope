// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The end of a file descriptor with the answer of the system (TOR-CAPAG-033), which `std` does
//! not give: dropping a `File` hides a failed close. The `unsafe` call is in [`close`].

use std::fs::File;
use std::io;
use std::os::fd::IntoRawFd;

/// Closes `file` and gives the answer of the system.
///
/// The call is made once and never again, also not after `EINTR`: Linux gives the descriptor back
/// in any case (close(2)), and a second call could close a file opened since.
///
/// # Errors
/// The answer of the system. The file is closed all the same.
///
/// Implements: TOR-CAPAG-033
#[expect(unsafe_code, reason = "std drops the answer of the system to a close")]
pub fn close(file: File) -> io::Result<()> {
    let descriptor = file.into_raw_fd();
    // SAFETY: `into_raw_fd` gave up the only owner of the open descriptor, so nothing else closes
    // or uses it, and the call takes no memory of the program.
    if unsafe { libc::close(descriptor) } == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::os::fd::{FromRawFd, OwnedFd};

    use super::*;

    /// Verifies: TOR-CAPAG-033 (holds)
    #[test]
    fn the_descriptor_is_given_back() {
        let (mut reader, writer) = io::pipe().unwrap();
        let mut writer = File::from(OwnedFd::from(writer));
        writer.write_all(b"x").unwrap();
        close(writer).unwrap();
        // The reader sees the end only when no descriptor of the writer is left.
        let mut read = Vec::new();
        reader.read_to_end(&mut read).unwrap();
        assert_eq!(read, b"x");
    }

    /// Verifies: TOR-CAPAG-033 (fails)
    #[test]
    #[expect(
        unsafe_code,
        reason = "only a descriptor that is not open makes a close fail"
    )]
    fn a_failed_close_is_reported() {
        // SAFETY: no thread owns this number: the system gives the lowest free one, and the tests
        // open far fewer files. It is above the kernel's own limit of open files (fs.nr_open).
        let file = unsafe { File::from_raw_fd(i32::MAX) };
        let error = close(file).unwrap_err();
        assert_eq!(error.raw_os_error(), Some(libc::EBADF));
    }
}
