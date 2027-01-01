// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
use super::*;

#[test]
fn vl_is_decimal_in_text() {
    assert_eq!(fmt_vl(17), "VL 17");
    assert_eq!(fmt_vl(0x1234), "VL 4660");
    assert_eq!(fmt_vl(0), "VL 0");
}

const MAC: [u8; 4] = [0x03, 0, 0, 0];

/// Builds a frame: VL `vl`, source MAC last byte `src`, IPv4 id/flags/offset, UDP ports on
/// offset 0, `payload` bytes after the headers, SN as the last byte.
struct B {
    dst: [u8; 4],
    vl: u16,
    src: u8,
    ethertype: u16,
    version: u8,
    proto: u8,
    ip_id: u16,
    off: u16,
    mf: bool,
    ports: (u16, u16),
    payload: usize,
    sn: u8,
}

impl Default for B {
    fn default() -> Self {
        Self {
            dst: MAC,
            vl: 0x0013,
            src: SRC_NET_A,
            ethertype: ETHERTYPE_IPV4,
            version: 4,
            proto: IPPROTO_UDP,
            ip_id: 7,
            off: 0,
            mf: false,
            ports: (0x1234, 0x5678),
            payload: 25,
            sn: 9,
        }
    }
}

impl B {
    fn build(&self) -> Vec<u8> {
        let mut f = Vec::new();
        f.extend_from_slice(&self.dst);
        f.extend_from_slice(&self.vl.to_be_bytes());
        f.extend_from_slice(&[0x02, 0, 0, 0x01, 0x02, self.src]);
        f.extend_from_slice(&self.ethertype.to_be_bytes());
        let mut ip = [0u8; IP_HDR];
        ip[0] = (self.version << 4) | 5;
        let rest = UDP_HDR + self.payload;
        ip[2..4].copy_from_slice(&u16::try_from(IP_HDR + rest).unwrap().to_be_bytes());
        ip[4..6].copy_from_slice(&self.ip_id.to_be_bytes());
        let fo = (self.off / 8) | if self.mf { IP_MF } else { 0 };
        ip[6..8].copy_from_slice(&fo.to_be_bytes());
        ip[8] = 1;
        ip[9] = self.proto;
        f.extend_from_slice(&ip);
        f.extend_from_slice(&self.ports.0.to_be_bytes());
        f.extend_from_slice(&self.ports.1.to_be_bytes());
        f.extend_from_slice(&u16::try_from(rest).unwrap().to_be_bytes());
        f.extend_from_slice(&[0, 0]);
        f.extend(std::iter::repeat_n(0xAA, self.payload));
        *f.last_mut().unwrap() = self.sn;
        f
    }
}

fn data(f: &Frame) {
    assert_eq!(f.kind, FrameKind::Data, "{f:?}");
}

#[test]
fn frame_fields_from_hand_built_frame() {
    let b = B::default().build();
    let f = parse(&b, 1_000, None);
    data(&f);
    assert_eq!(f.t_ns, 1_000);
    assert_eq!(f.captured as usize, b.len());
    assert_eq!(f.bytes, 0..b.len());
    assert_eq!(f.vl, 0x0013);
    assert_eq!(f.net, Some(Net::A));
    assert!(!f.net_from_iface);
    assert_eq!(f.ip_id, 7);
    assert_eq!(f.frag_off, 0);
    assert!(!f.more_frags);
    assert_eq!(f.udp, Some((0x1234, 0x5678)));
    assert_eq!(f.sn, 9);
    assert_eq!((f.frag_k, f.frag_n), (0, 0));
    assert_eq!(f.wire_ns, None);
}

#[test]
fn frame_network_b_and_fragment_fields() {
    let b = B {
        src: SRC_NET_B,
        vl: 0xABCD,
        ip_id: 0x0102,
        off: 1472,
        mf: true,
        sn: 200,
        ..B::default()
    }
    .build();
    let f = parse(&b, 5, Some(Net::A));
    data(&f);
    assert_eq!(f.net, Some(Net::B));
    assert!(!f.net_from_iface);
    assert_eq!(f.vl, 0xABCD);
    assert_eq!(f.ip_id, 0x0102);
    assert_eq!(f.frag_off, 1472);
    assert!(f.more_frags);
    assert_eq!(f.udp, None, "ports only from the fragment with offset 0");
    assert_eq!(f.sn, 200);
}

