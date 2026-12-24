// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Decoding of `tx_100` frames and of hand-built ones, and the predicates.
//!
//! The frames are built and edited by literal offsets (the IPv4 header of RFC 791, section 3.1),
//! not by the module's constants, so a wrong constant fails here.

use super::*;
use crate::common::classic_records;
use crate::table::{self, DST_MULTICAST, MODE_SAP, PortDef};

const TX100_PCAP: &[u8] = include_bytes!("../../../../tests/data/tx_100.pcap");
const TX100_TABLE: &[u8] = include_bytes!("../../../../tests/data/tx_100.table.bin");

/// Frame `i` of `tx_100.pcap`.
fn tx100_frame(i: usize) -> Vec<u8> {
    classic_records(TX100_PCAP)[i].data.to_vec()
}

/// A 60-byte VL frame: VL 19 on network A, IPv4 header without options (identification 7,
/// TTL 1, UDP, checksum 0, `10.1.2.1` to `224.224.0.19`), UDP 1102 to 2102, SN 9 last.
fn vl_frame() -> Vec<u8> {
    let mut f = vec![
        0x03, 0, 0, 0, 0, 0x13, 0x02, 0, 0, 0x01, 0x02, 0x20, 0x08, 0x00,
    ];
    f.extend_from_slice(&[0x45, 0, 0, 45, 0, 7, 0, 0, 1, 17, 0, 0]);
    f.extend_from_slice(&[10, 1, 2, 1, 224, 224, 0, 19]);
    f.extend_from_slice(&[0x04, 0x4e, 0x08, 0x36, 0, 25, 0, 0]);
    f.resize(59, 0xAA);
    f.push(9);
    f
}

/// The IPv4 header of frame `b` by [`ip_header`], from the header [`decode`] reads.
fn header_of(b: &[u8]) -> Option<&[u8]> {
    ip_header(b, &decode(b).ipv4?)
}

/// [`vl_frame`] with 4 bytes of options (no operation) after the first 20 bytes of its IPv4
/// header and its header length field set to 6 words.
fn with_options() -> Vec<u8> {
    let mut f = vl_frame();
    f[14] = 0x46;
    f.splice(34..34, [1, 1, 1, 1]);
    f
}

#[test]
fn a_tx100_first_fragment_decodes_field_by_field() {
    // record 0 (xxd): 03:00:00:00:00:13 02:00:00:01:02:20 0800, 45 00 05d4 0002 2000 01 11
    // a722 0a010201 e0e00013, UDP 044e 0836 07d8 0000, SN 0
    let b = tx100_frame(0);
    let d = decode(&b);
    assert_eq!(d.len, 1507);
    assert_eq!(
        d.eth,
        Some(Ethernet {
            dst: [0x03, 0, 0, 0, 0, 0x13],
            src: [0x02, 0, 0, 0x01, 0x02, 0x20],
            ethertype: 0x0800,
        })
    );
    assert_eq!(
        d.ipv4,
        Some(Ipv4 {
            version: 4,
            ihl: 5,
            tos: 0,
            total_len: 1492,
            id: 2,
            reserved_flag: false,
            df: false,
            mf: true,
            frag_units: 0,
            ttl: 1,
            protocol: 17,
            checksum: 0xa722,
            src: [10, 1, 2, 1],
            dst: [224, 224, 0, 19],
            header_len: 20,
            header_len_from_ihl: true,
        })
    );
    assert_eq!(
        d.udp,
        Some(Udp {
            at: 34,
            src_port: 1102,
            dst_port: 2102,
            length: 2008,
            checksum: 0,
        })
    );
    assert_eq!(d.sn, Some(0));
}

#[test]
fn a_tx100_later_fragment_has_no_udp_header() {
    // record 3: identification 2, flags and offset 00b8 (184 units of 8 bytes, MF clear), SN 1
    let b = tx100_frame(3);
    let d = decode(&b);
    let ip = d.ipv4.unwrap();
    assert_eq!((ip.id, ip.frag_units, ip.mf, ip.df), (2, 184, false, false));
    assert_eq!((ip.total_len, ip.checksum), (0x022c, 0xca12));
    assert_eq!(d.udp, None);
    assert_eq!((d.len, d.sn), (571, Some(1)));
}

