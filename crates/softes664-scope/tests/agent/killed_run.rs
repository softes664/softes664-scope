// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! A test run that is killed (a CI time limit, Ctrl-C) cannot drop its servers: they end all the
//! same.

use super::*;

/// Environment variable of the run to be killed: where it says which process group it left.
const CHILD: &str = "SCOPE_TEST_KILLED_RUN";

/// The process group of the killed run; what is left of it when the test fails is killed.
struct Left(libc::pid_t);

impl Left {
    /// The errno of `sig` to the group, 0 when some process took it.
    #[expect(
        unsafe_code,
        reason = "libc FFI (kill), each block with its SAFETY comment"
    )]
    fn signal(&self, sig: libc::c_int) -> i32 {
        // SAFETY: kill(2) on the group that a run of this test made.
        if unsafe { libc::kill(-self.0, sig) } == 0 {
            return 0;
        }
        std::io::Error::last_os_error().raw_os_error().unwrap()
    }
}

impl Drop for Left {
    fn drop(&mut self) {
        if thread::panicking() {
            self.signal(libc::SIGKILL);
        }
    }
}

/// Runs itself as a process with a capture on two ports, and kills it.
#[test]
fn a_killed_test_run_leaves_no_process() {
    if let Some(told) = std::env::var_os(CHILD) {
        let env = Env::new("pa=idle;pb=idle,net:B");
        let (server, mut c) = env.client();
        started_file(c.cmd(&start_line(&["pa", "pb"])));
        let new = env.dir.path().join("group");
        fs::write(&new, server.group.id().to_string()).unwrap();
        fs::rename(new, told).unwrap();
        thread::sleep(WATCHDOG);
        panic!("not killed");
    }
    // the killed run leaves its own temp folder in this one
    let tmp = tempfile::tempdir().unwrap();
    let told = tmp.path().join("told");
    let name = thread::current().name().unwrap().to_owned();
    let mut run = Command::new(std::env::current_exe().unwrap())
        .args([name.as_str(), "--exact"])
        .env(CHILD, &told)
        .env("TMPDIR", tmp.path())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let group = until("the capture of the run", || fs::read_to_string(&told).ok());
    let group = Left(group.parse().unwrap());
    assert_eq!(group.signal(0), 0, "it runs");
    run.kill().unwrap();
    run.wait().unwrap();
    until("its processes are gone", || {
        (group.signal(0) == libc::ESRCH).then_some(())
    });
}
