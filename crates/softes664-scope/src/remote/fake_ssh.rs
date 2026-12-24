// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! [`FakeSsh`], the fake ssh of the unit tests (`examples/fake_ssh.rs`) with a record of its
//! processes.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
#[cfg(feature = "gui")]
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use super::tunnel::Ssh;
#[cfg(feature = "gui")]
use super::{
    address::Address,
    client::{Error, Session, Timeouts},
};
use crate::agent::tcpdump::test_bins;

/// The process `pid` exists.
#[expect(
    unsafe_code,
    reason = "libc FFI (kill), each block with its SAFETY comment"
)]
fn alive(pid: libc::pid_t) -> bool {
    // SAFETY: kill(2) with signal 0 only checks whether `pid` exists.
    unsafe { libc::kill(pid, 0) == 0 }
}

/// The fake ssh in a folder of a test: private folders go to `tmp`, process ids to `ssh.pids`.
#[derive(Debug, Clone)]
pub struct FakeSsh(PathBuf);

impl FakeSsh {
    /// In the folder `dir`.
    pub fn new(dir: &Path) -> Self {
        fs::create_dir_all(dir.join("tmp")).unwrap();
        Self(dir.into())
    }

    /// How to run it in the mode `mode`. `ssh -G` goes to the program of `config` instead, when
    /// there is one.
    pub fn ssh(&self, mode: &str, config: Option<&Path>) -> Ssh {
        // The real ssh runs only as `ssh -F CONFIG -G`, which never connects.
        const SCRIPT: &str = "echo $$ >>\"$PIDS\"\n\
            if [ \"$1\" = -G ] && [ -n \"$CONFIG\" ]; then exec ssh -F \"$CONFIG\" \"$@\"; fi\n\
            exec \"$FAKE_SSH\" \"$@\"\n";
        let (mode, pids) = (mode.to_owned(), self.0.join("ssh.pids"));
        let config = config.map_or_default(Path::to_path_buf);
        Ssh {
            command: Box::new(move || {
                let mut cmd = Command::new("/bin/sh");
                cmd.args(["-c", SCRIPT, "ssh"])
                    .env("PIDS", &pids)
                    .env("CONFIG", &config)
                    .env("FAKE_SSH", test_bins::fake_ssh())
                    .env("SCOPE_FAKE_SSH", &mode);
                cmd
            }),
            temp: self.0.join("tmp"),
            wait: Duration::from_secs(10),
        }
    }

    /// A session through it with the agent on `agent.sock` in its folder (the capture dialog's
    /// tests; absent without `gui`).
    #[cfg(feature = "gui")]
    pub fn open(&self, cancel: &AtomicBool) -> Result<Session, Error> {
        let socket = self.0.join("agent.sock");
        let address = Address::parse(&format!("ssh://bench{}", socket.display()));
        let Ok(Address::Ssh(target)) = address else {
            panic!("{address:?}");
        };
        Session::open_ssh(&target, &self.ssh("", None), Timeouts::default(), cancel)
    }

    /// What is left of it: its processes that still run, `-G` runs included, and its private
    /// folders.
    pub fn left(&self) -> Vec<String> {
        let pids = self.started();
        let running = pids.iter().filter(|pid| alive(pid.parse().unwrap()));
        let folders = fs::read_dir(self.0.join("tmp")).unwrap();
        running
            .map(|pid| format!("ssh {pid}"))
            .chain(folders.map(|f| f.unwrap().path().display().to_string()))
            .collect()
    }

    /// The process ids of all that were started.
    fn started(&self) -> Vec<String> {
        let pids = fs::read_to_string(self.0.join("ssh.pids")).unwrap();
        pids.lines().map(str::to_owned).collect()
    }

    /// `count` ssh processes were started, `-G` runs included; nothing is left of them.
    #[track_caller]
    pub fn assert_none_left(&self, count: usize) {
        assert_eq!(self.started().len(), count);
        assert_eq!(self.left(), [""; 0]);
    }
}
