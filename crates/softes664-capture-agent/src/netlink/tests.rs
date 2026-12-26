// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The request for the state of an interface and its answers, their bytes laid out by hand from
//! rtnetlink(7) and `linux/if_link.h`.

use super::*;

/// The sizes, places and numbers are those of the C headers as libc has them.
#[cfg(target_os = "linux")]
const _: () = {
    use std::mem::offset_of;

    use libc::{ifinfomsg, nlmsghdr};

    assert!(size_of::<nlmsghdr>() == HEAD_BYTES);
    assert!(offset_of!(nlmsghdr, nlmsg_type) == KIND_AT);
    assert!(offset_of!(nlmsghdr, nlmsg_seq) == SEQUENCE_AT);
    assert!(size_of::<ifinfomsg>() == INTERFACE_BYTES);
    assert!(offset_of!(ifinfomsg, ifi_index) == INDEX_AT - HEAD_BYTES);
    assert!(offset_of!(ifinfomsg, ifi_flags) == FLAGS_AT - HEAD_BYTES);
    assert!(libc::RTM_GETLINK == GET_LINK);
    assert!(libc::RTM_NEWLINK == NEW_LINK);
    assert!(libc::IFLA_IFNAME == NAME);
    assert!(libc::IFLA_PROMISCUITY == PROMISCUITY);
    assert!(libc::IFLA_XDP == XDP);
    assert!(libc::ENODEV == NO_DEVICE);
};

/// The number of the request in these tests.
const SEQUENCE: u32 = 5;

/// An attribute: `struct rtattr`, its length with its head, then the value, padded to 4 bytes.
#[expect(
    clippy::arithmetic_side_effects,
    reason = "small numbers written in the test"
)]
fn attribute(kind: u16, value: &[u8]) -> Vec<u8> {
    let mut bytes = u16::try_from(value.len() + 4)
        .unwrap()
        .to_ne_bytes()
        .to_vec();
    bytes.extend(kind.to_ne_bytes());
    bytes.extend(value);
    bytes.resize(bytes.len().next_multiple_of(4), 0);
    bytes
}

/// A message: `struct nlmsghdr`, then `body`.
#[expect(
    clippy::arithmetic_side_effects,
    reason = "small numbers written in the test"
)]
fn message(kind: u16, sequence: u32, body: &[u8]) -> Vec<u8> {
    let mut bytes = u32::try_from(body.len() + 16)
        .unwrap()
        .to_ne_bytes()
        .to_vec();
    bytes.extend(kind.to_ne_bytes());
    bytes.extend(0_u16.to_ne_bytes());
    bytes.extend(sequence.to_ne_bytes());
    bytes.extend(77_u32.to_ne_bytes());
    bytes.extend(body);
    bytes
}

/// The name of the interface, `IFLA_IFNAME`.
fn name() -> Vec<u8> {
    attribute(3, b"eth7\0")
}

/// The promiscuity count, `IFLA_PROMISCUITY`.
fn promiscuity(count: u32) -> Vec<u8> {
    attribute(30, &count.to_ne_bytes())
}

/// The XDP attribute with `IFLA_XDP_ATTACHED` `attached`, and the id of the program where one is.
fn xdp(attached: u8) -> Vec<u8> {
    let mut inner = attribute(2, &[attached]);
    if attached != 0 {
        inner.extend(attribute(4, &9_u32.to_ne_bytes()));
    }
    attribute(43, &inner)
}

/// The answer `RTM_NEWLINK` of the interface 7 with `flags` and `attributes`.
fn answer(flags: u32, attributes: &[Vec<u8>]) -> Vec<u8> {
    // struct ifinfomsg: family, a byte of padding, the type of the device, index, flags, change.
    let mut body = vec![0, 0];
    body.extend(1_u16.to_ne_bytes());
    body.extend(7_i32.to_ne_bytes());
    body.extend(flags.to_ne_bytes());
    body.extend(0_u32.to_ne_bytes());
    body.extend(attributes.concat());
    message(16, SEQUENCE, &body)
}

fn read(answer: &[u8]) -> Result<Option<LinkState>, OsError> {
    link_state(answer, "eth7", SEQUENCE)
}

/// Verifies: TOR-CAPAG-011 (holds)
#[test]
fn the_request_names_the_interface() {
    let mut body = vec![0_u8; 16];
    body.extend(attribute(3, b"eth7\0"));
    let mut expected = message(18, SEQUENCE, &body);
    // NLM_F_REQUEST; the kernel has the port 0.
    expected[6..8].copy_from_slice(&1_u16.to_ne_bytes());
    expected[12..16].fill(0);
    assert_eq!(expected.len(), 44);
    assert_eq!(link_request("eth7", SEQUENCE), expected);
}

