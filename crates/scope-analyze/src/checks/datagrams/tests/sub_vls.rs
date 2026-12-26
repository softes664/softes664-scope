// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The sub-VL of each frame, on VL 19 of the sample table with a port for each sub-VL.

use scope_decode::table::Table;

use super::{VL19, datagrams_of};
use crate::checks::testkit::{self, IPV6, sample_of_sub_vls};

/// The frame of the bytes `from..to` of a datagram of 208 bytes of the port of `sub_vl` on `t`,
/// of identification `id`, `more` fragments to follow or not.
fn frame(t: &Table, sub_vl: u8, id: u16, (from, to, more): (usize, usize, bool)) -> Vec<u8> {
    let port = testkit::port_of(t, VL19, sub_vl);
    let flags = testkit::flags(from, more);
    let d = testkit::datagram(t, port, 0);
    testkit::frame(t, port, &d[from..to], id, flags, 0)
}

/// The three parts of a datagram.
const FIRST: (usize, usize, bool) = (0, 80, true);
const MIDDLE: (usize, usize, bool) = (80, 160, true);
const LAST: (usize, usize, bool) = (160, 208, false);

/// The sub-VLs of `frames` on `t`, no pause between them.
fn sub_vls(t: &Table, frames: &[Vec<u8>]) -> Vec<Option<u8>> {
    datagrams_of(t, frames, &[]).sub_vls
}

#[test]
fn tor_txcap_100_one_value_is_the_sub_vl_of_every_frame_of_the_vl() {
    for (values, one) in [(&[0][..], 0), (&[1], 1), (&[2, 2], 2)] {
        let t = sample_of_sub_vls(values);
        let whole = frame(&t, one, 7, FIRST);
        // No first fragment; no port; cut within the header; a wrong length; bare Ethernet.
        let mut no_port = whole.clone();
        no_port[34] = 0xff;
        let mut longer = whole.clone();
        longer.push(0);
        let short = whole[..20].to_vec();
        let bare = whole[..14].to_vec();
        let last = frame(&t, one, 9, LAST);
        let frames = [last, no_port, short, longer, bare];
        assert_eq!(sub_vls(&t, &frames), [Some(one); 5]);
        // A frame of no VL has none, one of VL 17 that of its own port.
        let mut ipv6 = whole.clone();
        ipv6[12..14].copy_from_slice(&IPV6);
        let vl17 = testkit::frame(&t, 0, &[0; 48], 7, 0, 0);
        let frames = [ipv6, whole[..13].to_vec(), vl17];
        assert_eq!(sub_vls(&t, &frames), [None, None, Some(0)]);
    }
}

#[test]
fn tor_txcap_100_the_first_fragment_gives_the_sub_vl_of_its_datagram() {
    let t = sample_of_sub_vls(&[2, 0, 1]);
    let frames = [
        frame(&t, 2, 7, FIRST),
        frame(&t, 0, 8, FIRST),
        frame(&t, 1, 9, (0, 208, false)),
        frame(&t, 2, 7, MIDDLE),
        frame(&t, 0, 8, LAST),
        frame(&t, 2, 7, LAST),
    ];
    let want = [2, 0, 1, 2, 0, 2].map(Some);
    assert_eq!(sub_vls(&t, &frames), want);
}

#[test]
fn tor_txcap_100_a_first_fragment_that_fails_035_gives_it_too() {
    let t = sample_of_sub_vls(&[0, 1]);
    // A checksum that is not right, a length that is not that of the datagram.
    for (at, byte) in [(40, 0x12), (38, 0x77)] {
        let mut first = frame(&t, 1, 7, FIRST);
        first[at] = byte;
        let frames = [first, frame(&t, 1, 7, (80, 208, false))];
        assert_eq!(sub_vls(&t, &frames), [Some(1); 2], "{at}");
    }
}

#[test]
fn tor_txcap_100_without_a_first_fragment_that_names_a_port_the_sub_vl_is_unknown() {
    let t = sample_of_sub_vls(&[0, 1]);
    let tail = [frame(&t, 1, 7, MIDDLE), frame(&t, 1, 7, LAST)];
    assert_eq!(sub_vls(&t, &tail), [None, None]);
    // Nor where a later fragment begins with the bytes of the UDP ports of a port.
    let mut alike = tail.clone();
    alike[0][34..38].copy_from_slice(&frame(&t, 1, 7, FIRST)[34..38]);
    assert_eq!(sub_vls(&t, &alike), [None, None]);
    // UDP ports of no port, then the addresses of none.
    for at in [34, 37, 29, 33] {
        let whole = [frame(&t, 1, 7, FIRST), tail[0].clone(), tail[1].clone()];
        assert_eq!(sub_vls(&t, &whole), [Some(1); 3]);
        let mut named = whole;
        for f in &mut named {
            f[at] ^= 0x40;
        }
        assert_eq!(sub_vls(&t, &named), [None; 3], "{at}");
    }
    // In no datagram, though its bytes name a port.
    let mut longer = frame(&t, 1, 7, FIRST);
    longer.push(0);
    assert_eq!(sub_vls(&t, &[longer, tail[1].clone()]), [None, None]);
}

#[test]
fn tor_txcap_100_after_a_pause_with_an_entry_of_the_vl_the_sub_vl_is_unknown() {
    let t = sample_of_sub_vls(&[0, 1]);
    let frames = [frame(&t, 1, 7, FIRST), frame(&t, 1, 7, MIDDLE)];
    // After the entry of VL 17 come those of VL 18 and 19.
    for (size, want) in [(1, Some(1)), (2, None)] {
        let found = datagrams_of(&t, &frames, &[(1, size)]);
        assert_eq!(found.sub_vls, [Some(1), want], "{size}");
    }
}

#[test]
fn tor_txcap_100_the_udp_ports_are_read_from_4_bytes_of_ip_data() {
    let t = sample_of_sub_vls(&[0, 1]);
    for (len, want) in [(4, Some(1)), (7, Some(1)), (3, None), (0, None)] {
        let mut short = frame(&t, 1, 7, (0, len, false));
        // The padding holds the bytes that would complete the UDP ports.
        let whole = frame(&t, 1, 7, (0, 8, false));
        short[34..42].copy_from_slice(&whole[34..42]);
        assert_eq!(sub_vls(&t, &[short]), [want], "{len}");
    }
}
