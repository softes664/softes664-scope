// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The two rights over this program itself that sending at given times needs.

use std::io;
use std::thread;

/// The real-time priority of the thread that sends (`SCHED_FIFO`, sched(7)).
const PRIORITY: libc::c_int = 50;

/// Tries whether a thread gets the priority. It is one of its own, so that no other has it after.
pub(super) fn try_real_time() -> io::Result<()> {
    thread::spawn(take_real_time)
        .join()
        .unwrap_or_else(|_| Err(io::Error::other("the thread that asked has failed")))
}

/// Gives the calling thread the priority, and the programs it starts. musl has no `sched_setscheduler`.
#[expect(
    unsafe_code,
    reason = "libc FFI (pthread_setschedparam), with its SAFETY comment"
)]
pub(super) fn take_real_time() -> io::Result<()> {
    let mut parameters = no_parameters();
    parameters.sched_priority = PRIORITY;
    let policy = libc::SCHED_FIFO;
    // SAFETY: the thread is the calling one, and the parameters are only read during the call.
    let error =
        unsafe { libc::pthread_setschedparam(this_thread(), policy, &raw const parameters) };
    if error != 0 {
        return Err(io::Error::from_raw_os_error(error));
    }
    Ok(())
}

#[expect(
    unsafe_code,
    reason = "libc FFI (pthread_self), with its SAFETY comment"
)]
fn this_thread() -> libc::pthread_t {
    // SAFETY: pthread_self(3) always succeeds.
    unsafe { libc::pthread_self() }
}

/// Scheduling parameters, all 0: musl's have more fields than glibc's.
#[expect(
    unsafe_code,
    reason = "libc FFI (mem::zeroed), with its SAFETY comment"
)]
fn no_parameters() -> libc::sched_param {
    // SAFETY: an all-zero sched_param is valid.
    unsafe { std::mem::zeroed() }
}

/// Keeps every page of this program, those to come too, in memory (mlockall(2)).
#[expect(unsafe_code, reason = "libc FFI (mlockall), with its SAFETY comment")]
pub(super) fn lock_memory() -> io::Result<()> {
    // SAFETY: mlockall takes flags alone and changes no memory.
    let answer = unsafe { libc::mlockall(libc::MCL_CURRENT | libc::MCL_FUTURE) };
    if answer != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}
