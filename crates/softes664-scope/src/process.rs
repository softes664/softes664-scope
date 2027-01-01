// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! A child process, ssh or the analyzer: in a process group of its own, with the tail of its stderr
//! for error messages.

use std::io::{self, Read};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, ChildStderr, ChildStdout, Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

/// Bytes of stderr kept for error messages.
const STDERR_TAIL: usize = 4096;

/// Pause between two looks at whether the process has exited.
const POLL: Duration = Duration::from_millis(20);

/// A child in its own process group. Dropped, it is killed with its group and reaped.
pub struct Process {
    child: Child,
    stderr: Arc<Mutex<Vec<u8>>>,
    /// Disconnected once stderr is read to its end.
    stderr_done: Receiver<()>,
    /// The child has been reaped: its process group id may belong to someone else now.
    reaped: bool,
}

impl Process {
    /// Starts `cmd` in its own process group (a Ctrl-C in the terminal does not reach it)
    /// and keeps the tail of its stderr.
    ///
    /// # Errors
    /// A message naming the program when it cannot be started.
    pub fn spawn(mut cmd: Command) -> Result<Self, String> {
        let program = Path::new(cmd.get_program())
            .file_name()
            .unwrap_or(cmd.get_program())
            .to_string_lossy()
            .into_owned();
        let mut child = cmd
            .stderr(Stdio::piped())
            .process_group(0)
            .spawn()
            .map_err(|e| format!("cannot start {program}: {e}"))?;
        let stderr = Arc::new(Mutex::new(Vec::new()));
        let (done, stderr_done) = mpsc::channel();
        let err = child.stderr.take().expect("piped stderr");
        let buf = Arc::clone(&stderr);
        thread::spawn(move || {
            let _done = done;
            read_stderr(err, &buf);
        });
        Ok(Self {
            child,
            stderr,
            stderr_done,
            reaped: false,
        })
    }

    /// The child's stdout, when `cmd` piped it; once.
    pub fn take_stdout(&mut self) -> Option<ChildStdout> {
        self.child.stdout.take()
    }

    /// Process id, also the id of its process group.
    #[cfg(test)]
    pub fn id(&self) -> u32 {
        self.child.id()
    }

    /// The child has exited (or cannot be waited for). Does not reap it: while it is an unreaped
    /// zombie its process group id stays its own.
    #[expect(
        unsafe_code,
        reason = "libc FFI (waitid, mem::zeroed), each block with its SAFETY comment"
    )]
    pub fn exited(&self) -> bool {
        if self.reaped {
            return true;
        }
        let pid: libc::id_t = self.child.id();
        // SAFETY: an all-zero siginfo_t is valid; waitid(2) only fills it in.
        let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
        let flags = libc::WEXITED | libc::WNOHANG | libc::WNOWAIT;
        // SAFETY: waitid(2) on our own child, with a valid siginfo_t.
        let rc = unsafe { libc::waitid(libc::P_PID, pid, &raw mut info, flags) };
        // SAFETY: filled in by waitid (zero when the child still runs).
        rc != 0 || unsafe { info.si_pid() } != 0
    }

    /// Waits at most `limit` for the child to exit; says whether it has.
    pub fn wait_exit(&self, limit: Duration) -> bool {
        let t0 = Instant::now();
        while !self.exited() {
            if t0.elapsed() >= limit {
                return false;
            }
            thread::sleep(POLL);
        }
        true
    }

    /// SIGKILL to the child's process group (also what is left of it after the child exited),
    /// then reaps the child. The group is signalled only before the child is reaped, so it cannot
    /// hit a group whose id was reused.
    #[expect(
        unsafe_code,
        reason = "libc FFI (kill), each block with its SAFETY comment"
    )]
    pub fn reap(&mut self) -> Option<ExitStatus> {
        if !self.reaped
            && let Ok(pgid) = libc::pid_t::try_from(self.child.id())
        {
            // SAFETY: kill(2) on the process group created for this child (`process_group(0)`),
            // whose leader is not reaped yet.
            unsafe { libc::kill(-pgid, libc::SIGKILL) };
        }
        self.reaped = true;
        self.child.wait().ok()
    }

    /// Waits at most `limit` until stderr is read to its end (every holder of it has exited); says
    /// whether it is.
    pub fn wait_stderr(&self, limit: Duration) -> bool {
        self.stderr_done.recv_timeout(limit) == Err(RecvTimeoutError::Disconnected)
    }

    /// The last lines of stderr, or empty.
    pub fn stderr_tail(&self) -> String {
        let buf = self.stderr.lock().map_or_default(|b| b.clone());
        String::from_utf8_lossy(&buf).trim().to_owned()
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        self.reap();
    }
}

/// Keeps the last [`STDERR_TAIL`] bytes of `err` in `buf`.
fn read_stderr(mut err: ChildStderr, buf: &Mutex<Vec<u8>>) {
    let mut chunk = [0u8; 4096];
    loop {
        let n = match err.read(&mut chunk) {
            Ok(0) => return,
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return,
        };
        let Ok(mut b) = buf.lock() else { return };
        b.extend_from_slice(&chunk[..n]);
        if b.len() > STDERR_TAIL {
            let cut = b.len() - STDERR_TAIL;
            b.drain(..cut);
        }
    }
}
