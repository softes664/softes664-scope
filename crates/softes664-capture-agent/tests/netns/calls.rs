// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The calls of the system that the tests make themselves, apart from the code they test: a sender
//! of frames, requests to a driver, signals. A failure names the call and the error of the system.

#![expect(unsafe_code, reason = "std offers none of these calls")]

use std::ffi::CString;
use std::io;
use std::mem;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::ptr;

/// The last error of the system, for a call that `what` names.
fn failure(what: &str) -> ! {
    panic!(
        "{what}: expected it to work, got: {}",
        io::Error::last_os_error()
    );
}

/// The clock `clock` of the system, in ns.
pub fn clock_ns(clock: libc::clockid_t) -> u64 {
    let mut time = mem::MaybeUninit::uninit();
    // SAFETY: the call writes a whole time to the place, which lives through it.
    if unsafe { libc::clock_gettime(clock, time.as_mut_ptr()) } != 0 {
        failure("clock_gettime");
    }
    // SAFETY: the call has done so, else the line above has ended the test.
    let time: libc::timespec = unsafe { time.assume_init() };
    let [seconds, ns] = [time.tv_sec, time.tv_nsec].map(|part| u64::try_from(part).unwrap());
    seconds * 1_000_000_000 + ns
}

/// Sends frames as they are on one interface.
pub struct Sender {
    socket: OwnedFd,
    address: libc::sockaddr_ll,
    name: String,
}

impl Sender {
    pub fn new(name: &str) -> Sender {
        let text = CString::new(name).unwrap();
        // SAFETY: `text` ends with a zero and lives through the call.
        let index = unsafe { libc::if_nametoindex(text.as_ptr()) };
        if index == 0 {
            failure(&format!("if_nametoindex of {name}"));
        }
        // SAFETY: the call takes three numbers. With protocol 0 the socket receives nothing.
        let socket = unsafe { libc::socket(libc::AF_PACKET, libc::SOCK_RAW, 0) };
        if socket < 0 {
            failure("socket of the sender");
        }
        Sender {
            // SAFETY: the system has just opened the descriptor, and nothing else owns it.
            socket: unsafe { OwnedFd::from_raw_fd(socket) },
            address: libc::sockaddr_ll {
                sll_family: u16::try_from(libc::AF_PACKET).unwrap(),
                sll_protocol: 0,
                sll_ifindex: i32::try_from(index).unwrap(),
                sll_hatype: 0,
                sll_pkttype: 0,
                sll_halen: 6,
                sll_addr: [0; 8],
            },
            name: name.to_owned(),
        }
    }

    /// Sends `frame`, its Ethernet header included.
    pub fn send(&self, frame: &[u8]) {
        let size = libc::socklen_t::try_from(size_of::<libc::sockaddr_ll>()).unwrap();
        // SAFETY: the frame and the address live through the call, which is told their sizes and
        // only reads them.
        let sent = unsafe {
            libc::sendto(
                self.socket.as_raw_fd(),
                frame.as_ptr().cast(),
                frame.len(),
                0,
                (&raw const self.address).cast(),
                size,
            )
        };
        if usize::try_from(sent).ok() != Some(frame.len()) {
            failure(&format!(
                "send of {} bytes on {} (answer {sent})",
                frame.len(),
                self.name
            ));
        }
    }
}

/// Gives `request` to the driver of `name` by `SIOCETHTOOL`; its answer is written over it, and
/// `request` has to have the room for it.
pub fn ethtool(name: &str, request: &mut [u8]) {
    let command = u32::from_ne_bytes(*request.first_chunk().unwrap());
    // SAFETY: the call takes three numbers.
    let socket = unsafe { libc::socket(libc::AF_INET, libc::SOCK_DGRAM, 0) };
    if socket < 0 {
        failure("socket for ethtool");
    }
    // SAFETY: the system has just opened the descriptor, and nothing else owns it.
    let socket = unsafe { OwnedFd::from_raw_fd(socket) };
    // SAFETY: a `struct ifreq` of zeros is one: an empty name and a union of numbers and pointers.
    let mut whole: libc::ifreq = unsafe { mem::zeroed() };
    assert!(name.len() < whole.ifr_name.len());
    for (field, byte) in whole.ifr_name.iter_mut().zip(name.bytes()) {
        *field = libc::c_char::try_from(byte).unwrap();
    }
    whole.ifr_ifru.ifru_data = request.as_mut_ptr().cast();
    // SAFETY: `whole` and the request it points to live through the call; the caller gives a
    // request with the room for its answer.
    let answer = unsafe { libc::ioctl(socket.as_raw_fd(), 0x8946, &raw mut whole) };
    if answer < 0 {
        failure(&format!("ethtool command {command:#x} on {name}"));
    }
}

/// The number of this thread, for [`signal`].
pub fn thread_number() -> i32 {
    // SAFETY: the call takes nothing and always works.
    unsafe { libc::gettid() }
}

/// Sends `signal` to the thread `thread` of this program.
pub fn signal(thread: i32, signal: i32) {
    let process = i32::try_from(std::process::id()).unwrap();
    // SAFETY: the call takes three numbers.
    let answer = unsafe { libc::syscall(libc::SYS_tgkill, process, thread, signal) };
    if answer != 0 {
        failure(&format!("tgkill of thread {thread} with signal {signal}"));
    }
}

/// Lets `SIGUSR1` interrupt a call and do nothing else.
pub fn let_sigusr1_interrupt() {
    extern "C" fn nothing(_: i32) {}
    let handler: extern "C" fn(i32) = nothing;
    // SAFETY: a `struct sigaction` of zeros is one: no flags, so a call is not made again by the
    // system, and an empty mask.
    let mut action: libc::sigaction = unsafe { mem::zeroed() };
    action.sa_sigaction = handler as *const () as usize;
    // SAFETY: `action` lives through the call; its handler takes the number of the signal, as the
    // system calls it without `SA_SIGINFO`, and does nothing, which any thread may do at any time.
    if unsafe { libc::sigaction(libc::SIGUSR1, &raw const action, ptr::null_mut()) } != 0 {
        failure("sigaction of SIGUSR1");
    }
}
