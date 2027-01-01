// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Command-line behaviour of `softes664-scope`.

use std::fmt::Write as _;
use std::fs;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{ChildStderr, ChildStdin, ChildStdout, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use assert_cmd::Command;
use predicates::prelude::*;

mod capture;
mod check;
mod computer_stamps;
mod pack_info;
mod recording_info;
mod reserve;
mod send;
mod smoke;

// Shared with the unit tests of the binary crate, which has no library.
#[path = "../../src/agent/test_group.rs"]
mod test_group;

#[path = "../../src/test_data.rs"]
mod test_data;

use test_data::{AUTO, fixed, recordable_card, recorder_keys, stamped_by_the_computer, table_of};
use test_group::{ENDING, Group, start_with};

fn scope() -> Command {
    let mut c = Command::cargo_bin("softes664-scope").expect("binary built");
    c.env("SCOPE_NO_WINDOW", "1");
    c
}

#[test]
fn help_lists_the_three_subcommands() {
    scope()
        .arg("--help")
        .assert()
        .success()
        .stdout(predicate::str::contains("view"))
        .stdout(predicate::str::contains("pack"))
        .stdout(predicate::str::contains("info"));
}

#[test]
fn unknown_first_argument_suggests_view() {
    scope()
        .arg("tx_100.pcap")
        .assert()
        .failure()
        .stderr(predicate::str::contains("view <PATH>"));
}

#[test]
fn unknown_option_suggests_view() {
    scope()
        .arg("--bogus")
        .assert()
        .failure()
        .stderr(predicate::str::contains("view <PATH>"));
}

/// `tests/data` of the repo.
fn data() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/data")
}

