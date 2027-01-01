// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! What a packet socket is told of frames with a launch time, as bytes: `struct sockaddr_ll`,
//! `struct sock_txtime` and the control message with the time of a frame (`linux/if_packet.h`,
//! `linux/net_tstamp.h`).

/// `SO_PRIORITY`: the priority of the frames of a socket.
pub const SO_PRIORITY: i32 = 12;
/// `SO_SNDBUFFORCE`: the room for frames on their way, also above the limit of the system.
pub const SO_SNDBUFFORCE: i32 = 32;
/// `SO_NOFCS`: each frame ends with its FCS.
pub const SO_NOFCS: i32 = 43;
/// `SO_TXTIME`: each frame has a launch time.
pub const SO_TXTIME: i32 = 61;
/// `SOL_PACKET`: the level of the options of a packet socket.
pub const SOL_PACKET: i32 = 263;
/// `PACKET_QDISC_BYPASS`: a frame goes past the qdiscs to the driver, in the call that hands it over.
pub const PACKET_QDISC_BYPASS: i32 = 20;

/// The priority of the frames of a sending: by the map of [`crate::kernel::sending_qdiscs`] it leads to the
/// transmit queue that takes launch times, also past the qdiscs (`packet_pick_tx_queue`).
pub const PRIORITY: i32 = 3;

/// `AF_PACKET`.
const FAMILY: u16 = 17;
/// `CLOCK_TAI`.
const CLOCK_TAI: i32 = 11;
/// `SOL_SOCKET`.
const SOL_SOCKET: i32 = 1;
/// `SCM_TXTIME`, the number of [`SO_TXTIME`].
const SCM_TXTIME: i32 = SO_TXTIME;

/// The bytes of a length in a control message.
const WORD: usize = size_of::<usize>();
/// The head of a control message, `struct cmsghdr`: its length with the head, a level and a type.
const HEAD: usize = WORD + 8;
/// The bytes of the control message with a launch time.
pub const LAUNCH_BYTES: usize = HEAD + 8;

/// The address of the interface with the index `index` for `bind`, with the protocol 0: a socket
/// bound to it receives nothing.
#[must_use]
pub fn address(index: u32) -> [u8; 20] {
    let mut address = [0; 20];
    address[..2].copy_from_slice(&FAMILY.to_ne_bytes());
    address[4..8].copy_from_slice(&index.to_ne_bytes());
    address
}

/// The value of [`SO_TXTIME`]: a clock, which the kernel wants to be named and of which nobody asks past the
/// qdiscs, and no flags.
#[must_use]
pub fn launch_times() -> [u8; 8] {
    let mut value = [0; 8];
    value[..4].copy_from_slice(&CLOCK_TAI.to_ne_bytes());
    value
}

/// The control message that gives a frame the launch time `launch_ns`.
#[must_use]
pub fn launch(launch_ns: i64) -> [u8; LAUNCH_BYTES] {
    let mut message = [0; LAUNCH_BYTES];
    message[..WORD].copy_from_slice(&LAUNCH_BYTES.to_ne_bytes());
    message[WORD..WORD + 4].copy_from_slice(&SOL_SOCKET.to_ne_bytes());
    message[WORD + 4..HEAD].copy_from_slice(&SCM_TXTIME.to_ne_bytes());
    message[HEAD..].copy_from_slice(&launch_ns.to_ne_bytes());
    message
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A control message of `level` and `kind` with `data`, padded as the next one needs it.
    fn message(level: i32, kind: i32, data: &[u8]) -> Vec<u8> {
        let mut message = (HEAD + data.len()).to_ne_bytes().to_vec();
        message.extend(level.to_ne_bytes());
        message.extend(kind.to_ne_bytes());
        message.extend(data);
        message.resize(message.len().next_multiple_of(WORD), 0);
        message
    }

    const AT: i64 = 0x18FA_DE12_89AB_CDEF;

    #[test]
    fn a_launch_time_is_a_message_of_the_socket() {
        assert_eq!(launch(AT)[..], message(1, 61, &AT.to_ne_bytes()));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn the_structures_are_those_of_the_system() {
        use std::mem::offset_of;

        assert_eq!(size_of::<libc::sockaddr_ll>(), address(2).len());
        assert_eq!(offset_of!(libc::sockaddr_ll, sll_protocol), 2);
        assert_eq!(offset_of!(libc::sockaddr_ll, sll_ifindex), 4);
        assert_eq!(i32::from(FAMILY), libc::AF_PACKET);
        assert_eq!(size_of::<libc::sock_txtime>(), launch_times().len());
        assert_eq!(offset_of!(libc::sock_txtime, flags), 4);
        assert_eq!(CLOCK_TAI, libc::CLOCK_TAI);
        assert_eq!(SOL_SOCKET, libc::SOL_SOCKET);
        assert_eq!(SO_PRIORITY, libc::SO_PRIORITY);
        assert_eq!(SOL_PACKET, libc::SOL_PACKET);
        assert_eq!(PACKET_QDISC_BYPASS, libc::PACKET_QDISC_BYPASS);
        assert_eq!(size_of::<libc::cmsghdr>(), HEAD);
    }
}
