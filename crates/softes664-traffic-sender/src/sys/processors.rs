// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! On which processors a thread runs (`sched_setaffinity(2)`). A thread needs no right for its own.

use std::io;

use crate::cores::Processors;

/// The processors that the calling thread may use, those that are switched on.
#[expect(
    unsafe_code,
    reason = "libc FFI (sched_getaffinity), with its SAFETY comment"
)]
pub(crate) fn allowed() -> io::Result<Processors> {
    let mut set = Processors::default();
    let words = (&raw mut set.0).cast();
    // SAFETY: `words` points to as many bytes as are given, which any bits may fill, and 0 is this thread.
    let answer = unsafe { libc::sched_getaffinity(0, size_of_val(&set.0), words) };
    if answer != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(set)
}

/// Has the calling thread run on the processors of `set` alone. It makes this one call and allocates
/// nothing.
#[expect(
    unsafe_code,
    reason = "libc FFI (sched_setaffinity), with its SAFETY comment"
)]
pub(crate) fn keep_this_thread(set: &Processors) -> io::Result<()> {
    let words = (&raw const set.0).cast();
    // SAFETY: `words` points to as many bytes as are given, which are only read, and 0 is this thread.
    let answer = unsafe { libc::sched_setaffinity(0, size_of_val(&set.0), words) };
    if answer != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}