/// An empty scratch directory.
fn tempdir(name: &str) -> PathBuf {
    let d = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("cli")
        .join(name);
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

// `view` with a file that opens starts the window, so the tests only take the paths that
// end before any window shows; each has a timeout in case one ever does.

#[cfg(feature = "gui")]
#[test]
fn view_on_a_missing_file_names_it_without_a_window() {
    let dir = tempdir("view-missing");
    let path = dir.join("absent.scope.pcapng");
    scope()
        .arg("view")
        .arg(&path)
        .timeout(Duration::from_secs(20))
        .assert()
        .code(1)
        .stderr(predicate::str::contains("absent.scope.pcapng"));
}

#[cfg(feature = "gui")]
#[test]
fn view_on_a_junk_file_names_it_without_a_window() {
    let dir = tempdir("view-junk");
    let path = dir.join("junk.pcap");
    fs::write(&path, b"not a capture").unwrap();
    scope()
        .arg("view")
        .arg(&path)
        .timeout(Duration::from_secs(20))
        .assert()
        .code(1)
        .stderr(predicate::str::contains("junk.pcap"));
}

#[cfg(not(feature = "gui"))]
#[test]
fn view_without_gui_exits_2() {
    scope()
        .assert()
        .code(2)
        .stderr(predicate::str::contains("built without GUI"));
    scope()
        .arg("view")
        .assert()
        .code(2)
        .stderr(predicate::str::contains("built without GUI"));
}

/// A temp dir with an agent's configuration (the port `cap0`, its sysfs and data folder `home`)
/// and the folders of a client (`user`: its home, `tmp`: its temp folder).
struct CaptureEnv {
    dir: tempfile::TempDir,
}

impl CaptureEnv {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path();
        for folder in ["home", "user", "tmp", "sys/class/net/cap0"] {
            fs::create_dir_all(p.join(folder)).unwrap();
        }
        fs::write(p.join("sys/class/net/cap0/operstate"), "up\n").unwrap();
        fs::write(p.join("sys/class/net/cap0/card"), fixed(100)).unwrap();
        recordable_card(&p.join("sys/class/net/cap0"));
        // The stand-in recorder and the binary through links in the temp dir: every guard, fake and
        // server then shows the temp dir in `ps` (see `leftovers`).
        std::os::unix::fs::symlink(Self::built("fake_recorder"), p.join("recorder")).unwrap();
        std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_softes664-scope"), p.join("scope")).unwrap();
        let config = format!(
            "socket = '{0}/agent.sock'\ndata_dir = '{0}/home'\n\
             sysfs = '{0}/sys'\n{1}[[port]]\nname = \"cap0\"\nend_system = \"es-1\"\n\
             network = \"A\"\n",
            p.display(),
            recorder_keys(p, &p.join("recorder")),
        );
        fs::write(p.join("agent.toml"), config).unwrap();
        Self { dir }
    }

    /// With a second End System, `es-2`, on the ports `pb` (network B) and `pa` (network A).
    fn with_two_end_systems() -> Self {
        let env = Self::new();
        let path = env.path("agent.toml");
        let mut config = fs::read_to_string(&path).unwrap();
        for (port, network) in [("pb", "B"), ("pa", "A")] {
            let sys = env.path("sys/class/net").join(port);
            fs::create_dir_all(&sys).unwrap();
            fs::write(sys.join("operstate"), "up\n").unwrap();
            fs::write(sys.join("card"), fixed(100)).unwrap();
            recordable_card(&sys);
            writeln!(
                config,
                "[[port]]\nname = \"{port}\"\nend_system = \"es-2\"\n\
                 network = \"{network}\""
            )
            .unwrap();
        }
        fs::write(path, config).unwrap();
        env
    }

    /// A server whose stand-in recorder has the modes `fake` (`SCOPE_FAKE`), once it serves.
    fn serve(&self, fake: &str) -> Job {
        self.serve_killing(fake, 5000)
    }

    /// [`CaptureEnv::serve`], a recorder getting `ms` ms to end before it is killed.
    fn serve_killing(&self, fake: &str, ms: u32) -> Job {
        let mut cmd = std::process::Command::new(self.path("scope"));
        cmd.args(["agent", "--config"])
            .arg(self.path("agent.toml"))
            .env("SCOPE_FAKE", fake)
            .env("SCOPE_TEST_KILL_MS", ms.to_string());
        let mut server = Job::spawn(cmd);
        server.until("agent: serving on ");
        server
    }

    /// Processes of this test still running (servers, guards, fakes).
    fn leftovers(&self) -> Vec<String> {
        processes_with(&self.dir.path().display().to_string())
    }

    /// Waits up to 6 s for `leftovers` to be empty; no private folder of a tunnel may be left.
    #[track_caller]
    fn assert_no_leftovers(&self) {
        let t0 = Instant::now();
        while !self.leftovers().is_empty() {
            assert!(
                t0.elapsed() < Duration::from_secs(6),
                "left behind: {:?}",
                self.leftovers()
            );
            thread::sleep(Duration::from_millis(50));
        }
        let folders: Vec<_> = fs::read_dir(self.path("tmp")).unwrap().collect();
        assert!(folders.is_empty(), "{folders:?}");
    }

    fn path(&self, rel: &str) -> PathBuf {
        self.dir.path().join(rel)
    }

    /// An example of this crate, built by `tools/test-agent.sh`.
    fn built(example: &str) -> PathBuf {
        let path = Path::new(env!("CARGO_BIN_EXE_softes664-scope"))
            .parent()
            .unwrap()
            .join("examples")
            .join(example);
        assert!(
            path.exists(),
            "{} not built: run tools/test-agent.sh",
            path.display()
        );
        path
    }

    /// The server's address on this machine.
    fn unix(&self) -> String {
        format!("unix://{}", self.path("agent.sock").display())
    }

    /// The server's address on a host that only the fake ssh reaches.
    fn ssh(&self) -> String {
        format!(
            "ssh://nobody@bench.invalid{}",
            self.path("agent.sock").display()
        )
    }

    /// The client; its ssh is the fake one, which contacts no host.
    fn command(&self) -> std::process::Command {
        let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_softes664-scope"));
        cmd.env("SCOPE_SSH", Self::built("fake_ssh"))
            .env("SCOPE_FAKE_SSH", "")
            .env_remove("SCOPE_RESERVATION")
            .env("HOME", self.path("user"))
            .env("TMPDIR", self.path("tmp"));
        cmd
    }

    /// `file` of the port `cap0` in the fake sysfs.
    fn cap0(&self, file: &str) -> PathBuf {
        self.path("sys/class/net/cap0").join(file)
    }

    /// The setting of the card of `cap0`.
    fn card(&self) -> String {
        let text = fs::read_to_string(self.cap0("card")).unwrap();
        text.trim().to_owned()
    }

    /// What the agent asked of the card of `cap0`, in order.
    fn card_log(&self) -> Vec<String> {
        let text = fs::read_to_string(self.cap0("card.log")).unwrap();
        text.lines().map(str::to_owned).collect()
    }

    /// The files of the capture `out` on the client's side, by name.
    fn outputs(&self) -> Vec<String> {
        let files = fs::read_dir(self.path("")).unwrap();
        let mut names: Vec<String> = files
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|name| name.starts_with("out"))
            .collect();
        names.sort();
        names
    }

    /// Capture files left on the "host".
    fn host_files(&self) -> Vec<String> {
        fs::read_dir(self.path("home/captures")).map_or_default(|rd| {
            rd.map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .collect()
        })
    }
}

