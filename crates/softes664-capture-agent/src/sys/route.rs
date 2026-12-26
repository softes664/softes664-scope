// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! One question to the kernel about the interface and its answer, over a socket of rtnetlink(7)
//! (TOR-CAPAG-011, 017). The bytes are made and read in [`crate::netlink`]. The `unsafe` calls are in
//! `send` and `receive`.

use std::io;
use std::os::fd::{AsRawFd, OwnedFd};

use super::{again, socket};

/// The room for the state of one interface; the kernel's own tools take 32 KiB for it.
const ANSWER_BYTES: usize = 32_768;

/// Opens the socket.
///
/// Implements: TOR-CAPAG-011
pub(super) fn open() -> io::Result<OwnedFd> {
    again(|| socket::open(libc::AF_NETLINK, libc::SOCK_RAW, libc::NETLINK_ROUTE))
}

/// Sends `request` and gives the answer, which the kernel has ready when the request is sent.
///
/// Implements: TOR-CAPAG-011, TOR-CAPAG-017
pub(super) fn ask(socket: &OwnedFd, request: &[u8]) -> io::Result<Vec<u8>> {
    let sent = again(|| send(socket, request))?;
    if sent != request.len() {
        return Err(io::Error::other(format!(
            "{sent} bytes of the request sent"
        )));
    }
    let mut answer = vec![0; ANSWER_BYTES];
    let size = again(|| receive(socket, &mut answer))?;
    if size > answer.len() {
        return Err(io::Error::other(format!("an answer of {size} bytes")));
    }
    answer.truncate(size);
    Ok(answer)
}

/// Sends `bytes` to the kernel; how many were sent.
///
/// Implements: TOR-CAPAG-011, TOR-CAPAG-017
#[expect(unsafe_code, reason = "std has no netlink socket")]
fn send(socket: &OwnedFd, bytes: &[u8]) -> io::Result<usize> {
    // SAFETY: `bytes` lives through the call, which is told its length and only reads it.
    let sent = unsafe { libc::send(socket.as_raw_fd(), bytes.as_ptr().cast(), bytes.len(), 0) };
    usize::try_from(sent).map_err(|_| io::Error::last_os_error())
}

/// Receives a message into `bytes` without waiting; its size, also where it has more bytes than
/// `bytes`.
///
/// Implements: TOR-CAPAG-011, TOR-CAPAG-017
#[expect(unsafe_code, reason = "std has no netlink socket")]
fn receive(socket: &OwnedFd, bytes: &mut [u8]) -> io::Result<usize> {
    // SAFETY: `bytes` lives through the call and nothing else borrows it; the kernel is told its
    // length and writes no more.
    let size = unsafe {
        libc::recv(
            socket.as_raw_fd(),
            bytes.as_mut_ptr().cast(),
            bytes.len(),
            libc::MSG_DONTWAIT | libc::MSG_TRUNC,
        )
    };
    usize::try_from(size).map_err(|_| io::Error::last_os_error())
}
