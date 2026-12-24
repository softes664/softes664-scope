// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The ssh tunnel to an agent on another machine: `ssh -N -L` from a socket in a private folder
//! to the agent's socket. A client that crashes leaves its ssh and the folder behind.

use std::ffi::OsString;
use std::fs::{self, DirBuilder};
use std::io::{self, Read};
use std::os::unix::fs::DirBuilderExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{self, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use super::address::{self, SshTarget};
use super::client::{Error, Unreached, with_said};
use super::process::Process;

/// Environment variable naming the ssh program.
const SSH_ENV: &str = "SCOPE_SSH";

/// Options of the tunnel: fail when the socket cannot be forwarded, no prompts, a bounded
/// connect, no connection shared with other ssh runs, and nothing beside the tunnel: no tun device,
/// no command on this machine, no agent or X11 forwarding. ssh ends when the machine at the other
/// end leaves the question whether it is alive ([`options`]) unanswered three times running and the
/// pause after the third is over too.
const OPTIONS: [&str; 10] = [
    "ExitOnForwardFailure=yes",
    "BatchMode=yes",
    "ConnectTimeout=10",
    "ServerAliveCountMax=3",
    "ControlMaster=no",
    "ControlPath=none",
    "Tunnel=no",
    "PermitLocalCommand=no",
    "ForwardAgent=no",
    "ForwardX11=no",
];

/// Keeps ssh from going on in the background, where it would leave our process group.
const FOREGROUND: &str = "ForkAfterAuthentication=no";

/// Longest wait for `ssh -G`, and for the tunnel's socket (ssh makes it after the login).
const WAIT: Duration = Duration::from_secs(15);

/// Pause between two looks for the tunnel's socket.
const POLL: Duration = Duration::from_millis(20);

/// After ssh was ended, the wait for the rest of its stderr.
const STDERR_WAIT: Duration = Duration::from_secs(2);

/// Names tried for the private folder.
const FOLDER_TRIES: u32 = 100;

/// How to run ssh.
pub struct Ssh {
    /// Makes the command that gets ssh's arguments.
    pub command: Box<dyn Fn() -> Command>,
    /// The folder that gets the private folder.
    pub temp: PathBuf,
    /// Longest wait for `ssh -G`, and for the tunnel's socket.
    pub wait: Duration,
}

impl Ssh {
    /// The program of `SCOPE_SSH` (default `ssh`) and the system's temp folder.
    ///
    /// # Panics
    /// In a unit test without `SCOPE_SSH`, so that none can reach a host.
    #[must_use]
    pub fn from_env() -> Self {
        let named = std::env::var_os(SSH_ENV);
        assert!(
            !cfg!(test) || named.is_some(),
            "a unit test must not run the user's ssh"
        );
        let program = ssh_program(named);
        Self {
            command: Box::new(move || Command::new(&program)),
            temp: std::env::temp_dir(),
            wait: WAIT,
        }
    }
}

/// The ssh program from the value of `SCOPE_SSH`.
fn ssh_program(var: Option<OsString>) -> OsString {
    match var {
        Some(v) if !v.is_empty() => v,
        _ => OsString::from("ssh"),
    }
}

/// A running tunnel. Dropped, it kills and reaps ssh, then removes the private folder.
pub struct Tunnel {
    // Before the folder: fields are dropped in this order.
    ssh: Process,
    _folder: PrivateFolder,
}

impl Tunnel {
    /// Starts ssh, which asks a silent machine every `alive` whether it is there, and connects
    /// through it to the agent's socket. ssh reports an agent's socket that cannot be opened only
    /// on its stderr, after this has returned ([`Tunnel::end`]).
    ///
    /// # Errors
    /// The ssh configuration of the host does not go with the tunnel, ssh ends or makes no socket
    /// in time (with the tail of its stderr), a local failure, or [`Error::Aborted`] once
    /// `cancel` is set.
    pub fn open(
        ssh: &Ssh,
        to: &SshTarget,
        alive: Duration,
        cancel: &AtomicBool,
    ) -> Result<(Self, UnixStream), Error> {
        let mut options = options(alive);
        if check_config(ssh, to, &options, cancel)? {
            options.push(FOREGROUND.into());
        }
        let folder = PrivateFolder::make(&ssh.temp)
            .map_err(|e| Error::Io(format!("a folder in {}: {e}", ssh.temp.display())))?;
        let socket = folder.0.join("s.sock");
        let local = socket.to_string_lossy();
        address::check_forwarded_path(&local)
            .map_err(|e| Error::Io(format!("the temp folder cannot hold the tunnel: {e}")))?;
        let mut cmd = (ssh.command)();
        cmd.args(arguments(&options, to, &local))
            .stdin(Stdio::null())
            .stdout(Stdio::null());
        let tunnel = Self {
            ssh: Process::spawn(cmd).map_err(Error::Io)?,
            _folder: folder,
        };
        let why = match tunnel.connect(&socket, ssh.wait, cancel) {
            Ok(stream) => return Ok((tunnel, stream)),
            Err(NoSocket::Cancelled) => return Err(Error::Aborted),
            Err(NoSocket::SshEnded) => Unreached::SshEnded(tunnel.end()),
            Err(NoSocket::Failed(why)) => Unreached::Other(with_said(&why, &tunnel.end())),
        };
        Err(unreachable(to, why))
    }

    /// Waits for `socket` and connects to it.
    fn connect(
        &self,
        socket: &Path,
        wait: Duration,
        cancel: &AtomicBool,
    ) -> Result<UnixStream, NoSocket> {
        let deadline = Instant::now() + wait;
        loop {
            if cancel.load(Ordering::SeqCst) {
                return Err(NoSocket::Cancelled);
            }
            if self.ssh.exited() {
                return Err(NoSocket::SshEnded);
            }
            if socket.symlink_metadata().is_ok() {
                match UnixStream::connect(socket) {
                    Ok(stream) => return Ok(stream),
                    // ssh has bound the socket and does not listen on it yet.
                    Err(e) if e.kind() == io::ErrorKind::ConnectionRefused => {}
                    Err(e) => return Err(NoSocket::Failed(format!("the tunnel's socket: {e}"))),
                }
            }
            if Instant::now() >= deadline {
                return Err(NoSocket::Failed(format!(
                    "no ssh tunnel within {} s",
                    wait.as_secs_f32()
                )));
            }
            thread::sleep(POLL);
        }
    }

    /// Ends the tunnel and gives the last lines of ssh's stderr, or nothing: all that ssh had
    /// written by now.
    #[must_use]
    pub fn end(mut self) -> String {
        self.ssh.reap();
        self.ssh.wait_stderr(STDERR_WAIT);
        self.ssh.stderr_tail()
    }

    /// The last lines of ssh's stderr so far, or nothing.
    #[must_use]
    pub fn stderr_tail(&self) -> String {
        self.ssh.stderr_tail()
    }

    /// Process id of ssh.
    #[cfg(test)]
    pub fn id(&self) -> u32 {
        self.ssh.id()
    }
}

/// Why there is no connection to the tunnel's socket.
enum NoSocket {
    /// The cancel flag was set.
    Cancelled,
    SshEnded,
    /// Anything else, as text.
    Failed(String),
}

/// No connection to the agent of `to`.
fn unreachable(to: &SshTarget, why: Unreached) -> Error {
    Error::Unreachable {
        address: to.to_string(),
        why,
    }
}

/// [`OPTIONS`], and `alive` between two questions, in whole seconds.
fn options(alive: Duration) -> Vec<String> {
    let alive = format!("ServerAliveInterval={}", alive.as_secs());
    let fixed = OPTIONS.into_iter().map(str::to_owned);
    fixed.chain([alive]).collect()
}

/// ssh's arguments for a session without a command, with `options`.
fn session(options: &[String]) -> Vec<String> {
    let mut args = vec!["-N".to_owned()];
    for option in options {
        args.extend(["-o".into(), option.clone()]);
    }
    args
}

/// ssh's arguments for the tunnel from the socket `local` to the one of `to`.
fn arguments(options: &[String], to: &SshTarget, local: &str) -> Vec<String> {
    let mut args = session(options);
    let login = to.login_args();
    let (host, port) = login.split_last().expect("a login names its host");
    args.extend_from_slice(port);
    args.extend(["-L".into(), format!("{local}:{}", to.socket), host.clone()]);
    args
}

/// Refuses a host whose ssh configuration does not go with the tunnel ([`forward_in`]), and says
/// whether its ssh has the setting of [`FOREGROUND`]. Asked with `ssh -G`, which does not connect,
/// and with the tunnel's `options`, as a `Match` of the configuration may depend on the kind of
/// session.
fn check_config(
    ssh: &Ssh,
    to: &SshTarget,
    options: &[String],
    cancel: &AtomicBool,
) -> Result<bool, Error> {
    let mut cmd = (ssh.command)();
    cmd.arg("-G")
        .args(session(options))
        .args(to.login_args())
        .stdin(Stdio::null())
        .stdout(Stdio::piped());
    let mut ssh_g = Process::spawn(cmd).map_err(Error::Io)?;
    let mut out = ssh_g.take_stdout().expect("piped stdout");
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let mut text = Vec::new();
        let read = out.read_to_end(&mut text);
        let _ = tx.send(read.map(|_| String::from_utf8_lossy(&text).into_owned()));
    });
    let failed = |why: String| unreachable(to, Unreached::Other(why));
    let deadline = Instant::now() + ssh.wait;
    let text = loop {
        if cancel.load(Ordering::SeqCst) {
            return Err(Error::Aborted);
        }
        match rx.recv_timeout(POLL) {
            Ok(read) => break read.map_err(|e| failed(format!("reading `ssh -G`: {e}")))?,
            Err(RecvTimeoutError::Timeout) if Instant::now() < deadline => {}
            Err(_) => {
                let said = ssh_g.stderr_tail();
                return Err(failed(with_said("no answer from `ssh -G`", &said)));
            }
        }
    };
    // Its stdout is closed, so it is at its end; killed, it has failed.
    ssh_g.wait_exit(deadline.saturating_duration_since(Instant::now()));
    let status = ssh_g.reap();
    if !status.is_some_and(|s| s.success()) {
        ssh_g.wait_stderr(STDERR_WAIT);
        let said = ssh_g.stderr_tail();
        return Err(failed(with_said("`ssh -G` failed", &said)));
    }
    match forward_in(&text) {
        Some(line) => Err(failed(format!(
            "the ssh configuration of this host has `{line}`, which does not go with the \
             tunnel to the agent; use a host entry without it"
        ))),
        None => Ok(can_fork(&text)),
    }
}

/// The ssh that gave the `ssh -G` output `text` has the setting of [`FOREGROUND`]. One before
/// OpenSSH 8.7 has not, and refuses an option it does not know.
fn can_fork(text: &str) -> bool {
    text.lines()
        .any(|line| line.starts_with("forkafterauthentication "))
}

/// The first line of the `ssh -G` output `text` that does not go with the tunnel: a forward,
/// which the tunnel would open too, or `ClearAllForwardings`, which would remove the tunnel's.
fn forward_in(text: &str) -> Option<&str> {
    text.lines().find(|line| {
        let (key, value) = line.split_once(' ').unwrap_or((line, ""));
        match key {
            "localforward" | "remoteforward" | "dynamicforward" => true,
            "clearallforwardings" => value == "yes",
            _ => false,
        }
    })
}

/// A new folder that only this user can enter; removed with what is in it when dropped.
struct PrivateFolder(PathBuf);

impl PrivateFolder {
    /// Makes one in `temp`. Its name is short: the path of a socket in it has a limit.
    fn make(temp: &Path) -> io::Result<Self> {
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
}

impl Drop for PrivateFolder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
mod tests;
