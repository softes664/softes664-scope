// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! One run of a program, and the stand-in for the analyzer that the tests of the viewer start.

use std::cell::RefCell;
use std::process::Command;

use tempfile::TempDir;

use super::*;
use crate::gui::judge::states;

/// No wait of a test is longer.
pub const LIMIT: Duration = Duration::from_secs(20);

thread_local! {
    /// The analyzer that the viewer finds in the tests of this thread.
    static PROGRAM_HERE: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
}

/// The viewer finds `program`, or none, in the rest of the tests of this thread.
pub fn use_program(program: Option<&Path>) {
    PROGRAM_HERE.with(|p| *p.borrow_mut() = program.map(Path::to_owned));
}

pub(super) fn places() -> Places {
    let program = PROGRAM_HERE.with(|p| p.borrow().clone());
    Places {
        own: program.is_none().then(|| "/opt/scope".into()),
        named: program,
        path: Vec::new(),
    }
}

/// A shell script in a folder of its own that stands for the analyzer: it takes the analyzer's options
/// and has in `$run` which run it is (`A`, `B` or `AB`), in `$result` the path for the result and in
/// `$here` its folder.
pub struct StandIn {
    dir: TempDir,
}

/// Gives the result of the capture that the stand-in was made for.
pub const RIGHT: &str = r#"cp "$here/$run" "$result""#;

impl StandIn {
    /// The script with `body`.
    pub fn new(body: &str) -> Self {
        let it = Self {
            dir: tempfile::tempdir().unwrap(),
        };
        it.does(body);
        it
    }

    /// The capture of `state` ([`states::write`]) in `dir`, without its results, and a stand-in that
    /// gives them; also the recording of A.
    pub fn with_capture(state: &str, dir: &Path) -> (Self, PathBuf) {
        let recording = states::write(state, dir);
        (Self::with_results_of(&recording), recording)
    }

    /// The same for the capture of `recording`, whose results it takes away.
    pub fn with_results_of(recording: &Path) -> Self {
        let it = Self::new(RIGHT);
        for run in ["A", "B", "AB"] {
            let result = recording.with_file_name(format!("tx-100-{run}.result.txt"));
            if result.exists() {
                fs::rename(&result, it.path(run)).unwrap();
            }
        }
        it
    }

    /// Changes what the script does. It is written by a process of its own: a file that this one still
    /// has open, in a child that another test starts, could not be executed.
    pub fn does(&self, body: &str) {
        let script = format!(
            "#!/bin/sh\nhere='{}'\necho \"$*\" >> \"$here/log\"\n\
             while [ $# -gt 0 ]; do\n\
             case $1 in --net) run=$2;; --capture-a) run=AB;; --result) result=$2;; esac\n\
             shift 2\ndone\n{body}\n",
            self.dir.path().display()
        );
        let done = Command::new("sh")
            .args([
                "-c",
                r#"printf %s "$1" > "$2.new" && chmod 755 "$2.new" && mv "$2.new" "$2""#,
            ])
            .args([
                "sh".as_ref(),
                OsStr::new(&script),
                self.program().as_os_str(),
            ])
            .status();
        assert!(done.unwrap().success());
    }

    pub fn program(&self) -> PathBuf {
        self.path("analyzer")
    }

    /// The file `name` in its folder.
    pub fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    /// The arguments of each of its runs so far.
    pub fn runs(&self) -> Vec<String> {
        let log = fs::read_to_string(self.path("log")).unwrap_or_default();
        log.lines().map(str::to_owned).collect()
    }

    /// Waits until the script has written its process id to the file `name`.
    pub fn process(&self, name: &str) -> libc::pid_t {
        let mut pid = None;
        until("a process id", || {
            let text = fs::read_to_string(self.path(name)).unwrap_or_default();
            pid = text.strip_suffix('\n').and_then(|t| t.parse().ok());
            pid.is_some()
        });
        pid.unwrap()
    }
}

/// Waits until `is` holds.
///
/// # Panics
/// After [`LIMIT`], with `what`.
pub fn until(what: &str, mut is: impl FnMut() -> bool) {
    let t0 = Instant::now();
    while !is() {
        assert!(t0.elapsed() < LIMIT, "no {what} within {LIMIT:?}");
        thread::sleep(Duration::from_millis(5));
    }
}

/// The process `pid` runs, or has not been reaped.
#[expect(unsafe_code, reason = "libc FFI (kill), with its SAFETY comment")]
pub fn runs(pid: libc::pid_t) -> bool {
    // SAFETY: kill(2) with signal 0 only checks whether `pid` exists.
    unsafe { libc::kill(pid, 0) == 0 }
}

/// Waits until the program of `run` has ended.
fn wait(run: &mut Run) {
    until("end of the program", || run.is_over());
}

