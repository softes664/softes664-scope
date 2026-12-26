// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The packet socket and its options (TOR-CAPAG-008, 011, 016, 017, 019, 021 to 027): one
//! function for each call of the system, one for each thing the recorder asks of the socket.
//!
//! The socket is made with protocol 0 and receives nothing before [`bind`] (TOR-CAPAG-024). The
//! `unsafe` calls are in `open`, `set`, `get`, `bind` and `wait`.

use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};

use super::{again, done};
use crate::native::u32_at;
use crate::request::Mode;
use crate::slots::{BLOCK_BYTES, SLOT_BYTES, SLOTS};

/// `TPACKET_V2` of `linux/if_packet.h`: a head of its own for every frame, with its VLAN tag.
const RING_VERSION: i32 = 1;
/// `PACKET_MR_PROMISC` of `linux/if_packet.h`: the `mr_type` that asks for promiscuous mode.
const PROMISCUOUS: u16 = 1;
/// The place of `tp_drops` in `struct tpacket_stats`.
const DROPS_AT: usize = 4;

// The structures that are given or read as bytes here have the sizes and places of libc's.
const _: () = {
    use std::mem::offset_of;

    assert!(size_of::<libc::packet_mreq>() == 16);
    assert!(offset_of!(libc::packet_mreq, mr_type) == 4);
    assert!(libc::PACKET_MR_PROMISC == PROMISCUOUS as i32);
    assert!(size_of::<libc::tpacket_req>() == 16);
    assert!(offset_of!(libc::tpacket_req, tp_block_nr) == 4);
    assert!(offset_of!(libc::tpacket_req, tp_frame_size) == 8);
    assert!(offset_of!(libc::tpacket_req, tp_frame_nr) == 12);
    assert!(size_of::<libc::tpacket_stats>() == 8);
    assert!(offset_of!(libc::tpacket_stats, tp_drops) == DROPS_AT);
    assert!(size_of::<libc::sockaddr_ll>() == 20);
};

/// Makes a socket.
///
/// Implements: TOR-CAPAG-024
#[expect(unsafe_code, reason = "std makes no packet and no netlink socket")]
pub(super) fn open(family: i32, kind: i32, protocol: i32) -> io::Result<OwnedFd> {
    // SAFETY: the call takes three numbers and no memory of the program.
    let descriptor = unsafe { libc::socket(family, kind | libc::SOCK_CLOEXEC, protocol) };
    if descriptor < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the system has just opened the descriptor for this call, so nothing else owns it.
    Ok(unsafe { OwnedFd::from_raw_fd(descriptor) })
}

/// Makes the packet socket, which receives nothing yet.
///
/// Implements: TOR-CAPAG-024
pub(super) fn open_packet() -> io::Result<OwnedFd> {
    again(|| open(libc::AF_PACKET, libc::SOCK_RAW, 0))
}

/// Sets the option `name` of `level` to the bytes of `value`.
#[expect(unsafe_code, reason = "std sets no option of a packet socket")]
fn set(socket: &OwnedFd, level: i32, name: i32, value: &[u8]) -> io::Result<()> {
    let size = libc::socklen_t::try_from(value.len()).map_err(io::Error::other)?;
    again(|| {
        // SAFETY: `value` lives through the call and is `size` bytes long; the kernel only reads
        // it, takes any bytes and keeps no pointer to it.
        let answer = unsafe {
            libc::setsockopt(socket.as_raw_fd(), level, name, value.as_ptr().cast(), size)
        };
        done(answer)
    })
}

/// The option `name` of `level`, which has `N` bytes.
#[expect(unsafe_code, reason = "std reads no option of a packet socket")]
fn get<const N: usize>(socket: &OwnedFd, level: i32, name: i32) -> io::Result<[u8; N]> {
    let mut value = [0; N];
    let room = libc::socklen_t::try_from(N).map_err(io::Error::other)?;
    let mut size = room;
    again(|| {
        size = room;
        // SAFETY: `value` and `size` live through the call; `size` holds the length of `value`, and
        // the kernel writes at most that many bytes to it.
        let answer = unsafe {
            libc::getsockopt(
                socket.as_raw_fd(),
                level,
                name,
                value.as_mut_ptr().cast(),
                &raw mut size,
            )
        };
        done(answer)
    })?;
    if size == room {
        Ok(value)
    } else {
        Err(io::Error::other(format!("{size} bytes instead of {room}")))
    }
}

/// Asks for promiscuous mode of the interface `index` as long as the socket is open.
///
/// Implements: TOR-CAPAG-011
pub(super) fn ask_promiscuous(socket: &OwnedFd, index: i32) -> io::Result<()> {
    // struct packet_mreq: the index, the type, the length of the address, the address.
    let mut request = [0; 16];
    let fields = index
        .to_ne_bytes()
        .into_iter()
        .chain(PROMISCUOUS.to_ne_bytes());
    for (field, byte) in request.iter_mut().zip(fields) {
        *field = byte;
    }
    set(
        socket,
        libc::SOL_PACKET,
        libc::PACKET_ADD_MEMBERSHIP,
        &request,
    )
}

