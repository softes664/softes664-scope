// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The host's `tcpdump`: its arguments, the guarded child per capture port, its exit summary and
//! its time stamp type listing.

use std::io::{self, Read};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

/// The tcpdump when the configuration names none.
pub const DEFAULT_TCPDUMP: &str = "/usr/bin/tcpdump";

/// Hidden subcommand that runs tcpdump under the guard.
pub const GUARD_SUBCOMMAND: &str = "agent-guard";

/// Kernel buffer for tcpdump's `-B`, in KiB.
const BUFFER_KIB: &str = "16384";

/// How long `tcpdump -J` may take before the port counts as without HW stamps.
const LIST_TIMEOUT: Duration = Duration::from_secs(5);

/// tcpdump's arguments for capturing `port`: the card's stamps, in ns, pcap to stdout,
/// packet-buffered; a non-empty `filter` goes as one argument after `--`.
#[must_use]
pub fn tcpdump_args(port: &str, filter: &str) -> Vec<String> {
    let mut args: Vec<String> = [
        "-i",
        port,
        "-j",
        "adapter_unsynced",
        "--time-stamp-precision=nano",
        "-B",
        BUFFER_KIB,
        "-U",
        "-w",
        "-",
    ]
    .map(String::from)
    .into();
    if !filter.is_empty() {
        args.push("--".into());
        args.push(filter.into());
    }
    args
}

/// The command running `tcpdump` on `port` with [`tcpdump_args`] under the guard `guard` (our own
/// binary): stdin null, stdout and stderr piped.
#[must_use]
pub fn guard_command(guard: &Path, tcpdump: &Path, port: &str, filter: &str) -> Command {
    let mut cmd = Command::new(guard);
    cmd.args([GUARD_SUBCOMMAND, "--"])
        .arg(tcpdump)
        .args(tcpdump_args(port, filter))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    cmd
}

/// The command listing the time stamp types of `port` (`tcpdump -J -i <port>`).
#[must_use]
pub fn tstamp_command(tcpdump: &Path, port: &str) -> Command {
    let mut cmd = Command::new(tcpdump);
    cmd.args(["-J", "-i", port]);
    cmd
}

/// Whether the `-J` run of `cmd` lists `adapter_unsynced`; a failure, a timeout or "cannot be set"
/// gives false.
#[must_use]
pub fn hw_stamps(mut cmd: Command) -> bool {
    let child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn();
    let Ok(mut child) = child else {
        return false;
    };
    // Read both pipes on threads, so a full pipe cannot stall the child while we poll it.
    let out = child.stdout.take().map(read_all);
    let err = child.stderr.take().map(read_all);
    let deadline = Instant::now() + LIST_TIMEOUT;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(10)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
    };
    let mut text = String::new();
    for reader in [out, err].into_iter().flatten() {
        text.push_str(&reader.join().unwrap_or_default());
    }
    status.is_some_and(|s| s.success()) && parse_tstamp_types(&text)
}

/// Reads a pipe to its end on a thread (lossy UTF-8).
fn read_all<R: Read + Send + 'static>(mut r: R) -> thread::JoinHandle<String> {
    thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = r.read_to_end(&mut buf);
        String::from_utf8_lossy(&buf).into_owned()
    })
}

/// Whether a `tcpdump -J` listing (stdout and stderr) offers `adapter_unsynced`.
#[must_use]
pub fn parse_tstamp_types(output: &str) -> bool {
    output
        .lines()
        .any(|l| l.split_whitespace().next() == Some("adapter_unsynced"))
}

/// A port's drops from tcpdump's exit summary in its stderr: `dropped by kernel` plus `dropped by
/// interface` (0 when that line is absent); `None` when any of the captured, received or kernel
/// lines is missing (the child was killed).
#[must_use]
pub fn parse_drops(stderr: &str) -> Option<u64> {
    let (mut captured, mut received, mut kernel, mut interface) = (None, None, None, None);
    for line in stderr.lines() {
        let Some((count, rest)) = line.trim().split_once(' ') else {
            continue;
        };
        let Ok(n) = count.parse::<u64>() else {
            continue;
        };
        let Some(what) = rest
            .strip_prefix("packets ")
            .or_else(|| rest.strip_prefix("packet "))
        else {
            continue;
        };
        match what {
            "captured" => captured = Some(n),
            "received by filter" => received = Some(n),
            "dropped by kernel" => kernel = Some(n),
            "dropped by interface" => interface = Some(n),
            _ => {}
        }
    }
    captured?;
    received?;
    Some(kernel? + interface.unwrap_or(0))
}