/// The numbers before ` frames` in `text`, in order.
fn frame_counts(text: &str) -> Vec<usize> {
    let number = |before: &str| before.rsplit(' ').next()?.parse().ok();
    let pieces: Vec<&str> = text.split(" frames").collect();
    let before = &pieces[..pieces.len() - 1];
    before.iter().filter_map(|piece| number(piece)).collect()
}

/// How long a test waits for one thing to happen.
const WAIT: Duration = Duration::from_secs(30);

/// A child in its own process group, its output kept. Dropped, it is killed with its group.
struct Job {
    child: std::process::Child,
    group: Group,
    stdout: mpsc::Receiver<String>,
    stderr: mpsc::Receiver<String>,
    /// The lines of stderr read so far.
    log: Vec<String>,
}

/// A [`Job`] that has exited.
struct Ended {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

impl Job {
    fn spawn(cmd: std::process::Command) -> Self {
        Self::reading(Self::unread(cmd))
    }

    /// The job of [`Job::unread`], whose output is read from now on.
    fn reading((mut job, stdout, stderr): (Self, ChildStdout, ChildStderr)) -> Self {
        job.stdout = lines_of(stdout);
        job.stderr = lines_of(stderr);
        job
    }

    /// A job with an input, with the writing end of it.
    fn with_input(cmd: std::process::Command) -> (Self, ChildStdin) {
        let mut job = Self::reading(Self::start(cmd, Stdio::piped()));
        let input = job.child.stdin.take().unwrap();
        (job, input)
    }

    /// A job whose output nobody reads, with the reading ends of its stdout and stderr.
    fn unread(cmd: std::process::Command) -> (Self, ChildStdout, ChildStderr) {
        Self::start(cmd, Stdio::null())
    }

    fn start(mut cmd: std::process::Command, input: Stdio) -> (Self, ChildStdout, ChildStderr) {
        cmd.stdin(input)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let group = Group::new();
        let mut child = group.spawn(&mut cmd).unwrap();
        let (stdout, stderr) = (child.stdout.take().unwrap(), child.stderr.take().unwrap());
        let job = Self {
            child,
            group,
            stdout: mpsc::channel().1,
            stderr: mpsc::channel().1,
            log: Vec::new(),
        };
        (job, stdout, stderr)
    }

    /// Reads stderr up to a line that holds `text`.
    #[track_caller]
    fn until(&mut self, text: &str) {
        let deadline = Instant::now() + WAIT;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.stderr.recv_timeout(left) {
                Ok(line) => {
                    let found = line.contains(text);
                    self.log.push(line);
                    if found {
                        return;
                    }
                }
                Err(e) => panic!("no {text:?} ({e}): {:?}", self.log),
            }
        }
    }

    /// Ctrl-C in a terminal: SIGINT to the whole foreground process group.
    fn ctrl_c(&self) {
        self.signal(libc::SIGINT);
    }

    /// `sig` to the job's process group.
    fn signal(&self, sig: libc::c_int) {
        self.group.signal(sig);
    }

    /// Waits until the child has exited and its output is closed.
    #[track_caller]
    fn end(mut self) -> Ended {
        let deadline = Instant::now() + 2 * WAIT;
        // Both end when every holder of the pipes has exited; the child is reaped after that.
        let rest = |rx: &mpsc::Receiver<String>, seen: &mut Vec<String>| loop {
            match rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
                Ok(line) => seen.push(line),
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
                Err(e) => panic!("still running ({e}): {seen:?}"),
            }
        };
        let mut stdout = Vec::new();
        rest(&self.stderr, &mut self.log);
        rest(&self.stdout, &mut stdout);
        let status = loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                break status;
            }
            assert!(Instant::now() < deadline, "still running: {:?}", self.log);
            thread::sleep(Duration::from_millis(10));
        };
        Ended {
            code: status.code(),
            stdout: stdout.join("\n"),
            stderr: self.log.join("\n"),
        }
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        self.group.signal(libc::SIGKILL);
        let _ = self.child.wait();
    }
}

/// The lines of `from`, read on a thread of their own.
fn lines_of(from: impl Read + Send + 'static) -> mpsc::Receiver<String> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        for line in BufReader::new(from).lines().map_while(Result::ok) {
            if tx.send(line).is_err() {
                return;
            }
        }
    });
    rx
}

/// Processes whose command line contains `token`.
fn processes_with(token: &str) -> Vec<String> {
    let ps = std::process::Command::new("ps")
        .args(["-axww", "-o", "pid=,command="])
        .output()
        .expect("ps");
    String::from_utf8_lossy(&ps.stdout)
        .lines()
        .filter(|l| l.contains(token))
        .map(str::to_string)
        .collect()
}
