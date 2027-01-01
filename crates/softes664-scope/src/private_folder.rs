// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! A folder for the files of one child process: the socket of the ssh tunnel, a result of the analyzer.

use std::fs::{self, DirBuilder};
use std::io;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::process;
use std::sync::atomic::{AtomicU32, Ordering};

/// Names tried for a folder.
const FOLDER_TRIES: u32 = 100;

/// A new folder that only this user can enter; removed with what is in it when dropped.
pub struct PrivateFolder(PathBuf);

impl PrivateFolder {
    /// Makes one in `temp`. Its name is short: the path of a socket in it has a limit.
    ///
    /// # Errors
    /// That of the system.
    pub fn make(temp: &Path) -> io::Result<Self> {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let mut tries = 0;
        loop {
            let n = NEXT.fetch_add(1, Ordering::Relaxed);
            let path = temp.join(format!("scope-{}-{n}", process::id()));
            match DirBuilder::new().mode(0o700).create(&path) {
                Ok(()) => return Ok(Self(path)),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists && tries < FOLDER_TRIES => {
                    tries += 1;
                }
                Err(e) => return Err(e),
            }
        }
    }

    /// Where it is.
    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for PrivateFolder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    #[test]
    fn the_private_folder_is_the_users_own_and_goes_away() {
        let temp = tempfile::tempdir().unwrap();
        let folder = PrivateFolder::make(temp.path()).unwrap();
        let mode = fs::metadata(&folder.0).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700);
        let path = folder.0.clone();
        fs::write(path.join("s.sock"), b"").unwrap();
        let other = PrivateFolder::make(temp.path()).unwrap();
        assert_ne!(other.0, path);
        drop(folder);
        assert!(!path.exists() && other.0.exists());
    }
}