/// Asks the guard `child` (from [`guard_command`]) to stop tcpdump: SIGTERM, on which the guard
/// sends SIGINT to tcpdump and SIGKILL after 5 s. Nothing when the guard has already exited.
///
/// # Errors
/// The `kill` or wait error.
#[expect(
    unsafe_code,
    reason = "libc FFI (kill), each block with its SAFETY comment"
)]
pub fn stop_guard(child: &mut Child) -> io::Result<()> {
    // Not after the guard was reaped: its pid may belong to another process by then.
    if child.try_wait()?.is_some() {
        return Ok(());
    }
    let pid = libc::pid_t::try_from(child.id()).map_err(io::Error::other)?;
    // SAFETY: kill(2) on our own unreaped child.
    if unsafe { libc::kill(pid, libc::SIGTERM) } == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

/// Paths of the built binaries and child helpers for the unit tests.
#[cfg(test)]
pub(crate) mod test_bins {
    use std::fs;
    use std::io::{BufRead, BufReader, Read};
    use std::path::{Path, PathBuf};
    use std::process::{Child, Command, ExitStatus, Stdio};
    use std::sync::mpsc;
    use std::thread;
    use std::time::{Duration, Instant};

    use crate::agent::test_group::Group;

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

    /// The fake tcpdump example.
    pub fn fake() -> PathBuf {
        example("fake_tcpdump")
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

    /// A server (`agent --config`) in the folder `dir`, once it serves on `dir/agent.sock`: data in
    /// `dir/home`, sysfs in `dir/sys`, `ports` the `[[port]]` tables of its configuration, the fake
    /// tcpdump in the modes `fake`. Dropped, it is killed with its tcpdumps.
    pub fn serve(dir: &Path, ports: &str, fake_modes: &str) -> Kid {
        let config = dir.join("agent.toml");
        let text = format!(
            "socket = '{}'\ndata_dir = '{}'\ntcpdump = '{}'\nsysfs = '{}'\n{ports}",
            dir.join("agent.sock").display(),
            dir.join("home").display(),
            fake().display(),
            dir.join("sys").display(),
        );
        fs::write(&config, text).expect("agent.toml");
        let mut cmd = Command::new(guard());
        cmd.args(["agent", "--config"])
            .arg(&config)
            .env("SCOPE_FAKE", fake_modes)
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

    /// Reads `r` to its end on a thread; panics when that takes longer than `limit`.
    pub fn read_by<R: Read + Send + 'static>(mut r: R, limit: Duration) -> Vec<u8> {
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = r.read_to_end(&mut buf);
            let _ = tx.send(buf);
        });
        rx.recv_timeout(limit)
            .unwrap_or_else(|_| panic!("pipe still open after {limit:?}"))
    }

    /// Reads exactly `n` bytes of `r` on a thread; panics when they do not come within `limit`.
    pub fn read_exact_by<R: Read + Send + 'static>(mut r: R, n: usize, limit: Duration) -> R {
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let mut buf = vec![0u8; n];
            let ok = r.read_exact(&mut buf).is_ok();
            let _ = tx.send((r, ok));
        });
        match rx.recv_timeout(limit) {
            Ok((r, true)) => r,
            Ok((_, false)) => panic!("pipe ended before {n} bytes"),
            Err(e) => panic!("{n} bytes not read within {limit:?}: {e}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::process::ExitStatus;

    use super::test_bins::{Kid, read_by, read_exact_by};
    use super::*;

    /// Deadline of a test child.
    const LIMIT: Duration = Duration::from_secs(15);

    const LISTING_HW: &str = "Time stamp types for cap0 (use option -j to set):\n  host (Host)\n  \
        adapter (Adapter)\n  adapter_unsynced (Adapter, not synced with system time)\n";
    const LISTING_HOST: &str = "Time stamp types for cap0 (use option -j to set):\n  host (Host)\n";
    const CANNOT_SET: &str = "Time stamp type cannot be set for lo\n";

    #[test]
    fn summary_plural() {
        let s = "tcpdump: listening on cap0, link-type EN10MB (Ethernet), snapshot length 262144 \
            bytes\n2240 packets captured\n2241 packets received by filter\n3 packets dropped by \
            kernel\n2 packets dropped by interface\n";
        assert_eq!(parse_drops(s), Some(5));
    }

    #[test]
    fn summary_singular_without_interface_line() {
        let s = "1 packet captured\n1 packet received by filter\n1 packet dropped by kernel\n";
        assert_eq!(parse_drops(s), Some(1));
    }

    #[test]
    fn summary_missing_is_unknown() {
        assert_eq!(parse_drops(""), None);
        let listening = "tcpdump: listening on cap0, link-type EN10MB (Ethernet), snapshot length \
            262144 bytes\n";
        assert_eq!(parse_drops(listening), None);
        // Cut off before the kernel line.
        assert_eq!(
            parse_drops("5 packets captured\n5 packets received by filter\n"),
            None
        );
        // No captured line.
        assert_eq!(
            parse_drops("5 packets received by filter\n0 packets dropped by kernel\n"),
            None
        );
    }

    #[test]
    fn tstamp_types() {
        assert!(parse_tstamp_types(LISTING_HW));
        assert!(!parse_tstamp_types(LISTING_HOST));
        assert!(!parse_tstamp_types(CANNOT_SET));
        assert!(!parse_tstamp_types(""));
    }

    #[test]
    fn args_exact() {
        assert_eq!(
            tcpdump_args("cap0", "ether src 02:00:00:00:00:01"),
            [
                "-i",
                "cap0",
                "-j",
                "adapter_unsynced",
                "--time-stamp-precision=nano",
                "-B",
                "16384",
                "-U",
                "-w",
                "-",
                "--",
                "ether src 02:00:00:00:00:01",
            ]
        );
    }

    #[test]
    fn args_without_filter_end_after_output() {
        let args = tcpdump_args("cap0", "");
        assert_eq!(args.last().map(String::as_str), Some("-"));
        assert!(!args.iter().any(|a| a == "--"));
    }

    /// The guard with the fake on `port` in `fake` mode, in a process group of its own.
    fn guarded(port: &str, filter: &str, fake: &str) -> Kid {
        let bin = test_bins::fake();
        let mut cmd = guard_command(&test_bins::guard(), &bin, port, filter);
        cmd.env("SCOPE_FAKE", fake);
        Kid::spawn(cmd)
    }

    fn run_fake(port: &str, filter: &str, fake: &str) -> (Vec<u8>, String, ExitStatus) {
        let mut kid = guarded(port, filter, fake);
        let out = kid.child.stdout.take().unwrap();
        let err = kid.child.stderr.take().unwrap();
        let err = thread::spawn(move || read_by(err, LIMIT));
        let out = read_by(out, LIMIT);
        let err = String::from_utf8_lossy(&err.join().unwrap()).into_owned();
        (out, err, kid.wait_by(LIMIT))
    }

    #[test]
    fn filter_starting_with_dash_is_an_expression() {
        let (out, err, _) = run_fake("p", "-z foo", "p=exit_after:0");
        assert!(err.contains(r#"filter: "-z foo""#), "{err}");
        assert!(err.contains(r#""--", "-z foo"]"#), "{err}");
        assert_eq!(out.len(), 24, "header only");
    }

    #[test]
    fn guarded_fake_streams_records() {
        let (out, err, status) = run_fake("p", "", "p=exit_after:3");
        assert_eq!(&out[..4], &[0x4d, 0x3c, 0xb2, 0xa1], "ns magic");
        assert!(out.len() > 24 + 3 * 16, "three records");
        assert!(err.contains("listening on p"), "{err}");
        assert!(!status.success());
    }

    #[test]
    fn stop_gives_a_summary() {
        let mut kid = guarded("p", "", "p=idle");
        let out = kid.child.stdout.take().unwrap();
        let _out = read_exact_by(out, 24, LIMIT);
        stop_guard(&mut kid.child).unwrap();
        let err =
            String::from_utf8_lossy(&read_by(kid.child.stderr.take().unwrap(), LIMIT)).into_owned();
        assert!(kid.wait_by(LIMIT).success(), "{err}");
        assert_eq!(parse_drops(&err), Some(0), "{err}");
        // A second stop after the exit is harmless.
        stop_guard(&mut kid.child).unwrap();
    }

    #[test]
    fn hw_stamps_from_the_fake() {
        let fake = test_bins::fake();
        let check = |mode: &str| {
            let mut cmd = tstamp_command(&fake, "p");
            cmd.env("SCOPE_FAKE", format!("p={mode}"));
            hw_stamps(cmd)
        };
        assert!(check("idle"));
        assert!(check("tstamp_fallback"));
        assert!(!check("nohw"));
        // `fail_start` fails the capture only.
        assert!(check("fail_start"));
        // A listing that fails, even with the type in it.
        assert!(!check("list_fail"));
        assert!(!check("list_empty"));
        assert!(!hw_stamps(tstamp_command(
            Path::new("/nonexistent/tcpdump"),
            "p"
        )));
    }

    #[test]
    fn hanging_listing_counts_as_no_hw_stamps_after_five_seconds() {
        let mut cmd = tstamp_command(&test_bins::fake(), "p");
        cmd.env("SCOPE_FAKE", "p=list_hang");
        let t0 = Instant::now();
        assert!(!hw_stamps(cmd));
        let took = t0.elapsed();
        assert!(took >= LIST_TIMEOUT, "{took:?}");
        assert!(took < LIST_TIMEOUT + Duration::from_secs(5), "{took:?}");
    }
}
