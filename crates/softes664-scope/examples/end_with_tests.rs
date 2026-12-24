// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! `end_with_tests PID`: leads a process group of the tests (`src/agent/test_group.rs`) and kills
//! it, itself included, once its parent, the test process `PID`, has ended.
//!
//! It is started with the signals ignored that a test sends to the group.
//!
//! A test process that is killed cannot clean up after itself. This one sees it however it ended.

use std::os::unix::process::parent_id;
use std::process::ExitCode;
use std::thread;
use std::time::Duration;

/// How often it looks whether its parent still runs.
const PARENT_CHECK: Duration = Duration::from_millis(200);

#[expect(
    unsafe_code,
    reason = "libc FFI (getpgrp, kill), each block with its SAFETY comment"
)]
fn main() -> ExitCode {
    let parent = std::env::args().nth(1).and_then(|pid| pid.parse().ok());
    // SAFETY: getpgrp(2) cannot fail.
    let group = unsafe { libc::getpgrp() };
    let leads = u32::try_from(group).is_ok_and(|id| id == std::process::id());
    let Some(parent) = parent.filter(|_| leads) else {
        // else it would kill whoever shares its group
        eprintln!("usage: end_with_tests PID, as the leader of a process group");
        return ExitCode::from(2);
    };
    while parent_id() == parent {
        thread::sleep(PARENT_CHECK);
    }
    // SAFETY: kill(2) on the own process group, which this process leads.
    unsafe { libc::kill(0, libc::SIGKILL) };
    ExitCode::FAILURE
}