#[test]
fn frame_mf_set_on_first_fragment() {
    let b = B {
        mf: true,
        ..B::default()
    }
    .build();
    let f = parse(&b, 0, None);
    data(&f);
    assert!(f.more_frags);
    assert_eq!(f.frag_off, 0);
    assert_eq!(f.udp, Some((0x1234, 0x5678)));
}

#[test]
fn frame_ipv4_to_a_group_and_local_address_is_a_vl_frame() {
    for first in [0x03, 0x07, 0x33, 0xff] {
        let b = B {
            dst: [first, 0x11, 0x22, 0x33],
            vl: 0x0042,
            ..B::default()
        }
        .build();
        let f = parse(&b, 0, None);
        data(&f);
        assert_eq!(f.vl, 0x0042);
    }
}

#[test]
fn frame_to_another_address_is_other() {
    // one of the two bits alone (01 is that of IPv4 multicast): labelled by protocol
    for first in [0x01, 0x02] {
        let b = B {
            dst: [first, 0, 0x5e, 0],
            ..B::default()
        }
        .build();
        let f = parse(&b, 0, None);
        assert_eq!(f.kind, FrameKind::Other(Proto::Udp));
    }
}

/// A record of `len` bytes with destination `dst` and `ethertype`.
fn raw_frame(dst: [u8; 6], ethertype: u16, len: usize) -> Vec<u8> {
    let mut b = vec![0u8; len];
    b[0..6].copy_from_slice(&dst);
    if len >= ETH_HDR {
        b[12..14].copy_from_slice(&ethertype.to_be_bytes());
    }
    b
}

#[test]
fn frame_arp_broadcast_is_other_arp() {
    let b = B {
        dst: [0xff; 4],
        vl: 0xffff,
        ethertype: 0x0806,
        ..B::default()
    }
    .build();
    let f = parse(&b, 0, None);
    assert_eq!(f.kind, FrameKind::Other(Proto::Arp));
    assert_eq!(f.udp, None);
    assert_eq!(f.net, None);
}

#[test]
fn frame_ipv4_protocols_are_other() {
    let other = |proto: u8, ports: (u16, u16)| {
        B {
            dst: [0x00, 0x11, 0x22, 0x33],
            proto,
            ports,
            ..B::default()
        }
        .build()
    };
    let p = |b: &[u8]| parse(b, 0, None);
    assert_eq!(p(&other(1, (0, 0))).kind, FrameKind::Other(Proto::Icmp));
    assert_eq!(p(&other(6, (80, 81))).kind, FrameKind::Other(Proto::Tcp));
    assert_eq!(p(&other(1, (0, 0))).udp, None, "ICMP has no UDP ports");
    assert_eq!(p(&other(6, (80, 81))).udp, None, "TCP has no UDP ports");
    let udp = p(&other(17, (5000, 6000)));
    assert_eq!(udp.kind, FrameKind::Other(Proto::Udp));
    assert_eq!(udp.udp, Some((5000, 6000)), "ports of plain UDP are kept");
    assert_eq!(
        p(&other(89, (0, 0))).kind,
        FrameKind::Other(Proto::Ipv4 { proto: 89 })
    );
}

#[test]
fn frame_ipv4_broadcast_is_other() {
    // IPv4 to the broadcast address: group bit and U/L bit set, but not a VL frame
    let b = B {
        dst: [0xff; 4],
        vl: 0xffff,
        ..B::default()
    }
    .build();
    assert_eq!(parse(&b, 0, None).kind, FrameKind::Other(Proto::Udp));
}

#[test]
fn frame_non_vl_short_records() {
    // 20 bytes: a non-VL record is parsed as Ethernet only, the MIN_FRAME rule is VL only
    let b = raw_frame([0x33, 0x33, 0, 0, 0, 1], 0x86DD, 20);
    assert_eq!(
        parse(&b, 0, None).kind,
        FrameKind::Other(Proto::Ether { ethertype: 0x86DD })
    );
    // below the Ethernet header: too short
    let b = raw_frame([0x33, 0x33, 0, 0, 0, 1], 0x86DD, 10);
    assert_eq!(
        parse(&b, 0, None).kind,
        FrameKind::Unparsed(Unparsed::Short)
    );
}