#[test]
fn short_frames_decode_as_far_as_their_bytes_go() {
    let full = vl_frame();
    let d = decode(&full[..13]);
    assert_eq!(
        (d.len, d.eth, d.ipv4, d.udp, d.sn),
        (13, None, None, None, None)
    );
    let d = decode(&full[..14]);
    assert_eq!(d.eth.map(|e| e.ethertype), Some(0x0800));
    assert_eq!((d.ipv4, d.udp, d.sn), (None, None, None));
    let d = decode(&full[..33]);
    assert!(d.eth.is_some() && d.ipv4.is_none());
    // 34 bytes: the IPv4 header and no SN
    let d = decode(&full[..34]);
    assert_eq!(d.ipv4.map(|ip| ip.dst), Some([224, 224, 0, 19]));
    assert_eq!((d.udp, d.sn), (None, None));
    // 35 bytes: the last is the SN; no UDP header
    let d = decode(&full[..35]);
    assert_eq!((d.udp, d.sn), (None, Some(full[34])));
    // the UDP header needs its 8 bytes: 41 bytes hold 7, 42 all
    assert_eq!(decode(&full[..41]).udp, None);
    let udp = decode(&full[..42])
        .udp
        .map(|u| (u.at, u.src_port, u.length));
    assert_eq!(udp, Some((34, 1102, 25)));
    assert_eq!(decode(&[]).len, 0);
}

#[test]
fn an_arp_frame_is_ethernet_only_and_has_no_sn() {
    let mut b = vec![0xff; 6];
    b.extend_from_slice(&[0x02, 0, 0, 0, 0, 0x01, 0x08, 0x06]);
    b.extend_from_slice(&[0, 1, 8, 0, 6, 4, 0, 1]);
    b.resize(42, 0);
    let d = decode(&b);
    assert_eq!(d.eth.map(|e| e.ethertype), Some(0x0806));
    assert_eq!((d.ipv4, d.udp, d.sn), (None, None, None));
}

#[test]
fn ipv4_options_move_the_udp_header() {
    let b = with_options();
    let d = decode(&b);
    let ip = d.ipv4.unwrap();
    assert_eq!(
        (ip.ihl, ip.header_len, ip.header_len_from_ihl),
        (6, 24, true)
    );
    let udp = d.udp.unwrap();
    assert_eq!(
        (udp.at, udp.src_port, udp.dst_port, udp.length),
        (38, 1102, 2102, 25)
    );
}

#[test]
fn a_header_length_that_cannot_be_is_read_as_20_bytes() {
    // 4 words; 15 words (60 bytes) in a 60-byte frame; 12 words (48 bytes) reaching the SN of
    // a 62-byte frame
    for (words, len) in [(0x44, 60), (0x4F, 60), (0x4C, 62)] {
        let mut b = vl_frame();
        b.resize(len - 1, 0xAA);
        b.push(9);
        b[14] = words;
        let d = decode(&b);
        let ip = d.ipv4.unwrap();
        assert_eq!(ip.ihl, words & 0x0F);
        assert_eq!(
            (ip.header_len, ip.header_len_from_ihl),
            (20, false),
            "{words:#04x}"
        );
        let udp = d.udp.unwrap();
        assert_eq!((udp.at, udp.src_port, udp.dst_port), (34, 1102, 2102));
        assert_eq!(header_of(&b).map(<[u8]>::len), Some(20), "{words:#04x}");
    }
}

#[test]
fn a_header_that_ends_before_the_sn_is_read_whole() {
    // 12 words (48 bytes) end just before the SN of a 63-byte frame; 11 words fit a 60-byte one
    for (words, len, header) in [(0x4C, 63, 48), (0x4B, 60, 44)] {
        let mut b = vl_frame();
        b.resize(len - 1, 0xAA);
        b.push(9);
        b[14] = words;
        let ip = decode(&b).ipv4.unwrap();
        assert_eq!((ip.header_len, ip.header_len_from_ihl), (header, true));
        assert_eq!(header_of(&b), Some(&b[14..14 + header]));
    }
}

