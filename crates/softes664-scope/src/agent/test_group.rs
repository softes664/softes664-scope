// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! [`Group`], the process group of what a test starts, and [`start_with`], the signals it starts
//! with. The integration tests compile this file too.

use std::io;
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};

/// The signals that end the agent and `capture`.
pub const ENDING: [libc::c_int; 3] = [libc::SIGINT, libc::SIGTERM, libc::SIGHUP];

/// Starts `cmd` with the signals `sigs` ignored (`libc::SIG_IGN`) or at their default
/// (`libc::SIG_DFL`), whatever the test itself has inherited.
#[expect(
    unsafe_code,
    reason = "pre_exec and libc FFI (signal), each block with its SAFETY comment"
)]
pub fn start_with(cmd: &mut Command, sigs: &'static [libc::c_int], how: libc::sighandler_t) {
    let set = move || {
        for &sig in sigs {
            // SAFETY: signal(2) with SIG_IGN or SIG_DFL, which installs no handler.
            if unsafe { libc::signal(sig, how) } == libc::SIG_ERR {
                return Err(io::Error::last_os_error());
            }
        }
        Ok(())
    };
    // SAFETY: between fork and exec `set` only calls signal(2), which is async-signal-safe.
    unsafe { cmd.pre_exec(set) };
}

/// A process group that ends with the test, also with a test process that is killed: its leader is
/// `examples/end_with_tests.rs`, which watches this process. Dropped, the group is killed.
pub struct Group {
    /// Reaped only when the group is dropped: until then the group's id cannot be another's.
    leader: Child,
}

impl Group {
    /// An empty group.
    pub fn new() -> Self {
        let exe = std::env::current_exe().expect("test binary path");
        let program = exe
            .ancestors()
            .map(|dir| dir.join("examples/end_with_tests"))
            .find(|path| path.is_file())
            .expect("end_with_tests not built: run tools/test-agent.sh");
        let mut leader = Command::new(program);
        leader
            .arg(std::process::id().to_string())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0);
        // What a test sends to the group is for the others in it, from the first moment on.
        start_with(&mut leader, &ENDING, libc::SIG_IGN);
        Self {
            leader: leader.spawn().expect("the leader of a process group"),
        }
    }

    /// Its id.
    pub fn id(&self) -> u32 {
        self.leader.id()
    }

    /// Starts `cmd` in the group.
    pub fn spawn(&self, cmd: &mut Command) -> io::Result<Child> {
        let id = i32::try_from(self.id()).map_err(io::Error::other)?;
        cmd.process_group(id).spawn()
    }

    /// `sig` to all of the group; its leader heeds only SIGKILL.
    #[expect(
        unsafe_code,
        reason = "libc FFI (kill), each block with its SAFETY comment"
    )]
    pub fn signal(&self, sig: libc::c_int) {
        let id = libc::pid_t::try_from(self.id()).expect("a process id");
        // SAFETY: kill(2) on the own process group, whose leader is not reaped yet.
        unsafe { libc::kill(-id, sig) };
    }
}

impl Drop for Group {
    fn drop(&mut self) {
        self.signal(libc::SIGKILL);
        let _ = self.leader.wait();
    }
}