/// Asks for the stamps of `mode` with each frame.
///
/// In mode adapter the ring shall report the raw stamp of the card; without this option it reports
/// that of the kernel. In mode host the kernel stamps no frame before a socket asks for it.
///
/// Implements: TOR-CAPAG-008, TOR-CAPAG-016, TOR-CAPAG-023
pub(super) fn ask_stamps(socket: &OwnedFd, mode: Mode) -> io::Result<()> {
    let (level, name, stamps) = match mode {
        Mode::Adapter => (
            libc::SOL_PACKET,
            libc::PACKET_TIMESTAMP,
            libc::SOF_TIMESTAMPING_RAW_HARDWARE,
        ),
        Mode::Host => (
            libc::SOL_SOCKET,
            libc::SO_TIMESTAMPING,
            libc::SOF_TIMESTAMPING_RX_SOFTWARE | libc::SOF_TIMESTAMPING_SOFTWARE,
        ),
    };
    set(socket, level, name, &stamps.to_ne_bytes())
}

/// Makes the ring of the socket, the version of its slots first.
///
/// Implements: TOR-CAPAG-025, TOR-CAPAG-026
pub(super) fn make_ring(socket: &OwnedFd) -> io::Result<()> {
    set(
        socket,
        libc::SOL_PACKET,
        libc::PACKET_VERSION,
        &RING_VERSION.to_ne_bytes(),
    )?;
    let mut request = Vec::new();
    // struct tpacket_req: block size, blocks, slot size, slots.
    for number in [
        BLOCK_BYTES,
        SLOTS * SLOT_BYTES / BLOCK_BYTES,
        SLOT_BYTES,
        SLOTS,
    ] {
        let number = u32::try_from(number).map_err(io::Error::other)?;
        request.extend(number.to_ne_bytes());
    }
    set(socket, libc::SOL_PACKET, libc::PACKET_RX_RING, &request)
}

/// Asks the socket to ignore the frames the host sends; whether it does, read back.
///
/// Implements: TOR-CAPAG-017
pub(super) fn ignore_outgoing(socket: &OwnedFd) -> io::Result<bool> {
    let name = libc::PACKET_IGNORE_OUTGOING;
    set(socket, libc::SOL_PACKET, name, &1_i32.to_ne_bytes())?;
    let value = get(socket, libc::SOL_PACKET, name)?;
    Ok(i32::from_ne_bytes(value) != 0)
}

/// Binds the socket to the interface `index` for the frames of every protocol. A down interface is
/// no error here; the socket has the error then.
///
/// Implements: TOR-CAPAG-024
#[expect(unsafe_code, reason = "std binds no packet socket")]
pub(super) fn bind(socket: &OwnedFd, index: i32) -> io::Result<()> {
    let address = libc::sockaddr_ll {
        sll_family: u16::try_from(libc::AF_PACKET).map_err(io::Error::other)?,
        sll_protocol: u16::try_from(libc::ETH_P_ALL)
            .map_err(io::Error::other)?
            .to_be(),
        sll_ifindex: index,
        sll_hatype: 0,
        sll_pkttype: 0,
        sll_halen: 0,
        sll_addr: [0; 8],
    };
    let size = libc::socklen_t::try_from(size_of_val(&address)).map_err(io::Error::other)?;
    again(|| {
        // SAFETY: `address` lives through the call and `size` is its size; the kernel only reads it.
        done(unsafe { libc::bind(socket.as_raw_fd(), (&raw const address).cast(), size) })
    })
}

/// The frames dropped since the last read: a read sets the count back to 0.
///
/// Implements: TOR-CAPAG-019
pub(super) fn drops(socket: &OwnedFd) -> io::Result<u32> {
    // struct tpacket_stats: the frames, those dropped included, then those dropped.
    let statistics: [u8; 8] = get(socket, libc::SOL_PACKET, libc::PACKET_STATISTICS)?;
    u32_at(&statistics, DROPS_AT).ok_or_else(|| io::Error::other("no drops"))
}

/// The error the socket holds, as an error; reading it clears it.
///
/// Implements: TOR-CAPAG-021
pub(super) fn held_error(socket: &OwnedFd) -> io::Result<()> {
    match i32::from_ne_bytes(get(socket, libc::SOL_SOCKET, libc::SO_ERROR)?) {
        0 => Ok(()),
        errno => Err(io::Error::from_raw_os_error(errno)),
    }
}

/// Waits until the socket has a frame or `stop` is readable, at most `ms`. A signal ends the wait
/// as time does.
///
/// Implements: TOR-CAPAG-021, TOR-CAPAG-027
#[expect(unsafe_code, reason = "std waits for no two descriptors at once")]
pub(super) fn wait(socket: &OwnedFd, stop: &impl AsRawFd, ms: u32) -> io::Result<()> {
    let ms = i32::try_from(ms).unwrap_or(i32::MAX);
    let look = |fd| libc::pollfd {
        fd,
        events: libc::POLLIN,
        revents: 0,
    };
    let mut looks = [look(socket.as_raw_fd()), look(stop.as_raw_fd())];
    // SAFETY: `looks` lives through the call and has the two entries that the call is told; the
    // kernel writes only their `revents`.
    let answer = unsafe { libc::poll(looks.as_mut_ptr(), 2, ms) };
    if answer < 0 {
        let error = io::Error::last_os_error();
        return if error.kind() == io::ErrorKind::Interrupted {
            Ok(())
        } else {
            Err(error)
        };
    }
    let failure = libc::POLLERR | libc::POLLHUP | libc::POLLNVAL;
    if looks[0].revents & failure != 0 {
        held_error(socket)?;
    }
    match looks.iter().find(|look| look.revents & failure != 0) {
        Some(look) => Err(io::Error::other(format!(
            "poll finds the failure {:#x}",
            look.revents
        ))),
        None => Ok(()),
    }
}