#[test]
fn frame_other_ipv4_short_is_ethertype_only() {
    // IPv4 ethertype but no IPv4 header: no protocol, the ethertype names it
    let b = raw_frame([0x00, 0x11, 0x22, 0x33, 0x44, 0x55], ETHERTYPE_IPV4, 30);
    assert_eq!(
        parse(&b, 0, None).kind,
        FrameKind::Other(Proto::Ether {
            ethertype: ETHERTYPE_IPV4
        })
    );
}

/// An IPv4 UDP record `src:sport → dst:dport` (not a VL destination) whose UDP payload
/// starts with `opcode`.
fn udp_record(src: [u8; 4], sport: u16, dst: [u8; 4], dport: u16, opcode: u16) -> Vec<u8> {
    let mut b = B {
        dst: [0x00, 0x11, 0x22, 0x33],
        ports: (sport, dport),
        ..B::default()
    }
    .build();
    b[26..30].copy_from_slice(&src);
    b[30..34].copy_from_slice(&dst);
    b[42..44].copy_from_slice(&opcode.to_be_bytes());
    b
}

/// Frames of a channel: parsed records with their byte ranges in one buffer.
fn channel_of(records: &[Vec<u8>]) -> (Vec<Frame>, Vec<u8>) {
    let mut data = Vec::new();
    let mut frames = Vec::new();
    for r in records {
        let start = data.len();
        data.extend_from_slice(r);
        let mut f = parse(r, 0, None);
        f.bytes = start..data.len();
        frames.push(f);
    }
    (frames, data)
}

const BOARD: [u8; 4] = [10, 0, 0, 2];
const SERVER: [u8; 4] = [10, 0, 0, 1];
const OTHER: [u8; 4] = [10, 0, 0, 9];

fn kinds(frames: &[Frame]) -> Vec<FrameKind> {
    frames.iter().map(|f| f.kind).collect()
}

#[test]
fn tftp_request_and_replies_in_any_order() {
    let rrq = udp_record(BOARD, 1234, SERVER, 69, 1);
    let data_from_server = udp_record(SERVER, 40000, BOARD, 1234, 3);
    let ack_from_board = udp_record(BOARD, 1234, SERVER, 40000, 4);
    let unrelated = udp_record(OTHER, 5000, [10, 0, 0, 8], 6000, 3);
    // the reply before the request, and the request in the middle
    let (mut frames, data) = channel_of(&[data_from_server, rrq, ack_from_board, unrelated]);
    mark_tftp(&mut frames, &data);
    assert_eq!(
        kinds(&frames),
        vec![
            FrameKind::Other(Proto::Tftp),
            FrameKind::Other(Proto::Tftp),
            FrameKind::Other(Proto::Tftp),
            FrameKind::Other(Proto::Udp),
        ]
    );
}

#[test]
fn tftp_error_to_port_69_is_marked() {
    // an ERROR (opcode 5) sent to the server port is TFTP even without a request in the capture
    let (mut frames, data) = channel_of(&[udp_record(BOARD, 1234, SERVER, 69, 5)]);
    mark_tftp(&mut frames, &data);
    assert_eq!(kinds(&frames), vec![FrameKind::Other(Proto::Tftp)]);
}

#[test]
fn mark_host_compares_the_source_mac_bytes() {
    let rec = udp_record(BOARD, 1234, SERVER, 69, 1);
    let src: [u8; 6] = rec[6..12].try_into().unwrap();
    let (mut frames, data) = channel_of(std::slice::from_ref(&rec));
    mark_host(&mut frames, &data, src);
    assert!(frames[0].from_host, "the source MAC is the port's");
    for at in [6, 11] {
        let mut other = src;
        other[at - 6] ^= 0x01;
        mark_host(&mut frames, &data, other);
        assert!(!frames[0].from_host, "byte {at} differs");
    }
    // destination bytes are not the source: the MAC of the destination does not count
    let mut dst_only = rec.clone();
    dst_only[0..6].copy_from_slice(&src);
    dst_only[6..12].copy_from_slice(&[0x02, 0, 0, 0x01, 0x02, 0x99]);
    let (mut frames, data) = channel_of(&[dst_only]);
    mark_host(&mut frames, &data, src);
    assert!(!frames[0].from_host);
    // a record shorter than its source MAC is never the host's
    let (mut frames, data) = channel_of(&[rec[..11].to_vec()]);
    mark_host(&mut frames, &data, src);
    assert!(!frames[0].from_host, "11 bytes: no full source MAC");
}

