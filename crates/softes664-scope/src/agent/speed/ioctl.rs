// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The ioctls on the host's interfaces: ethtool and the interface flags. Not compiled into the unit
//! tests, so none of those reaches a card.

#[cfg(all(target_os = "linux", not(test)))]
pub(super) use host::{ethtool, flags, set_flags};
#[cfg(not(all(target_os = "linux", not(test))))]
pub(super) use none::{ethtool, flags, set_flags};

#[cfg(all(target_os = "linux", not(test)))]
mod host {
    use std::io;
    use std::os::fd::AsRawFd as _;
    use std::os::unix::net::UnixDatagram;

    use super::super::LinkSettings;

    /// The ethtool ioctl on the interface `port`; `s` is the request and its answer.
    #[expect(unsafe_code, reason = "libc FFI (ioctl), with its SAFETY comment")]
    pub fn ethtool(port: &str, s: &mut LinkSettings) -> io::Result<()> {
        let mut req = request(port)?;
        req.ifr_ifru.ifru_data = std::ptr::from_mut(s).cast();
        // Any socket serves.
        let socket = UnixDatagram::unbound()?;
        // SAFETY: SIOCETHTOOL takes an ifreq whose data points to the request; the kernel writes at
        // most the structure and three masks of the `nwords` it was told, for which `LinkSettings`
        // has room.
        let rc = unsafe { libc::ioctl(socket.as_raw_fd(), libc::SIOCETHTOOL as _, &raw mut req) };
        answer(rc)
    }

    /// The flags of the interface `port` (the lower 16 bits, as the ioctl has them).
    #[expect(
        unsafe_code,
        reason = "libc FFI (ioctl, a union), with SAFETY comments"
    )]
    pub fn flags(port: &str) -> io::Result<u16> {
        let mut req = request(port)?;
        let socket = UnixDatagram::unbound()?;
        // SAFETY: SIOCGIFFLAGS reads the name in an ifreq and writes its flags.
        let rc = unsafe { libc::ioctl(socket.as_raw_fd(), libc::SIOCGIFFLAGS as _, &raw mut req) };
        answer(rc)?;
        // SAFETY: the call above has written this member.
        Ok(unsafe { req.ifr_ifru.ifru_flags }.cast_unsigned())
    }

    /// Sets the flags of the interface `port`.
    #[expect(unsafe_code, reason = "libc FFI (ioctl), with its SAFETY comment")]
    pub fn set_flags(port: &str, flags: u16) -> io::Result<()> {
        let mut req = request(port)?;
        req.ifr_ifru.ifru_flags = flags.cast_signed();
        let socket = UnixDatagram::unbound()?;
        // SAFETY: SIOCSIFFLAGS reads the name and the flags in an ifreq.
        let rc = unsafe { libc::ioctl(socket.as_raw_fd(), libc::SIOCSIFFLAGS as _, &raw mut req) };
        answer(rc)
    }

    /// A request on the interface `port`, all else 0.
    #[expect(
        unsafe_code,
        reason = "libc FFI (mem::zeroed), with its SAFETY comment"
    )]
    fn request(port: &str) -> io::Result<libc::ifreq> {
        // SAFETY: an all-zero ifreq is valid.
        let mut req: libc::ifreq = unsafe { std::mem::zeroed() };
        // The last byte stays 0.
        let room = req.ifr_name.len() - 1;
        if port.len() > room {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        for (to, from) in req.ifr_name.iter_mut().zip(port.bytes()) {
            *to = from.cast_signed();
        }
        Ok(req)
    }

    fn answer(rc: libc::c_int) -> io::Result<()> {
        if rc < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
}

/// No cards to set: not Linux, or a unit test.
#[cfg(not(all(target_os = "linux", not(test))))]
mod none {
    use std::io;

    use super::super::LinkSettings;

    pub fn ethtool(_port: &str, _s: &mut LinkSettings) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }

    pub fn flags(_port: &str) -> io::Result<u16> {
        Err(io::ErrorKind::Unsupported.into())
    }

    pub fn set_flags(_port: &str, _flags: u16) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }
}
