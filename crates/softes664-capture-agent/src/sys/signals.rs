// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The stop request, `SIGTERM` or `SIGINT` (TOR-CAPAG-003): both are blocked and read from a
//! descriptor (signalfd(2)), so no signal handler runs and a stop also ends a wait for frames. The
//! `unsafe` calls are in `no_signals`, `add`, `block` and `descriptor`.

use std::fs::File;
use std::io::{self, Read};
use std::mem::MaybeUninit;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::ptr;

use super::{again, done};
use crate::ends::OsError;

/// The size of `struct signalfd_siginfo`, of which a read gives whole ones.
const SIGNAL_BYTES: usize = size_of::<libc::signalfd_siginfo>();

/// The stop request. While this is there, the signals no longer end the program.
#[derive(Debug)]
pub struct StopRequest {
    signals: File,
    came: bool,
}

impl StopRequest {
    /// Blocks the two signals in this thread, and in those it starts later, and reads them from now
    /// on. To be made before anything else, and before any thread: a signal that comes before it
    /// ends the program.
    ///
    /// # Errors
    /// The system does not do it.
    ///
    /// Implements: TOR-CAPAG-003
    pub fn watch() -> Result<StopRequest, OsError> {
        let signals = || {
            let mut set = no_signals()?;
            add(&mut set, libc::SIGTERM)?;
            add(&mut set, libc::SIGINT)?;
            block(&set)?;
            descriptor(&set)
        };
        match signals() {
            Ok(signals) => Ok(StopRequest {
                signals: File::from(signals),
                came: false,
            }),
            Err(error) => Err(failed(&error)),
        }
    }

    /// Whether one of them has come since.
    ///
    /// # Errors
    /// The descriptor cannot be read.
    ///
    /// Implements: TOR-CAPAG-003
    pub(super) fn came(&mut self) -> Result<bool, OsError> {
        let mut signal = [0; SIGNAL_BYTES];
        match again(|| self.signals.read(&mut signal)) {
            Ok(_) => self.came = true,
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {}
            Err(error) => return Err(failed(&error)),
        }
        Ok(self.came)
    }
}

impl AsRawFd for StopRequest {
    /// The descriptor that is readable when a signal waits.
    fn as_raw_fd(&self) -> RawFd {
        self.signals.as_raw_fd()
    }
}

/// The failure of a call on the signals.
fn failed(error: &io::Error) -> OsError {
    OsError {
        what: "watch for the stop request".to_owned(),
        why: error.to_string(),
    }
}

/// A set of no signals.
///
/// Implements: TOR-CAPAG-003
#[expect(unsafe_code, reason = "std has no sets of signals")]
fn no_signals() -> io::Result<libc::sigset_t> {
    let mut set = MaybeUninit::uninit();
    // SAFETY: the call writes a whole set to the place, which lives through it.
    done(unsafe { libc::sigemptyset(set.as_mut_ptr()) })?;
    // SAFETY: the call has done so, else the line above has returned.
    Ok(unsafe { set.assume_init() })
}

/// Adds `signal` to `set`.
///
/// Implements: TOR-CAPAG-003
#[expect(unsafe_code, reason = "std has no sets of signals")]
fn add(set: &mut libc::sigset_t, signal: i32) -> io::Result<()> {
    // SAFETY: `set` is a whole set and lives through the call; a number that is no signal is an
    // error.
    done(unsafe { libc::sigaddset(set, signal) })
}

/// Blocks the signals of `set` in this thread.
///
/// Implements: TOR-CAPAG-003
#[expect(unsafe_code, reason = "std blocks no signals")]
fn block(set: &libc::sigset_t) -> io::Result<()> {
    // SAFETY: `set` is a whole set that lives through the call and is only read; a null pointer
    // asks for no copy of the mask before.
    match unsafe { libc::pthread_sigmask(libc::SIG_BLOCK, set, ptr::null_mut()) } {
        0 => Ok(()),
        // This call gives the error itself and does not touch `errno`.
        errno => Err(io::Error::from_raw_os_error(errno)),
    }
}

/// A descriptor from which the signals of `set` are read without waiting.
///
/// Implements: TOR-CAPAG-003
#[expect(unsafe_code, reason = "std reads no signals")]
fn descriptor(set: &libc::sigset_t) -> io::Result<OwnedFd> {
    let flags = libc::SFD_NONBLOCK | libc::SFD_CLOEXEC;
    // SAFETY: `set` is a whole set that lives through the call and is only read; -1 asks for a new
    // descriptor.
    let descriptor = unsafe { libc::signalfd(-1, set, flags) };
    if descriptor < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the system has just opened the descriptor for this call, so nothing else owns it.
    Ok(unsafe { OwnedFd::from_raw_fd(descriptor) })
}
