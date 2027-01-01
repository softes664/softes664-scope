// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The requests by `ioctl`: to the driver of an interface (TOR-CAPAG-011, 014, 015, 017, 020, 034)
//! and to the clock of its card (TOR-CAPAG-032). The bytes of the requests are made in
//! [`crate::ethtool`] and [`crate::ptp`]. The `unsafe` calls are in [`ask_driver`] and [`ask_clock`].

use std::fs::File;
use std::io;
use std::os::fd::{AsRawFd, OwnedFd};

use super::{again, done};
use crate::ethtool::{Call, Request};
use crate::ptp;
use crate::request::INTERFACE_NAME_BYTES;

/// `SIOCETHTOOL` of `linux/sockios.h`.
const ETHTOOL: libc::Ioctl = 0x8946;
/// `SIOCSHWTSTAMP`.
const SET_STAMP_FILTER: libc::Ioctl = 0x89B0;
/// `SIOCGHWTSTAMP`.
const GET_STAMP_FILTER: libc::Ioctl = 0x89B1;

/// `struct ifreq` of `linux/if.h` with the member `ifr_data`.
#[repr(C)]
struct InterfaceRequest {
    name: [u8; INTERFACE_NAME_BYTES],
    data: *mut u8,
    /// The rest of the union, which these requests do not use.
    rest: [u64; 2],
}

// The kernel copies a whole `struct ifreq` in and out.
const _: () = {
    assert!(size_of::<InterfaceRequest>() == size_of::<libc::ifreq>());
    assert!(align_of::<InterfaceRequest>() == align_of::<libc::ifreq>());
    assert!(
        std::mem::offset_of!(InterfaceRequest, data) == std::mem::offset_of!(libc::ifreq, ifr_ifru)
    );
};

/// Gives `request` to the driver of the interface `name`; the answer is written over it. Any
/// socket takes these calls.
///
/// Implements: TOR-CAPAG-011, TOR-CAPAG-014, TOR-CAPAG-015, TOR-CAPAG-017, TOR-CAPAG-020,
/// TOR-CAPAG-034
#[expect(unsafe_code, reason = "std has no ioctl")]
pub(super) fn ask_driver(socket: &OwnedFd, name: &str, request: &mut Request) -> io::Result<()> {
    let number = match request.call() {
        Call::Ethtool => ETHTOOL,
        Call::StampFilterRead => GET_STAMP_FILTER,
        Call::StampFilterSet => SET_STAMP_FILTER,
    };
    if name.len() >= INTERFACE_NAME_BYTES {
        return Err(io::Error::from(io::ErrorKind::InvalidInput));
    }
    let mut whole = InterfaceRequest {
        name: [0; INTERFACE_NAME_BYTES],
        data: request.room().as_mut_ptr(),
        rest: [0; 2],
    };
    for (field, byte) in whole.name.iter_mut().zip(name.bytes()) {
        *field = byte;
    }
    again(|| {
        // SAFETY: `whole` has the size and the form of `struct ifreq` and lives through the call,
        // as do the bytes of `request` that it points to. Every `Request` has the room for the
        // answer of the kernel, for names and statistics up to a number above that of every known
        // driver (see `ethtool`, also for what is left), and nothing else borrows it.
        let answer = unsafe { libc::ioctl(socket.as_raw_fd(), number, &raw mut whole) };
        // A change of features gives a number above 0 for one that the driver did not take over;
        // the read after it shows that.
        if answer >= 0 {
            Ok(())
        } else {
            Err(io::Error::last_os_error())
        }
    })
}

/// Gives `request` to the clock of the card, the open file `/dev/ptpN`; the answer is written over
/// it.
///
/// Implements: TOR-CAPAG-032
#[expect(unsafe_code, reason = "std has no ioctl")]
pub(super) fn ask_clock(clock: &File, request: &mut [u8; ptp::BYTES]) -> io::Result<()> {
    // The kernel copies it whole, which its number holds: `_IOWR` with the size of the structure.
    const { assert!(size_of::<libc::ptp_sys_offset_extended>() == ptp::BYTES) };
    again(|| {
        // SAFETY: `request` lives through the call, has the size of the structure that the kernel
        // reads and writes, and nothing else borrows it. The kernel copies bytes, so their
        // alignment does not matter.
        done(unsafe {
            libc::ioctl(
                clock.as_raw_fd(),
                libc::PTP_SYS_OFFSET_EXTENDED,
                request.as_mut_ptr(),
            )
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Verifies: TOR-CAPAG-015 (holds), TOR-CAPAG-017 (holds)
    #[test]
    fn the_numbers_of_the_calls_are_those_of_libc() {
        let number = |number: libc::Ioctl| i128::from(number);
        assert_eq!(number(ETHTOOL), i128::from(libc::SIOCETHTOOL));
        assert_eq!(number(SET_STAMP_FILTER), i128::from(libc::SIOCSHWTSTAMP));
        assert_eq!(number(GET_STAMP_FILTER), i128::from(libc::SIOCGHWTSTAMP));
    }
}