#[test]
fn flags_and_fragment_offset_split() {
    let mut b = vl_frame();
    b[20..22].copy_from_slice(&[0xE0, 0x01]);
    let ip = decode(&b).ipv4.unwrap();
    assert_eq!(
        (ip.reserved_flag, ip.df, ip.mf, ip.frag_units),
        (true, true, true, 1)
    );
    assert_eq!(decode(&b).udp, None, "not the first fragment");
    b[20..22].copy_from_slice(&[0x1F, 0xFF]);
    let ip = decode(&b).ipv4.unwrap();
    assert_eq!(
        (ip.reserved_flag, ip.df, ip.mf, ip.frag_units),
        (false, false, false, 0x1FFF)
    );
}

#[test]
fn a_protocol_other_than_udp_has_no_udp_header() {
    let mut b = vl_frame();
    b[23] = 1;
    let d = decode(&b);
    assert_eq!(d.ipv4.map(|ip| ip.protocol), Some(1));
    assert_eq!(d.udp, None);
}

#[test]
fn another_ethertype_or_version_decodes_as_such() {
    let mut b = vl_frame();
    b[14] = 0x65;
    assert_eq!(decode(&b).ipv4.map(|ip| (ip.version, ip.ihl)), Some((6, 5)));
    b[12..14].copy_from_slice(&[0x86, 0xDD]);
    let d = decode(&b);
    assert_eq!((d.ipv4, d.udp, d.sn), (None, None, None));
}

#[test]
fn ipv4_at_reads_the_header_at_its_place_whatever_the_ethertype() {
    let b = vl_frame();
    let ip = decode(&b).ipv4.unwrap();
    assert_eq!(ipv4_at(&b), Some(ip));
    let mut other = b.clone();
    other[12..14].copy_from_slice(&[0x86, 0xDD]);
    assert_eq!(ipv4_at(&other), Some(ip));
    // An ARP frame: its bytes 14 on read as an IPv4 header all the same.
    let mut arp = b.clone();
    arp[12..14].copy_from_slice(&[0x08, 0x06]);
    assert_eq!(ipv4_at(&arp).map(|ip| ip.total_len), Some(45));
    // The 20 header bytes end at byte 34.
    assert_eq!(ipv4_at(&b[..34]).map(|ip| ip.dst), Some([224, 224, 0, 19]));
    assert_eq!(ipv4_at(&b[..33]), None);
    assert_eq!(ipv4_at(&b[..14]), None);
    assert_eq!(ipv4_at(&[]), None);
}

#[test]
fn the_field_readers_read_at_the_places_of_the_layout() {
    let b = vl_frame();
    assert_eq!(ip_total_at(&b), Some(45));
    assert_eq!(addresses_at(&b), Some(([10, 1, 2, 1], [224, 224, 0, 19])));
    assert_eq!(addresses_at(&b[..33]), None);
    // The UDP header, whatever the protocol, the offset and the header length.
    let mut f = b.clone();
    f[20..22].copy_from_slice(&[0x20, 0x14]);
    (f[23], f[14]) = (1, 0x46);
    let udp = udp_at(&f).unwrap();
    assert_eq!(
        (udp.at, udp.src_port, udp.dst_port, udp.length),
        (34, 1102, 2102, 25)
    );
    assert_eq!(udp_at(&b[..42]).map(|u| u.at), Some(34));
    assert_eq!(udp_at(&b[..41]), None);
}

#[test]
fn field_value_reads_the_bytes_present() {
    let b = vl_frame();
    let whole = |value| Some(FieldValue { value, whole: true });
    assert_eq!(field_value(&b, IP_TOTAL_LEN), whole(45));
    assert_eq!(field_value(&b, ETH_SRC), whole(0x0200_0001_0220));
    assert_eq!(field_value(&b, IP_DST), whole(0xE0E0_0013));
    // cut after its first byte: the missing byte reads 0
    assert_eq!(
        field_value(&b[..37], UDP_DST),
        Some(FieldValue {
            value: 0x0800,
            whole: false
        })
    );
    assert_eq!(field_value(&b[..36], UDP_DST), None);
    // a frame that ends with the field holds it whole
    assert_eq!(field_value(&b[..38], UDP_DST), whole(0x0836));
    assert_eq!(field_value(&b, 60..62), None);
    assert_eq!(field_value(&b, 0..9), None, "wider than 8 bytes");
    assert_eq!(field_value(&b, 5..5), None, "no byte");
}

