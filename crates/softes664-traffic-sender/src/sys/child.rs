// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Programs of the system that this one runs, by their paths: the `PATH` of a caller is not asked.

use std::os::unix::process::CommandExt as _;
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use softes664_capture_agent::ends::OsError;

use super::failed;

/// The longest time for a program. The time that the unit has for its end (`TimeoutStopSec`) holds the sum of
/// those that a put-back runs.
const WITHIN: Duration = Duration::from_secs(20);

/// The time between two looks whether one has ended.
const LOOK_EVERY: Duration = Duration::from_millis(5);

/// Where the systems we know have tc(8): Debian and its like, Arch.
const TC: [&str; 2] = ["/usr/sbin/tc", "/usr/bin/tc"];

/// Runs `tc` with `arguments` and gives what it prints.
pub(super) fn tc(arguments: &[&str]) -> Result<String, OsError> {
    run("tc", TC, arguments, WITHIN)
}

/// Runs the program `name`, the first of `paths` that is there. It is killed when it has not ended after
/// `within`; one that prints more than a pipe holds, 64 KiB, does not end.
fn run(
    name: &str,
    paths: [&str; 2],
    arguments: &[&str],
    within: Duration,
) -> Result<String, OsError> {
    let what = format!("{name} {}", arguments.join(" "));
    let program = paths.into_iter().find(|path| Path::new(path).exists());
    let none = || failed(&what, &format!("no {}", paths.join(" and no ")));
    let program = program.ok_or_else(none)?;
    let mut child = Command::new(program)
        .args(arguments)
        .env_clear()
        // The caller is on the standard input of this program.
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        // A signal for the group of this program is not for one that puts something back.
        .process_group(0)
        .spawn()
        .map_err(|error| failed(&what, &error))?;
    let begin = Instant::now();
    while child
        .try_wait()
        .map_err(|error| failed(&what, &error))?
        .is_none()
    {
        if begin.elapsed() >= within {
            // One that has just ended needs no kill, and the wait takes away what is left of either.
            let _ = child.kill();
            let _ = child.wait();
            let why = format!(
                "it had not ended after {} s and was killed",
                within.as_secs()
            );
            return Err(failed(&what, &why));
        }
        thread::sleep(LOOK_EVERY);
    }
    let output = child
        .wait_with_output()
        .map_err(|error| failed(&what, &error))?;
    if !output.status.success() {
        let said = String::from_utf8_lossy(&output.stderr);
        let why = format!("{}: {}", output.status, said.trim_end().replace('\n', "; "));
        return Err(failed(&what, &why));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A signal for the group of this program does not reach it.
    #[test]
    fn a_child_has_a_group_of_its_own() {
        let cut = ["/usr/bin/cut", "/bin/cut"];
        let arguments = ["-d", " ", "-f", "1,5", "/proc/self/stat"];
        let stat = run("cut", cut, &arguments, WITHIN).unwrap();
        let (pid, group) = stat.trim_end().split_once(' ').unwrap();
        assert_eq!(pid, group);
        assert!(run("cut", cut, &["-f", "1", "/nonexistent"], WITHIN).is_err());
    }

    #[test]
    fn a_child_that_does_not_end_is_killed_and_reaped() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("pid");
        let script = format!("echo $$ >{}; exec sleep 60", path.display());
        let begin = Instant::now();
        let shell = ["/bin/sh", "/usr/bin/sh"];
        let answer = run("sh", shell, &["-c", &script], Duration::from_secs(1));
        assert!(answer.unwrap_err().why.contains("killed"));
        assert!(begin.elapsed() < WITHIN);
        let pid = std::fs::read_to_string(&path).unwrap();
        let process = Path::new("/proc").join(pid.trim_end());
        assert!(!process.exists(), "{}", process.display());
    }
}