/// Verifies: TOR-CAPAG-011 (holds), TOR-CAPAG-017 (holds)
#[test]
fn flags_promiscuity_and_xdp_come_from_the_answer() {
    // IFF_UP is 1, IFF_BROADCAST 2, IFF_RUNNING 0x40, IFF_PROMISC 0x100, IFF_MULTICAST 0x1000.
    let cases = [
        (0x1043, 0, 0, true, false),
        (0x1002, 1, 0, false, false),
        // The flag shows a request by the flags alone, the count every one.
        (0x1143, 0, 0, true, false),
        // XDP_ATTACHED_DRV, _SKB, _HW and _MULTI.
        (0x1043, 2, 1, true, true),
        (0x1043, 2, 2, true, true),
        (0x1043, 2, 3, true, true),
        (0x1043, 2, 4, true, true),
    ];
    for (flags, count, attached, up, xdp_there) in cases {
        let answer = answer(flags, &[name(), promiscuity(count), xdp(attached)]);
        let expected = LinkState {
            index: 7,
            up,
            promiscuity: count,
            xdp: xdp_there,
        };
        assert_eq!(
            read(&answer),
            Ok(Some(expected)),
            "{flags:#x} {count} {attached}"
        );
    }
}

/// Verifies: TOR-CAPAG-017 (holds)
#[test]
fn attributes_come_in_any_order_among_others_and_may_be_marked_nested() {
    let mut nested = xdp(2);
    // NLA_F_NESTED, the highest bit of the type.
    nested[2..4].copy_from_slice(&(0x2B_u16 | 0x8000).to_ne_bytes());
    // IFLA_ADDRESS of 6 bytes is padded, IFLA_QDISC of 3 too.
    let answer = answer(
        0x1043,
        &[
            attribute(1, &[2; 6]),
            nested,
            attribute(6, b"mq\0"),
            promiscuity(1),
            name(),
        ],
    );
    let state = read(&answer).unwrap().unwrap();
    assert!(state.xdp, "{state:?}");
    assert_eq!(state.promiscuity, 1);
}

/// Verifies: TOR-CAPAG-017 (fails), TOR-CAPAG-011 (fails)
#[test]
fn an_attribute_that_is_missing_is_an_error() {
    let cases = [
        (vec![promiscuity(1), xdp(0)], "name"),
        (vec![name(), xdp(0)], "promiscuity"),
        (vec![name(), promiscuity(1)], "XDP"),
        (vec![name(), promiscuity(1), attribute(43, &[])], "XDP"),
        (
            vec![
                name(),
                promiscuity(1),
                attribute(43, &attribute(4, &[1; 4])),
            ],
            "XDP",
        ),
        (vec![name(), attribute(30, &[1, 0]), xdp(0)], "promiscuity"),
    ];
    for (attributes, word) in cases {
        let error = read(&answer(0x1043, &attributes)).unwrap_err();
        assert!(error.to_string().contains(word), "{word}: {error}");
    }
}

/// Verifies: TOR-CAPAG-011 (fails), TOR-CAPAG-017 (fails)
#[test]
fn an_answer_cut_short_anywhere_is_an_error() {
    let whole = answer(0x1043, &[name(), promiscuity(1), xdp(2)]);
    read(&whole).unwrap();
    for length in 0..whole.len() {
        read(&whole[..length]).unwrap_err();
        // The message names its length too.
        let mut short = whole[..length].to_vec();
        if let Some(named) = short.first_chunk_mut() {
            *named = u32::try_from(length).unwrap().to_ne_bytes();
        }
        read(&short).unwrap_err();
    }
    // An attribute that ends beyond the message, and one shorter than its head.
    for length in [200_u16, 3] {
        let mut broken = answer(0x1043, &[name(), promiscuity(1), xdp(2)]);
        broken[32..34].copy_from_slice(&length.to_ne_bytes());
        read(&broken).unwrap_err();
    }
}

/// Verifies: TOR-CAPAG-011 (fails)
#[test]
fn an_interface_that_is_not_there_is_none_and_another_error_an_error() {
    let refusal = |errno: i32| {
        // struct nlmsgerr: the error, negative, then the head of the request.
        let mut body = errno.to_ne_bytes().to_vec();
        body.extend([0; 16]);
        message(2, SEQUENCE, &body)
    };
    // ENODEV.
    assert_eq!(read(&refusal(-19)), Ok(None));
    // EPERM; 0 would confirm a request that asks for no answer.
    for errno in [-1, 0] {
        read(&refusal(errno)).unwrap_err();
    }
    // An error without its number.
    read(&message(2, SEQUENCE, &[])).unwrap_err();
}

/// Verifies: TOR-CAPAG-011 (fails)
#[test]
fn an_answer_to_another_question_is_an_error() {
    let own = answer(0x1043, &[name(), promiscuity(1), xdp(0)]);
    link_state(&own, "eth7", SEQUENCE + 1).unwrap_err();
    // The kernel finds an interface by its other names too.
    link_state(&own, "eth8", SEQUENCE).unwrap_err();
    // RTM_DELLINK.
    read(&message(17, SEQUENCE, &own[16..])).unwrap_err();
}
