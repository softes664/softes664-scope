// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The calls of the system that the tests make themselves.

use std::fs::File;
use std::io;
use std::net::UdpSocket;
use std::os::fd::{AsRawFd as _, FromRawFd as _, OwnedFd};

use softes664_traffic_sender::launch;

/// What the interface with the index `index` receives of the `EtherType` `kind`: each read gives a
/// frame, without waiting for one.
#[expect(unsafe_code, reason = "std has no packet sockets")]
pub fn listen(index: u32, kind: u16) -> File {
    let flags = libc::SOCK_RAW | libc::SOCK_NONBLOCK | libc::SOCK_CLOEXEC;
    // SAFETY: socket(2) takes numbers alone.
    let socket = unsafe { libc::socket(libc::AF_PACKET, flags, i32::from(kind.to_be())) };
    assert!(socket >= 0, "socket: {}", io::Error::last_os_error());
    // SAFETY: the call above has just opened it, and nothing else owns it.
    let socket = unsafe { OwnedFd::from_raw_fd(socket) };
    // Its protocol 0 leaves the one of the socket as it is.
    let address = launch::address(index);
    let size = libc::socklen_t::try_from(address.len()).unwrap();
    // SAFETY: `address` is `size` bytes long and only read during the call.
    let bound = unsafe { libc::bind(socket.as_raw_fd(), address.as_ptr().cast(), size) };
    assert_eq!(bound, 0, "bind: {}", io::Error::last_os_error());
    File::from(socket)
}

/// Asks the driver of the interface `port` by `words`, a request with the room for its answer (`SIOCETHTOOL`).
#[expect(unsafe_code, reason = "std has no ioctls")]
pub fn ethtool(port: &str, words: &mut [u32]) {
    // SAFETY: an all-zero ifreq is valid.
    let mut request: libc::ifreq = unsafe { std::mem::zeroed() };
    assert!(port.len() < request.ifr_name.len());
    for (to, from) in request.ifr_name.iter_mut().zip(port.bytes()) {
        *to = from.cast_signed();
    }
    request.ifr_ifru.ifru_data = words.as_mut_ptr().cast();
    let socket = UdpSocket::bind("0.0.0.0:0").unwrap();
    // SAFETY: the data of the ifreq points to `words`, which live through the call and have the room.
    let answer =
        unsafe { libc::ioctl(socket.as_raw_fd(), libc::SIOCETHTOOL as _, &raw mut request) };
    assert_eq!(answer, 0, "SIOCETHTOOL: {}", io::Error::last_os_error());
}

/// Gives the frames of `socket` the priority `priority` (`SO_PRIORITY`, socket(7)).
#[expect(unsafe_code, reason = "std does not offer this option")]
pub fn set_priority(socket: &UdpSocket, priority: libc::c_int) {
    let size = libc::socklen_t::try_from(size_of_val(&priority)).unwrap();
    // SAFETY: the option is an int, which lives through the call, and `size` is its size.
    let answer = unsafe {
        libc::setsockopt(
            socket.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PRIORITY,
            (&raw const priority).cast(),
            size,
        )
    };
    assert_eq!(answer, 0, "SO_PRIORITY: {}", io::Error::last_os_error());
}
