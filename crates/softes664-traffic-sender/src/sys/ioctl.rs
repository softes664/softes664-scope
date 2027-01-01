// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The ioctls on an interface: ethtool and its flags.

use std::io;
use std::os::fd::AsRawFd as _;
use std::os::unix::net::UnixDatagram;

/// The flag of an interface that is switched on.
pub(super) const UP: libc::c_int = libc::IFF_UP;

/// Asks the driver of the interface `port`; `words` is the request, one of [`crate::kernel`], and
/// then its answer.
#[expect(unsafe_code, reason = "libc FFI (ioctl), with its SAFETY comment")]
pub(super) fn ethtool(port: &str, words: &mut [u32]) -> io::Result<()> {
    let mut request = request(port)?;
    request.ifr_ifru.ifru_data = words.as_mut_ptr().cast();
    // Any socket serves.
    let socket = UnixDatagram::unbound()?;
    let number = libc::SIOCETHTOOL as _;
    // SAFETY: SIOCETHTOOL takes an ifreq whose data points to the request, which lives until the
    // call returns. Each request that `kernel` makes has the room for the largest answer to
    // it.
    let answer = unsafe { libc::ioctl(socket.as_raw_fd(), number, &raw mut request) };
    if answer < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// The flags of the interface `port`, the lower 16 bits, as the ioctl has them.
#[expect(
    unsafe_code,
    reason = "libc FFI (ioctl, a union), with SAFETY comments"
)]
pub(super) fn flags(port: &str) -> io::Result<libc::c_int> {
    let mut request = request(port)?;
    let socket = UnixDatagram::unbound()?;
    let number = libc::SIOCGIFFLAGS as _;
    // SAFETY: SIOCGIFFLAGS reads the name in an ifreq and writes its flags.
    if unsafe { libc::ioctl(socket.as_raw_fd(), number, &raw mut request) } < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the call above has written this member.
    let flags = unsafe { request.ifr_ifru.ifru_flags };
    Ok(flags.cast_unsigned().into())
}

/// Sets the flags of the interface `port` to `flags`, the lower 16 bits.
#[expect(unsafe_code, reason = "libc FFI (ioctl), with its SAFETY comment")]
pub(super) fn set_flags(port: &str, flags: libc::c_int) -> io::Result<()> {
    let mut request = request(port)?;
    request.ifr_ifru.ifru_flags = flags as libc::c_short;
    let socket = UnixDatagram::unbound()?;
    let number = libc::SIOCSIFFLAGS as _;
    // SAFETY: SIOCSIFFLAGS reads the name and the flags in an ifreq.
    if unsafe { libc::ioctl(socket.as_raw_fd(), number, &raw mut request) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// An `ifreq` for the interface `port`, all else 0.
#[expect(
    unsafe_code,
    reason = "libc FFI (mem::zeroed), with its SAFETY comment"
)]
fn request(port: &str) -> io::Result<libc::ifreq> {
    // SAFETY: an all-zero ifreq is valid.
    let mut request: libc::ifreq = unsafe { std::mem::zeroed() };
    // The last byte stays 0.
    if port.len() >= request.ifr_name.len() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    for (to, from) in request.ifr_name.iter_mut().zip(port.bytes()) {
        *to = from.cast_signed();
    }
    Ok(request)
}