fn start(stand_in: &StandIn, temp: &TempDir) -> Run {
    let args = [("--net", OsString::from("A")), ("--odd", "a b\"$c".into())];
    Run::start(&stand_in.program(), &args, temp.path()).unwrap()
}

fn left_in(dir: &TempDir) -> usize {
    fs::read_dir(dir.path()).unwrap().count()
}

#[test]
fn a_run_gets_its_arguments_and_leaves_its_result() {
    let temp = tempfile::tempdir().unwrap();
    let stand_in = StandIn::new(r#"echo found > "$result"; echo one; echo two; exit 1"#);
    let mut run = start(&stand_in, &temp);
    wait(&mut run);
    let result = run.result();
    assert_eq!(fs::read_to_string(&result).unwrap(), "found\n");
    let line = format!("--net A --odd a b\"$c --result {}", result.display());
    assert_eq!(stand_in.runs(), [line]);
    assert_eq!(run.last_words(), "two");
    drop(run);
    assert_eq!(left_in(&temp), 0);
}

#[test]
fn the_last_words_are_of_stdout_then_of_stderr_then_the_status() {
    let temp = tempfile::tempdir().unwrap();
    for (body, words) in [
        ("echo why; echo; echo other >&2; exit 2", "why"),
        ("echo first >&2; echo other >&2; exit 2", "other"),
        ("exit 2", "it wrote no result (exit status: 2)"),
    ] {
        let stand_in = StandIn::new(body);
        let mut run = start(&stand_in, &temp);
        wait(&mut run);
        assert_eq!(run.last_words(), words);
        assert!(!run.result().exists());
    }
}

#[test]
fn a_long_output_does_not_stop_the_program() {
    let temp = tempfile::tempdir().unwrap();
    let long = "head -c 10000000 /dev/zero | tr '\\0' 'x'; echo; echo last";
    let stand_in = StandIn::new(long);
    let mut run = start(&stand_in, &temp);
    wait(&mut run);
    assert_eq!(run.last_words(), "last");
    assert!(run.stdout.lock().unwrap().len() <= LAST_LINE);
}

#[test]
fn a_dropped_run_leaves_no_process_and_no_folder() {
    let temp = tempfile::tempdir().unwrap();
    let body = r#"sleep 60 & echo $! > "$here/child"; echo $$ > "$here/own"; wait"#;
    let stand_in = StandIn::new(body);
    let mut run = start(&stand_in, &temp);
    let pids = [stand_in.process("own"), stand_in.process("child")];
    assert!(!run.is_over() && pids.iter().all(|&p| runs(p)));
    drop(run);
    until("end of both processes", || !pids.iter().any(|&p| runs(p)));
    assert_eq!(left_in(&temp), 0);
}

#[test]
fn a_program_that_cannot_be_started_is_named() {
    let temp = tempfile::tempdir().unwrap();
    let why = Run::start(Path::new("/nowhere/scope-analyze"), &[], temp.path()).err();
    let why = why.expect("no run");
    assert!(why.starts_with("cannot start scope-analyze: "), "{why}");
    assert_eq!(left_in(&temp), 0);
}

#[test]
fn the_program_is_the_named_one_then_that_beside_the_viewer_then_one_on_the_path() {
    let dir = tempfile::tempdir().unwrap();
    let folder = |name: &str| {
        let folder = dir.path().join(name);
        fs::create_dir(&folder).unwrap();
        folder
    };
    let (own, first, second) = (folder("own"), folder("first"), folder("second"));
    let put = |at: &Path, mode| {
        fs::write(at, "").unwrap();
        fs::set_permissions(at, fs::Permissions::from_mode(mode)).unwrap();
    };
    let path = std::env::join_paths([Path::new("bin"), &first, &second]).unwrap();
    let viewer = own.join("softes664-scope");
    let places = || Places::new(None, Some(&viewer), Some(&path));
    let program = || places().program();
    assert_eq!(program(), None);
    let missing = places().missing();
    assert_eq!(missing, format!("put scope-analyze into {}", own.display()));

    put(&second.join(PROGRAM), 0o755);
    put(&first.join(PROGRAM), 0o644);
    assert_eq!(program(), Some(second.join(PROGRAM)), "that can be run");
    put(&own.join(PROGRAM), 0o755);
    assert_eq!(program(), Some(own.join(PROGRAM)));

    let named = dir.path().join("mine");
    let places = Places::new(Some(named.clone().into()), Some(&viewer), Some(&path));
    assert_eq!(places.program(), None, "no other one is taken");
    let missing = places.missing();
    let want = format!("SCOPE_ANALYZER: {} cannot be run", named.display());
    assert_eq!(missing, want);
    put(&named, 0o755);
    assert_eq!(places.program(), Some(named));
}
