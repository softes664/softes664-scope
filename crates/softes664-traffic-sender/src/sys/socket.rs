// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The packet sockets that the frames of a sending are handed over by (packet(7)): what they are told
//! stands in [`crate::launch`].

use std::io;
use std::mem;
use std::os::fd::{AsRawFd as _, FromRawFd as _, OwnedFd};

use crate::launch::{
    self, PACKET_QDISC_BYPASS, SO_NOFCS, SO_PRIORITY, SO_SNDBUFFORCE, SO_TXTIME, SOL_PACKET,
};

/// The room for the frames of a socket on their way. The ring of the card holds 2048 at most, below
/// 3 KiB each in the memory of the kernel, which counts them until the driver has freed their places.
const ROOM_BYTES: libc::c_int = 8 << 20;

/// A socket that hands frames with a launch time to the driver of one interface, past the qdiscs, and
/// receives nothing.
#[derive(Debug)]
pub(super) struct Socket(OwnedFd);

impl Socket {
    /// Opens one for the interface with the index `index`. The card adds the FCS of its frames, or they
    /// bring it, when `given_fcs`. With `room` it has the room for all frames that the card can hold,
    /// which only the superuser of the machine can give it.
    ///
    /// Implements: TOR-CAPAG-040
    pub(super) fn open(index: u32, given_fcs: bool, room: bool) -> io::Result<Socket> {
        let socket = Socket(open()?);
        let one = 1_i32.to_ne_bytes();
        socket.set(SOL_PACKET, PACKET_QDISC_BYPASS, &one)?;
        let of_socket = |name, value: &[u8]| socket.set(libc::SOL_SOCKET, name, value);
        of_socket(SO_PRIORITY, &launch::PRIORITY.to_ne_bytes())?;
        of_socket(SO_TXTIME, &launch::launch_times())?;
        if given_fcs {
            of_socket(SO_NOFCS, &one)?;
        }
        if room {
            of_socket(SO_SNDBUFFORCE, &ROOM_BYTES.to_ne_bytes())?;
        }
        socket.bind(&launch::address(index))?;
        Ok(socket)
    }

    /// Hands over a frame, `bytes` and behind them `fcs`, to go out at `launch_ns` of the clock of the card. When this
    /// returns, the driver has it in the ring of the card, or has dropped it without a word. It does
    /// not wait: without a place in the ring, or without a link, it fails.
    #[expect(unsafe_code, reason = "libc FFI (sendmsg), with its SAFETY comment")]
    pub(super) fn send(&self, bytes: &[u8], fcs: &[u8], launch_ns: i64) -> io::Result<()> {
        let part = |bytes: &[u8]| libc::iovec {
            iov_base: bytes.as_ptr().cast_mut().cast(),
            iov_len: bytes.len(),
        };
        let mut parts: [_; 2] = [part(bytes), part(fcs)];
        let mut control = launch::launch(launch_ns);
        let mut message = no_message();
        message.msg_iov = parts.as_mut_ptr();
        message.msg_iovlen = 2;
        message.msg_control = control.as_mut_ptr().cast();
        message.msg_controllen = control.len() as _;
        let socket = self.0.as_raw_fd();
        // SAFETY: the message points to `parts`, whose bytes the kernel only reads, and to `control`,
        // each with its length; all of them live through the call, and the kernel keeps no pointer.
        let sent = unsafe { libc::sendmsg(socket, &raw const message, libc::MSG_DONTWAIT) };
        if sent < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    /// Sets the option `name` of `level` to `value`.
    #[expect(unsafe_code, reason = "libc FFI (setsockopt), with its SAFETY comment")]
    fn set(&self, level: libc::c_int, name: libc::c_int, value: &[u8]) -> io::Result<()> {
        let size = value.len() as libc::socklen_t;
        let socket = self.0.as_raw_fd();
        // SAFETY: `value` is `size` bytes long and only read during the call.
        if unsafe { libc::setsockopt(socket, level, name, value.as_ptr().cast(), size) } < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    /// Binds it to `address`, a `struct sockaddr_ll`.
    #[expect(unsafe_code, reason = "libc FFI (bind), with its SAFETY comment")]
    fn bind(&self, address: &[u8]) -> io::Result<()> {
        let size = address.len() as libc::socklen_t;
        // SAFETY: `address` is `size` bytes long and only read during the call, by the kernel, which
        // asks for no alignment.
        if unsafe { libc::bind(self.0.as_raw_fd(), address.as_ptr().cast(), size) } < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
}

/// Makes a packet socket that receives nothing. The programs this one starts do not get it.
#[expect(unsafe_code, reason = "libc FFI (socket), with SAFETY comments")]
fn open() -> io::Result<OwnedFd> {
    let kind = libc::SOCK_RAW | libc::SOCK_CLOEXEC;
    // SAFETY: socket(2) takes numbers alone.
    let socket = unsafe { libc::socket(libc::AF_PACKET, kind, 0) };
    if socket < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the call above has just opened it, and nothing else owns it.
    Ok(unsafe { OwnedFd::from_raw_fd(socket) })
}

/// A message with nothing in it: musl's has more fields than glibc's.
#[expect(
    unsafe_code,
    reason = "libc FFI (mem::zeroed), with its SAFETY comment"
)]
fn no_message() -> libc::msghdr {
    // SAFETY: an all-zero msghdr is valid.
    unsafe { mem::zeroed() }
}