#[test]
fn the_field_ranges_are_those_of_the_headers() {
    let at = |r: Range<usize>| (r.start, r.end);
    assert_eq!(
        [ETH_DST, ETH_SRC, ETH_TYPE].map(at),
        [(0, 6), (6, 12), (12, 14)]
    );
    assert_eq!(
        [
            DST_CONSTANT,
            DST_VL_ID,
            SRC_CONSTANT,
            SRC_USER_ID,
            SRC_INTERFACE_ID
        ]
        .map(at),
        [(0, 4), (4, 6), (6, 9), (9, 11), (11, 12)]
    );
    assert_eq!(
        [
            IP_VERSION_IHL,
            IP_TOS,
            IP_TOTAL_LEN,
            IP_ID,
            IP_FLAGS_FRAG,
            IP_TTL,
            IP_PROTOCOL,
            IP_CHECKSUM,
            IP_SRC,
            IP_DST
        ]
        .map(at),
        [
            (14, 15),
            (15, 16),
            (16, 18),
            (18, 20),
            (20, 22),
            (22, 23),
            (23, 24),
            (24, 26),
            (26, 30),
            (30, 34)
        ]
    );
    assert_eq!(
        [UDP_SRC, UDP_DST, UDP_LENGTH, UDP_CHECKSUM].map(at),
        [(34, 36), (36, 38), (38, 40), (40, 42)]
    );
    assert_eq!((ETH_HDR, IP_HDR, UDP_HDR), (14, 20, 8));
}

#[test]
fn the_checksum_of_every_tx100_header_is_right() {
    for (i, r) in classic_records(TX100_PCAP).iter().enumerate() {
        assert_eq!(ipv4_checksum(&r.data[14..34]), 0, "frame {i}");
    }
}

#[test]
fn the_checksum_of_a_header_with_its_field_zeroed_is_the_field() {
    // record 0's words without the checksum: 4500 + 05d4 + 0002 + 2000 + 0111 + 0a01 + 0201
    // + e0e0 + 0013 = 0x158dc, folded 0x58dd, complemented 0xa722
    let mut h = tx100_frame(0)[14..34].to_vec();
    h[10..12].fill(0);
    assert_eq!(ipv4_checksum(&h), 0xa722);
    // vl_frame's words: 4500 + 002d + 0007 + 0111 + 0a01 + 0201 + e0e0 + 0013 = 0x1333a,
    // folded 0x333b, complemented 0xccc4
    let b = vl_frame();
    assert_eq!(ipv4_checksum(&b[14..34]), 0xccc4);
    // an odd byte is the high byte of a last word (RFC 1071: [Z, 0])
    assert_eq!(ipv4_checksum(&[0x12]), !0x1200);
    assert_eq!(ipv4_checksum(&[]), 0xFFFF);
}

#[test]
fn both_forms_of_zero_in_the_checksum_field_are_right() {
    // the identification makes the other words sum to 0xFFFF
    let mut h = vl_frame()[14..34].to_vec();
    h[4..6].copy_from_slice(&(0xccc4_u16 + 7).to_be_bytes());
    for field in [[0, 0], [0xFF, 0xFF]] {
        h[10..12].copy_from_slice(&field);
        assert_eq!(ipv4_checksum(&h), 0, "{field:?}");
    }
    h[10..12].copy_from_slice(&[0, 1]);
    assert_eq!(ipv4_checksum(&h), 0xFFFE);
}

#[test]
fn the_checksum_covers_the_options() {
    let mut b = with_options();
    let header = header_of(&b).unwrap().to_vec();
    assert_eq!(header.len(), 24);
    let sum = ipv4_checksum(&header);
    b[24..26].copy_from_slice(&sum.to_be_bytes());
    assert_eq!(ipv4_checksum(header_of(&b).unwrap()), 0);
    b[37] = 0;
    assert_ne!(ipv4_checksum(header_of(&b).unwrap()), 0);
}

