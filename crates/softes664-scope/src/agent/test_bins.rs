// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Paths of the built programs, and the children of the unit tests.

use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use crate::agent::port_lock;
use crate::agent::test_group::Group;
use crate::test_data::recorder_keys;

/// `target/<profile>`: the nearest ancestor of the test binary holding our binary (the test
/// binary sits in `deps/` or, with the newer build-dir layout, deeper under `build/`).
fn profile_dir() -> PathBuf {
    let exe = std::env::current_exe().expect("test binary path");
    exe.ancestors()
        .skip(1)
        .find(|d| d.join("softes664-scope").is_file())
        .unwrap_or_else(|| panic!("no softes664-scope binary above {}", exe.display()))
        .to_path_buf()
}

/// Our own binary, the guard.
pub fn guard() -> PathBuf {
    let path = profile_dir().join("softes664-scope");
    assert!(path.exists(), "{} not built", path.display());
    path
}

/// The example that stands in for the capture recorder.
pub fn fake_recorder() -> PathBuf {
    example("fake_recorder")
}

/// The fake ssh example.
pub fn fake_ssh() -> PathBuf {
    example("fake_ssh")
}

fn example(name: &str) -> PathBuf {
    let path = profile_dir().join("examples").join(name);
    assert!(
        path.exists(),
        "{} not built: run tools/test-agent.sh",
        path.display()
    );
    path
}

/// Waits until the lock of `port` in `data_dir` can be taken, and gives it back. A copy that was closed
/// may live on for a moment: a child that another test starts just then has one until its `exec`.
#[track_caller]
pub fn lock_comes_free(data_dir: &Path, port: &str) {
    let t0 = Instant::now();
    while let Err(why) = port_lock::take(data_dir, port) {
        assert!(t0.elapsed() < Duration::from_secs(15), "{why}");
        thread::sleep(Duration::from_millis(10));
    }
}

/// A server (`agent --config`) in the folder `dir`, once it serves on `dir/agent.sock`: data in
/// `dir/home`, sysfs in `dir/sys`, `ports` the `[[port]]` tables of its configuration, the
/// stand-in recorder in the modes `fake_modes`. Dropped, it is killed with its recorders.
pub fn serve(dir: &Path, ports: &str, fake_modes: &str) -> Kid {
    serve_by(Command::new(guard()), dir, ports, fake_modes)
}

/// [`serve`] on a disk that is full after some 100 kB of a file: neither the server nor a recorder
/// can write a longer one.
#[cfg(feature = "gui")]
pub fn serve_on_a_full_disk(dir: &Path, ports: &str, fake_modes: &str) -> Kid {
    let mut cmd = Command::new("sh");
    cmd.args(["-c", r#"trap '' XFSZ; ulimit -f 200; exec "$0" "$@""#])
        .arg(guard());
    serve_by(cmd, dir, ports, fake_modes)
}

fn serve_by(mut cmd: Command, dir: &Path, ports: &str, fake_modes: &str) -> Kid {
    let config = dir.join("agent.toml");
    let text = format!(
        "socket = '{}'\ndata_dir = '{}'\nsysfs = '{}'\n{}{ports}",
        dir.join("agent.sock").display(),
        dir.join("home").display(),
        dir.join("sys").display(),
        recorder_keys(dir, &fake_recorder()),
    );
    fs::write(&config, text).expect("agent.toml");
    cmd.args(["agent", "--config"])
        .arg(&config)
        .env("SCOPE_FAKE", fake_modes)
        .env("SCOPE_TEST_KILL_MS", "5000")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    let mut kid = Kid::spawn(cmd);
    let log = kid.child.stderr.take().expect("piped stderr");
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        for line in BufReader::new(log).lines().map_while(Result::ok) {
            let _ = tx.send(line);
        }
    });
    let deadline = Instant::now() + Duration::from_secs(15);
    let mut seen: Vec<String> = Vec::new();
    while !seen.last().is_some_and(|l| l.contains("serving on")) {
        let left = deadline.saturating_duration_since(Instant::now());
        match rx.recv_timeout(left) {
            Ok(line) => seen.push(line),
            Err(e) => panic!("the server does not serve ({e}): {seen:?}"),
        }
    }
    kid
}

/// The child `pid` has exited; it is not reaped (a zombie keeps its process group id taken).
#[expect(
    unsafe_code,
    reason = "libc FFI (waitid, mem::zeroed), each block with its SAFETY comment"
)]
pub fn exited(pid: u32) -> bool {
    let pid: libc::id_t = pid;
    // SAFETY: an all-zero siginfo_t is valid.
    let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
    // SAFETY: waitid(2) on our own child, with a valid siginfo_t.
    let rc = unsafe {
        libc::waitid(
            libc::P_PID,
            pid,
            &raw mut info,
            libc::WEXITED | libc::WNOHANG | libc::WNOWAIT,
        )
    };
    rc != 0 || info.si_signo == libc::SIGCHLD
}

/// SIGKILL to the process group `pgid`.
#[expect(
    unsafe_code,
    reason = "libc FFI (kill), each block with its SAFETY comment"
)]
pub fn kill_group(pgid: u32) {
    let pgid = libc::pid_t::try_from(pgid).unwrap();
    // SAFETY: kill(2) on a process group a test created.
    unsafe { libc::kill(-pgid, libc::SIGKILL) };
}

/// A child in a process group of its own, which ends with it and with the test.
pub struct Kid {
    pub child: Child,
    group: Group,
}

impl Kid {
    pub fn spawn(mut cmd: Command) -> Self {
        let group = Group::new();
        let child = group.spawn(&mut cmd).expect("spawn");
        Self { child, group }
    }

    /// Waits up to `limit` for the child to exit and kills what is left of its group; panics
    /// after `limit` (the drop then kills the group).
    pub fn wait_by(&mut self, limit: Duration) -> ExitStatus {
        let t0 = Instant::now();
        let status = loop {
            if let Some(status) = self.child.try_wait().expect("wait") {
                break status;
            }
            assert!(t0.elapsed() < limit, "child still running after {limit:?}");
            thread::sleep(Duration::from_millis(10));
        };
        self.group.signal(libc::SIGKILL);
        status
    }
}

impl Drop for Kid {
    fn drop(&mut self) {
        self.group.signal(libc::SIGKILL);
        let _ = self.child.wait();
    }
}