#[test]
fn tftp_reply_without_request_in_capture_is_not_marked() {
    // no RRQ/WRQ from the board in the capture: its replies stay plain UDP
    let (mut frames, data) = channel_of(&[udp_record(SERVER, 40000, BOARD, 1234, 3)]);
    mark_tftp(&mut frames, &data);
    assert_eq!(kinds(&frames), vec![FrameKind::Other(Proto::Udp)]);
}

#[test]
fn tftp_wrq_marks_the_client_endpoint() {
    let wrq = udp_record(BOARD, 2000, SERVER, 69, 2);
    let reply = udp_record(SERVER, 41000, BOARD, 2000, 4);
    let (mut frames, data) = channel_of(&[reply, wrq]);
    mark_tftp(&mut frames, &data);
    assert_eq!(
        kinds(&frames),
        vec![FrameKind::Other(Proto::Tftp), FrameKind::Other(Proto::Tftp)]
    );
}

#[test]
fn frame_short_is_unparsed() {
    let b = B::default().build();
    let f = parse(&b[..MIN_FRAME - 1], 3, None);
    assert_eq!(f.kind, FrameKind::Unparsed(Unparsed::Short));
    assert_eq!(f.t_ns, 3);
    assert_eq!(f.captured as usize, MIN_FRAME - 1);
    let f = parse(&[], 0, None);
    assert_eq!(f.kind, FrameKind::Unparsed(Unparsed::Short));
}

#[test]
fn frame_minimum_length_parses() {
    // offset 0 but cut before the UDP header end: parsed, no ports
    let b = B::default().build();
    let f = parse(&b[..MIN_FRAME], 0, None);
    data(&f);
    assert_eq!(f.udp, None);
    assert_eq!(f.sn, b[MIN_FRAME - 1]);
}

#[test]
fn frame_that_is_not_ipv4_is_unparsed_only_to_an_address_with_0x03() {
    let kind = |first| {
        let b = raw_frame([first, 0, 0, 0, 0, 17], ETHERTYPE_ARP, 60);
        parse(&b, 0, None).kind
    };
    assert_eq!(kind(0x03), FrameKind::Unparsed(Unparsed::NotIpv4));
    assert_eq!(kind(0x07), FrameKind::Other(Proto::Arp));
}

#[test]
fn frame_not_ipv4_is_unparsed() {
    let b = B {
        ethertype: 0x86DD,
        ..B::default()
    }
    .build();
    assert_eq!(
        parse(&b, 0, None).kind,
        FrameKind::Unparsed(Unparsed::NotIpv4)
    );
    let b = B {
        version: 6,
        ..B::default()
    }
    .build();
    assert_eq!(
        parse(&b, 0, None).kind,
        FrameKind::Unparsed(Unparsed::NotIpv4)
    );
}

#[test]
fn frame_not_udp_is_unparsed() {
    let b = B {
        proto: 6,
        ..B::default()
    }
    .build();
    assert_eq!(
        parse(&b, 0, None).kind,
        FrameKind::Unparsed(Unparsed::NotUdp)
    );
}

#[test]
fn frame_unknown_source_network_takes_interface_network() {
    let b = B {
        src: 0x99,
        ..B::default()
    }
    .build();
    let f = parse(&b, 0, Some(Net::B));
    data(&f);
    assert_eq!(f.net, Some(Net::B));
    assert!(f.net_from_iface);
}

#[test]
fn frame_unknown_source_network_without_interface_network_is_unparsed() {
    let b = B {
        src: 0x99,
        ..B::default()
    }
    .build();
    let f = parse(&b, 0, None);
    assert_eq!(f.kind, FrameKind::Unparsed(Unparsed::NoNetwork));
    assert_eq!(f.net, None);
}

fn frag(vl: u16, ip_id: u16, off: u16, mf: bool) -> Frame {
    parse(
        &B {
            vl,
            ip_id,
            off,
            mf,
            ..B::default()
        }
        .build(),
        0,
        None,
    )
}

fn kn(frames: &[Frame]) -> Vec<(u8, u8)> {
    frames.iter().map(|f| (f.frag_k, f.frag_n)).collect()
}

