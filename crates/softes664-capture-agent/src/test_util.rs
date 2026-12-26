// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! What the unit tests of several modules share: an error, an os-release file, random numbers,
//! a pipe, a folder that may not be written, a deadline.

use std::ffi::CString;
use std::fs::{self, Permissions};
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use crate::ends::OsError;

/// How long work that must not wait for anything may take.
const DEADLINE: Duration = Duration::from_secs(10);

/// The os-release file of TVP-CAPAG-044 (a): `VERSION_ID` does not stand for `VERSION`.
pub(crate) const OS_WITHOUT_VERSION: &str = "NAME=\"TVP Linux\"\nID=tvp\nVERSION_ID=\"99.98\"\n";

/// Some failure of the system, on the file `FILE`.
pub(crate) fn os_error() -> OsError {
    OsError {
        what: "read of FILE".to_owned(),
        why: "input/output error".to_owned(),
    }
}

/// `SplitMix64` from a seed: the same numbers in every run.
pub(crate) struct Random(pub(crate) u64);

impl Random {
    pub(crate) fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mixed = (self.0 ^ (self.0 >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        let mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        mixed ^ (mixed >> 31)
    }

    /// One of `values`, which are not none.
    pub(crate) fn one_of<T: Copy>(&mut self, values: &[T]) -> T {
        let count = u64::try_from(values.len()).unwrap();
        values[usize::try_from(self.next() % count).unwrap()]
    }

    /// True in `percent` of 100.
    pub(crate) fn chance(&mut self, percent: u64) -> bool {
        self.next() % 100 < percent
    }
}

/// The answer of `work`, which must not wait for anything. When it does, the test fails; its thread
/// ends with the tests.
pub(crate) fn in_time<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || sender.send(work()));
    let answer = receiver.recv_timeout(DEADLINE);
    answer.unwrap_or_else(|error| panic!("no answer within {DEADLINE:?}: {error}"))
}

/// Makes a named pipe at `path`.
#[expect(unsafe_code, reason = "std makes no named pipe")]
pub(crate) fn make_pipe(path: &Path) {
    let name = CString::new(path.as_os_str().as_bytes()).unwrap();
    // SAFETY: `name` ends with a zero byte and lives through the call, which only reads it.
    let answer = unsafe { libc::mkfifo(name.as_ptr(), 0o600) };
    assert_eq!(answer, 0, "{path:?}: {}", io::Error::last_os_error());
}

/// A new folder in `folder` whose mode, 0555, lets nobody make a file in it. The superuser may all
/// the same, so a test that needs such a folder fails for it instead of showing nothing.
pub(crate) fn read_only_folder(folder: &Path) -> PathBuf {
    let path = folder.join("read-only");
    fs::create_dir(&path).unwrap();
    fs::set_permissions(&path, Permissions::from_mode(0o555)).unwrap();
    assert!(
        fs::write(path.join("probe"), b"").is_err(),
        "run the tests as an ordinary user: this one writes in a folder of mode 0555"
    );
    path
}
