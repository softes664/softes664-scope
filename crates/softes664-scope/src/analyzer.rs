// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The analyzer as a program of its own: where it is ([`Places`]), one run of it ([`Run`]), and all runs
//! on a capture, with their results beside it ([`Job`]).

use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::Read;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{ChildStdout, Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use crate::private_folder::PrivateFolder;
use crate::process::Process;

mod job;

pub use job::{Job, Report, Setup};

/// Environment variable that names the program.
const PROGRAM_ENV: &str = "SCOPE_ANALYZER";
/// Its name beside the viewer and on the path.
const PROGRAM: &str = "scope-analyze";
/// Bytes of the end of stdout that are kept.
const LAST_LINE: usize = 4096;
/// After the program has ended, the longest wait for the rest of what it wrote.
const OUTPUT_WAIT: Duration = Duration::from_secs(2);

/// Where the program is looked for.
#[derive(Debug, Clone, Default)]
pub struct Places {
    /// The one named by `SCOPE_ANALYZER`: no other is looked for.
    named: Option<PathBuf>,
    /// The folder of the viewer's own program.
    own: Option<PathBuf>,
    /// The folders of `PATH`.
    path: Vec<PathBuf>,
}

impl Places {
    /// Those of this system. In a test the one of `tests::use_program` alone, so that no test starts
    /// an analyzer that is installed.
    #[must_use]
    pub fn of_system() -> Self {
        #[cfg(test)]
        return tests::places();
        #[cfg(not(test))]
        {
            let own = std::env::current_exe().ok();
            // a link to the viewer leads to the folder that holds both
            let own = own.map(|p| fs::canonicalize(&p).unwrap_or(p));
            Self::new(
                std::env::var_os(PROGRAM_ENV),
                own.as_deref(),
                std::env::var_os("PATH").as_deref(),
            )
        }
    }

    /// From the value of `SCOPE_ANALYZER`, the viewer's program and the value of `PATH`.
    fn new(named: Option<OsString>, own: Option<&Path>, path: Option<&OsStr>) -> Self {
        let path = path.map(|p| std::env::split_paths(p).collect());
        Self {
            named: named.filter(|n| !n.is_empty()).map(PathBuf::from),
            own: own.and_then(Path::parent).map(Path::to_owned),
            path: path.unwrap_or_default(),
        }
    }

    /// The program, by its whole path; `None` when there is none that can be run.
    #[must_use]
    pub fn program(&self) -> Option<PathBuf> {
        if let Some(named) = &self.named {
            return can_run(named).then(|| std::path::absolute(named).ok())?;
        }
        // a relative folder of the path would mean another one in every working folder
        let folders = self.own.iter().chain(&self.path);
        let mut programs = folders.filter(|f| f.is_absolute()).map(|f| f.join(PROGRAM));
        programs.find(|p| can_run(p))
    }

    /// Why there is none, and what to do.
    #[must_use]
    pub fn missing(&self) -> String {
        match (&self.named, &self.own) {
            (Some(named), _) => {
                format!("{PROGRAM_ENV}: {} cannot be run", named.display())
            }
            (None, Some(own)) => format!("put {PROGRAM} into {}", own.display()),
            (None, None) => format!("no {PROGRAM} on the PATH"),
        }
    }
}

/// Whether `path` is a file that somebody may execute.
fn can_run(path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

/// A run of the program. Dropped, it kills the program with its group and removes the folder.
pub struct Run {
    // before the folder: fields are dropped in this order
    process: Process,
    /// The end of stdout.
    stdout: Arc<Mutex<Vec<u8>>>,
    /// Disconnected once stdout is read to its end.
    stdout_done: Receiver<()>,
    /// When the program was found ended, and how it did.
    ended: Option<(Instant, Option<ExitStatus>)>,
    folder: PrivateFolder,
}

impl Run {
    /// Starts `program` with `args` and `--result` for a new file in a new private folder in `temp`.
    ///
    /// # Errors
    /// Why there is no folder or no program running.
    pub fn start(program: &Path, args: &[(&str, OsString)], temp: &Path) -> Result<Self, String> {
        let in_temp = |e| format!("a folder in {}: {e}", temp.display());
        let temp = std::path::absolute(temp).map_err(in_temp)?;
        let folder = PrivateFolder::make(&temp).map_err(in_temp)?;
        let mut command = Command::new(program);
        for (option, value) in args {
            command.arg(option).arg(value);
        }
        command.arg("--result").arg(result_in(&folder));
        command.stdin(Stdio::null()).stdout(Stdio::piped());
        let mut process = Process::spawn(command)?;
        let out = process.take_stdout().expect("piped stdout");
        let stdout = Arc::new(Mutex::new(Vec::new()));
        let kept = Arc::clone(&stdout);
        let (done, stdout_done) = mpsc::channel();
        thread::spawn(move || {
            let _done = done;
            keep_last(out, &kept);
        });
        Ok(Self {
            process,
            stdout,
            stdout_done,
            ended: None,
            folder,
        })
    }

    /// Whether the program has ended and all it wrote is read; does not wait.
    pub fn is_over(&mut self) -> bool {
        if self.ended.is_none() && self.process.exited() {
            let status = self.process.reap();
            self.ended = Some((Instant::now(), status));
        }
        let Some((since, _)) = self.ended else {
            return false;
        };
        let read = self.stdout_done.recv_timeout(Duration::ZERO)
            == Err(RecvTimeoutError::Disconnected)
            && self.process.wait_stderr(Duration::ZERO);
        read || since.elapsed() >= OUTPUT_WAIT
    }

    /// The file it was to write its result to.
    #[must_use]
    pub fn result(&self) -> PathBuf {
        result_in(&self.folder)
    }

    /// The last line it wrote, to stdout or else to stderr, or how it ended when it wrote none.
    #[must_use]
    pub fn last_words(&self) -> String {
        let stdout = self.stdout.lock().map_or_default(|b| b.clone());
        let stdout = String::from_utf8_lossy(&stdout).into_owned();
        let last = |text: &str| {
            let mut lines = text.lines().map(str::trim).rev();
            lines.find(|l| !l.is_empty()).map(str::to_owned)
        };
        let said = last(&stdout).or_else(|| last(&self.process.stderr_tail()));
        said.unwrap_or_else(|| match self.ended {
            Some((_, Some(status))) => format!("it wrote no result ({status})"),
            _ => "it wrote no result".to_owned(),
        })
    }
}

fn result_in(folder: &PrivateFolder) -> PathBuf {
    folder.path().join("result.txt")
}

/// Reads `out` to its end and keeps its last [`LAST_LINE`] bytes in `kept`.
fn keep_last(mut out: ChildStdout, kept: &Mutex<Vec<u8>>) {
    let mut piece = vec![0; 64 << 10];
    loop {
        let n = match out.read(&mut piece) {
            Ok(0) => return,
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return,
        };
        let Ok(mut kept) = kept.lock() else { return };
        kept.extend_from_slice(&piece[..n]);
        let more = kept.len().saturating_sub(LAST_LINE);
        kept.drain(..more);
    }
}

#[cfg(test)]
pub mod tests;