#[test]
fn frame_fragments_repeated_ip_id_gives_two_single_messages() {
    let mut fs = vec![frag(0x11, 0, 0, false), frag(0x11, 0, 0, false)];
    number_fragments(&mut fs);
    assert_eq!(kn(&fs), vec![(1, 1), (1, 1)]);
}

#[test]
fn frame_fragments_two_fragment_message() {
    let mut fs = vec![frag(0x13, 2, 0, true), frag(0x13, 2, 1472, false)];
    number_fragments(&mut fs);
    assert_eq!(kn(&fs), vec![(1, 2), (2, 2)]);
}

#[test]
fn frame_fragments_interleaved_vls_numbered_per_vl() {
    let mut fs = vec![
        frag(0x13, 2, 0, true),
        frag(0x11, 0, 0, false),
        frag(0x13, 2, 1472, false),
    ];
    number_fragments(&mut fs);
    assert_eq!(kn(&fs), vec![(1, 2), (1, 1), (2, 2)]);
}

#[test]
fn frame_fragments_cut_by_new_offset_0() {
    let mut fs = vec![
        frag(0x13, 2, 0, true),
        frag(0x13, 3, 0, true),
        frag(0x13, 3, 1472, false),
    ];
    number_fragments(&mut fs);
    assert_eq!(kn(&fs), vec![(1, 1), (1, 2), (2, 2)]);
}

#[test]
fn frame_fragments_of_two_messages_are_not_joined() {
    // the tail of message 2 and the head of message 3 are lost
    let mut fs = vec![
        frag(0x13, 2, 0, true),
        frag(0x13, 3, 1472, false),
        frag(0x13, 4, 0, true),
        frag(0x13, 4, 1472, false),
    ];
    number_fragments(&mut fs);
    assert_eq!(kn(&fs), vec![(1, 1), (1, 1), (1, 2), (2, 2)]);
    // a restart after the head of message 9: the identification begins again, its first head is lost
    let mut fs = vec![
        frag(0x13, 9, 0, true),
        frag(0x13, 0, 1472, true),
        frag(0x13, 0, 2944, false),
    ];
    number_fragments(&mut fs);
    assert_eq!(kn(&fs), vec![(1, 1), (1, 2), (2, 2)]);
}

#[test]
fn frame_fragments_open_at_end() {
    let mut fs = vec![frag(0x11, 0, 0, false), frag(0x13, 4, 0, true)];
    number_fragments(&mut fs);
    assert_eq!(kn(&fs), vec![(1, 1), (1, 1)]);
}

#[test]
fn frame_fragments_tail_without_start() {
    let mut fs = vec![frag(0x13, 2, 1472, false), frag(0x13, 3, 0, false)];
    number_fragments(&mut fs);
    assert_eq!(kn(&fs), vec![(1, 1), (1, 1)]);
}

#[test]
fn frame_fragments_open_tail_without_start_counts_itself() {
    // a tail with MF set opens a message: cut by a new offset 0, or left open at the end
    let mut fs = vec![frag(0x13, 2, 1472, true), frag(0x13, 3, 0, false)];
    number_fragments(&mut fs);
    assert_eq!(kn(&fs), vec![(1, 1), (1, 1)]);
    let mut fs = vec![frag(0x13, 2, 1472, true)];
    number_fragments(&mut fs);
    assert_eq!(kn(&fs), vec![(1, 1)]);
}

#[test]
fn frame_fragments_skip_unparsed() {
    let mut fs = vec![
        frag(0x13, 2, 0, true),
        parse(&[0u8; 10], 0, None),
        frag(0x13, 2, 1472, false),
    ];
    number_fragments(&mut fs);
    assert_eq!(kn(&fs), vec![(1, 2), (0, 0), (2, 2)]);
}

#[test]
fn frame_udp_ports_follow_ipv4_options() {
    // 4 bytes of options (no operation) after the 20 bytes: the UDP header starts at byte 38
    let mut b = B::default().build();
    b[14] = 0x46;
    b.splice(34..34, [1, 1, 1, 1]);
    let f = parse(&b, 0, None);
    data(&f);
    assert_eq!(f.udp, Some((0x1234, 0x5678)));
    // a header length that cannot be (4 words, or more than the frame holds) reads UDP at 34
    for words in [0x44, 0x4F] {
        let mut b = B::default().build();
        b[14] = words;
        assert_eq!(parse(&b, 0, None).udp, Some((0x1234, 0x5678)));
    }
}
