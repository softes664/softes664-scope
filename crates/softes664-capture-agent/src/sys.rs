// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The calls to the operating system that `std` does not offer, each in a function of its own, and
//! `Linux`, the system as the recorder meets it: the packet socket and its ring, the requests to
//! the driver, the stop request and the clocks (TOR-CAPAG-001, 003, 007, 008, 011, 014 to 028 and
//! 032 to 034, each named by the function that builds it).
//!
//! `allowed.txt` lists every function of libc called here with the requirement that needs it. No
//! other module of the crate has `unsafe` code. The layouts of the kernel's structures are in modules
//! without any (`ethtool`, `netlink`, `ptp`, `slots`), which every system can test.

use std::io;

mod access;
#[cfg(target_os = "linux")]
mod clock;
mod close;
#[cfg(target_os = "linux")]
mod ioctl;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
mod ring;
#[cfg(target_os = "linux")]
mod route;
#[cfg(target_os = "linux")]
mod signals;
#[cfg(target_os = "linux")]
mod socket;

pub use access::may_make_in;
pub use close::close;
#[cfg(target_os = "linux")]
pub use linux::Linux;
#[cfg(target_os = "linux")]
pub use signals::StopRequest;

/// Makes `call` until no signal interrupts it: an interrupted call has done nothing.
///
/// Implements: TOR-CAPAG-021
pub(crate) fn again<T>(mut call: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    loop {
        match call() {
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            answer => return answer,
        }
    }
}

/// The answer of a call that gives 0 when it was done.
fn done(answer: i32) -> io::Result<()> {
    if answer == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

#[cfg(test)]
mod tests;
