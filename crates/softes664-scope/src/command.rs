// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! A command of the user that this program runs beside its own work: started, looked at, signalled.

use std::io;
#[cfg(feature = "gui")]
use std::os::unix::process::CommandExt as _;
use std::os::unix::process::ExitStatusExt as _;
use std::process::{Child, Command, ExitStatus};

/// A running command of the user, in the process group of this program or in one of its own. Dropping
/// it neither ends nor reaps it. Threads share it under one lock, so that no signal goes to a reused
/// process id.
#[derive(Debug)]
pub struct UserCommand {
    child: Child,
    /// The process group of its own, until that was seen empty.
    #[cfg(feature = "gui")]
    group: Option<libc::pid_t>,
}

impl UserCommand {
    /// Starts `command` in the process group of this program.
    pub fn spawn(command: &mut Command) -> io::Result<Self> {
        Ok(Self {
            child: command.spawn()?,
            #[cfg(feature = "gui")]
            group: None,
        })
    }

    /// The exit status once the command has ended, as a shell gives it: its code, or 128 + n after
    /// signal n; `None` while it runs.
    pub fn ended(&mut self) -> io::Result<Option<u8>> {
        Ok(self.child.try_wait()?.map(exit_code))
    }

    /// Sends `sig` to the process of the command, if it still runs.
    #[expect(unsafe_code, reason = "libc FFI (kill), with its SAFETY comment")]
    pub fn signal(&mut self, sig: libc::c_int) {
        if !matches!(self.child.try_wait(), Ok(None)) {
            return;
        }
        if let Ok(pid) = libc::pid_t::try_from(self.child.id()) {
            // SAFETY: kill(2) takes any process id and signal number; a bad one only fails.
            unsafe { libc::kill(pid, sig) };
        }
    }
}

#[cfg(feature = "gui")]
impl UserCommand {
    /// Starts `command` in a process group of its own, which what it starts belongs to as well.
    pub fn spawn_group(command: &mut Command) -> io::Result<Self> {
        let child = command.process_group(0).spawn()?;
        let group = libc::pid_t::try_from(child.id()).ok();
        Ok(Self { child, group })
    }

    /// Sends `sig` to all that is left of the command's own process group.
    #[expect(unsafe_code, reason = "libc FFI (kill), with its SAFETY comment")]
    pub fn signal_group(&mut self, sig: libc::c_int) {
        if self.group_left()
            && let Some(group) = self.group
        {
            // SAFETY: kill(2) takes any process group and signal number; a bad one only fails.
            unsafe { libc::kill(-group, sig) };
        }
    }

    /// The command or something it started in its own process group still runs. Once false it stays
    /// false: the id of an empty group may be given to another one.
    #[expect(unsafe_code, reason = "libc FFI (kill), with its SAFETY comment")]
    pub fn group_left(&mut self) -> bool {
        let Some(group) = self.group else {
            return false;
        };
        // Reaps the command, which would count as one of the group until then.
        if matches!(self.child.try_wait(), Ok(None)) {
            return true;
        }
        // SAFETY: kill(2) with signal 0 only asks whether the group is there.
        let there = unsafe { libc::kill(-group, 0) } == 0
            // Any other error, as for a program of another user, says that somebody is there.
            || io::Error::last_os_error().raw_os_error() != Some(libc::ESRCH);
        if !there {
            self.group = None;
        }
        there
    }
}

/// `line` as `sh` runs it, not started.
pub fn sh(line: &str) -> Command {
    let mut command = Command::new("sh");
    command.arg("-c").arg(line);
    command
}

/// The signal that ended a command with the exit status `status`: 129 to 159, as a shell gives it.
pub fn signal_of(status: u8) -> Option<u8> {
    status.checked_sub(128).filter(|n| (1..=31).contains(n))
}

fn exit_code(status: ExitStatus) -> u8 {
    let code = status
        .code()
        .or_else(|| status.signal().and_then(|n| n.checked_add(128)));
    code.and_then(|c| u8::try_from(c).ok()).unwrap_or(u8::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exit_codes_as_a_shell_gives_them() {
        assert_eq!(exit_code(ExitStatus::from_raw(7 << 8)), 7);
        assert_eq!(exit_code(ExitStatus::from_raw(libc::SIGTERM)), 143);
    }
}