#[test]
fn ip_header_needs_an_ipv4_header() {
    let b = vl_frame();
    assert_eq!(header_of(&b[..33]), None);
    assert_eq!(header_of(&b[..34]).map(<[u8]>::len), Some(20));
    let mut arp = b.clone();
    arp[12..14].copy_from_slice(&[0x08, 0x06]);
    assert_eq!(header_of(&arp), None);
    // a header length past the bytes of the frame
    let ip = decode(&with_options()).ipv4.unwrap();
    assert_eq!(ip.header_len, 24);
    assert_eq!(ip_header(&b[..37], &ip), None);
}

#[test]
fn the_checksum_field_a_header_should_hold() {
    // tx_100's record 0 holds its right checksum; vl_frame's field is 0 (0xccc4 above)
    let h = tx100_frame(0)[14..34].to_vec();
    assert_eq!(ipv4_checksum_field(&h), 0xa722);
    assert_eq!(ipv4_checksum_field(&vl_frame()[14..34]), 0xccc4);
    // whatever the field holds, and over the options too
    let mut b = with_options();
    b[24..26].copy_from_slice(&[0x12, 0x34]);
    let sum = ipv4_checksum_field(header_of(&b).unwrap());
    b[24..26].copy_from_slice(&sum.to_be_bytes());
    assert_eq!(ipv4_checksum(header_of(&b).unwrap()), 0);
}

#[test]
fn with_fcs_adds_four_bytes() {
    assert_eq!(with_fcs(60), Some(64));
    assert_eq!(with_fcs(0), Some(4));
    assert_eq!(with_fcs(usize::MAX - 4), Some(usize::MAX));
    assert_eq!(with_fcs(usize::MAX - 3), None);
    assert_eq!((MIN_WIRE_FRAME, MIN_IP_TOTAL, FCS_BYTES), (64, 21, 4));
}

#[test]
fn the_constant_fields_of_the_source_mac() {
    let good = [0x02, 0, 0, 0x01, 0x02, 0x20];
    assert!(src_mac_constant_ok(good));
    for (at, value) in [(0, 0x00), (0, 0x03), (1, 0x55), (1, 0x01), (2, 0x80)] {
        let mut mac = good;
        mac[at] = value;
        assert!(
            !src_mac_prefix_ok(mac) && src_mac_zero_bits_ok(mac),
            "byte {at}"
        );
        assert!(!src_mac_constant_ok(mac), "byte {at}");
    }
    for bit in 0..5 {
        let mut mac = good;
        mac[5] |= 1 << bit;
        assert!(
            src_mac_prefix_ok(mac) && !src_mac_zero_bits_ok(mac),
            "bit {bit}"
        );
        assert!(!src_mac_constant_ok(mac), "bit {bit}");
    }
    // the User_Defined_ID and the Interface_ID are no constant field
    for last in [0x20, 0x40, 0x00, 0x60, 0xE0] {
        assert!(
            src_mac_constant_ok([0x02, 0, 0, 0xFF, 0xFE, last]),
            "{last:#04x}"
        );
    }
}

#[test]
fn udp_ports_match_a_port_by_both_or_a_sap_port_by_its_source() {
    let t = table::decode(TX100_TABLE).unwrap().table;
    let p = PortDef {
        src_udp: 1100,
        dst_udp: 2100,
        dst_kind: DST_MULTICAST,
        ..t.ports[0]
    };
    assert!(port_matches(&p, (1100, 2100)));
    for udp in [(1100, 2999), (1101, 2100), (2100, 1100)] {
        assert!(!port_matches(&p, udp), "{udp:?}");
    }
    let sap = PortDef {
        mode: MODE_SAP,
        dst_kind: 0,
        ..p
    };
    for dst in [0, 2100, 5555] {
        assert!(port_matches(&sap, (1100, dst)), "{dst}");
    }
    assert!(!port_matches(&sap, (1101, 2100)));
}
