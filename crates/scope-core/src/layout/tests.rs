// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
use super::*;
use crate::frame::{
    ETHERTYPE_IPV4, IP_HDR, IP_MF, IPPROTO_UDP, Proto, SRC_NET_A, UDP_HDR, Unparsed,
};

fn ipv4_header(total: u16, off: u16, mf: bool, proto: u8, src: [u8; 4], dst: [u8; 4]) -> Vec<u8> {
    let flags = (off / 8) | if mf { IP_MF } else { 0 };
    let mut h = vec![0x45, 0];
    h.extend_from_slice(&total.to_be_bytes());
    h.extend_from_slice(&[0x01, 0x02]);
    h.extend_from_slice(&flags.to_be_bytes());
    h.extend_from_slice(&[64, proto, 0, 0]);
    h.extend_from_slice(&src);
    h.extend_from_slice(&dst);
    h
}

/// A UDP header (checksum not used) and `payload`.
fn udp(sport: u16, dport: u16, payload: &[u8]) -> Vec<u8> {
    let mut u = Vec::new();
    u.extend_from_slice(&sport.to_be_bytes());
    u.extend_from_slice(&dport.to_be_bytes());
    u.extend_from_slice(
        &u16::try_from(UDP_HDR + payload.len())
            .unwrap()
            .to_be_bytes(),
    );
    u.extend_from_slice(&[0, 0]);
    u.extend_from_slice(payload);
    u
}

/// A VL record of `len` bytes: Ethernet (VL 19, source net A), IPv4 with `total` and the
/// fragment fields, `body` after the IPv4 header, zero fill, SN `sn` as the last byte.
fn vl_record(body: &[u8], total: u16, off: u16, mf: bool, len: usize, sn: u8) -> Vec<u8> {
    let mut r = vec![0x03, 0, 0, 0, 0, 0x13, 0x02, 0, 0, 0x01, 0x02, SRC_NET_A];
    r.extend_from_slice(&ETHERTYPE_IPV4.to_be_bytes());
    r.extend(ipv4_header(
        total,
        off,
        mf,
        IPPROTO_UDP,
        [10, 1, 2, 1],
        [224, 224, 0, 19],
    ));
    r.extend_from_slice(body);
    assert!(r.len() < len, "body fits the record");
    r.resize(len - 1, 0);
    r.push(sn);
    r
}

/// A non-VL IPv4 record (`proto`) with `body` after the IPv4 header, no fragment.
fn plain_ipv4_record(body: &[u8], proto: u8) -> Vec<u8> {
    let mut r = vec![0xff; 6];
    r.extend_from_slice(&[0x02, 0, 0, 0, 0, 0x01]);
    r.extend_from_slice(&ETHERTYPE_IPV4.to_be_bytes());
    let total = u16::try_from(IP_HDR + body.len()).unwrap();
    r.extend(ipv4_header(
        total,
        0,
        false,
        proto,
        [198, 51, 100, 1],
        [198, 51, 100, 2],
    ));
    r.extend_from_slice(body);
    r
}

fn names(groups: &[Group]) -> Vec<&'static str> {
    groups.iter().map(|g| g.name).collect()
}

fn field<'a>(groups: &'a [Group], name: &str) -> &'a FieldSpan {
    groups
        .iter()
        .flat_map(|g| &g.fields)
        .find(|f| f.name == name)
        .unwrap_or_else(|| panic!("no field {name}"))
}

/// The fields, in record order, cover `0..n` exactly once.
fn assert_covers_once(groups: &[Group], n: usize) {
    let mut at = 0;
    for f in groups.iter().flat_map(|g| &g.fields) {
        assert_eq!(
            f.bytes.start, at,
            "field {} starts where the last ended",
            f.name
        );
        at = f.bytes.end;
    }
    assert_eq!(at, n, "the fields end at the record end");
}

/// Every byte of the record has a field, and that field holds it.
fn assert_every_byte(groups: &[Group], n: usize) {
    for i in 0..n {
        let (g, f) = field_at(groups, i).unwrap_or_else(|| panic!("byte {i} has no field"));
        assert!(groups[g].fields[f].bytes.contains(&i), "byte {i}");
    }
    assert_eq!(field_at(groups, n), None);
}

#[test]
fn vl_first_fragment_has_five_groups_and_covers_the_record() {
    // IPv4 total 53 (20 + 33), no padding: the record is 68 bytes, SN last
    let body = udp(0x1234, 0x5678, &[0xAA; 25]);
    let rec = vl_record(&body, 53, 0, true, 68, 9);
    let groups = layout(&rec, FrameKind::Data);
    assert_eq!(
        names(&groups),
        ["Ethernet", "IPv4", "UDP", "UDP payload", "Sequence Number"]
    );
    let tints: Vec<Tint> = groups.iter().map(|g| g.tint).collect();
    assert_eq!(
        tints,
        [
            Tint::Ethernet,
            Tint::Ipv4,
            Tint::Udp,
            Tint::Payload,
            Tint::Sequence
        ]
    );
    assert_covers_once(&groups, rec.len());
    assert_every_byte(&groups, rec.len());
    let vl = field(&groups, "Destination: Virtual Link Identifier");
    assert_eq!((vl.bytes.clone(), vl.value.as_str()), (4..6, "VL 19"));
    assert!(
        field(&groups, "Source: Interface_ID")
            .value
            .starts_with('A')
    );
    assert_eq!(
        field(&groups, "Destination address").value,
        "224.224.0.19 · VL 19"
    );
    assert_eq!(
        field(&groups, "Source address").value,
        "10.1.2.1 · User_Defined_ID 0x0102 · partition 1"
    );
    let payload = field(&groups, "UDP payload");
    assert_eq!(
        (payload.bytes.clone(), payload.value.as_str()),
        (42..67, "25 B")
    );
    let sn = field(&groups, "Sequence Number");
    assert_eq!((sn.bytes.clone(), sn.value.as_str()), (67..68, "9"));
}

#[test]
fn vl_non_first_fragment_has_no_udp_group() {
    // fragment at offset 1472, more fragments; payload from byte 34 to the IPv4 end (74)
    let body = [0xAA; 40];
    let rec = vl_record(&body, 60, 1472, true, 75, 3);
    let groups = layout(&rec, FrameKind::Data);
    assert_eq!(
        names(&groups),
        ["Ethernet", "IPv4", "UDP payload", "Sequence Number"]
    );
    assert_covers_once(&groups, rec.len());
    let payload = field(&groups, "UDP payload");
    assert_eq!(
        (payload.bytes.clone(), payload.value.as_str()),
        (34..74, "40 B")
    );
    assert_eq!(
        field(&groups, "Flags / Fragment offset").value,
        "MF=1 · offset 1472"
    );
}

#[test]
fn vl_short_message_gets_padding_and_sn_last() {
    // 5 bytes of UDP payload: IPv4 ends at 47, the record is 60 bytes, padding 47..59
    let body = udp(0x1234, 0x5678, &[1, 2, 3, 4, 5]);
    let rec = vl_record(&body, 33, 0, false, 60, 0x7f);
    let groups = layout(&rec, FrameKind::Data);
    assert_eq!(
        names(&groups),
        ["Ethernet", "IPv4", "UDP", "UDP payload", "Sequence Number"]
    );
    assert_covers_once(&groups, 60);
    let payload = field(&groups, "UDP payload");
    assert_eq!(
        (payload.bytes.clone(), payload.value.as_str()),
        (42..47, "5 B")
    );
    let padding = field(&groups, "Padding");
    assert_eq!(
        (padding.bytes.clone(), padding.value.as_str()),
        (47..59, "12 B")
    );
    let sn = field(&groups, "Sequence Number");
    assert_eq!((sn.bytes.clone(), sn.value.as_str()), (59..60, "127"));
}

#[test]
fn a_total_length_beyond_the_record_gives_the_payload_that_is_there() {
    // IPv4 claims 200 bytes, the record has 68: the payload ends at the SN, and nothing is said of the rest
    let body = udp(0x1234, 0x5678, &[0xAA; 25]);
    let rec = vl_record(&body, 200, 0, false, 68, 9);
    let groups = layout(&rec, FrameKind::Data);
    assert_covers_once(&groups, rec.len());
    assert!(!has(&groups, "Padding"));
    let payload = field(&groups, "UDP payload");
    assert_eq!(
        (payload.bytes.clone(), payload.value.as_str()),
        (42..67, "25 B")
    );
    assert_eq!(field(&groups, "Sequence Number").value, "9");
}

fn has(groups: &[Group], name: &str) -> bool {
    groups
        .iter()
        .flat_map(|g| &g.fields)
        .any(|f| f.name == name)
}

#[test]
fn interface_id_names_its_bits() {
    let body = udp(0x1234, 0x5678, &[0xAA; 25]);
    let mut rec = vl_record(&body, 53, 0, true, 68, 9);
    rec[11] = 0x40;
    let groups = layout(&rec, FrameKind::Data);
    assert!(
        field(&groups, "Source: Interface_ID")
            .value
            .starts_with('B')
    );
    rec[11] = 0x60;
    let groups = layout(&rec, FrameKind::Data);
    assert_eq!(
        field(&groups, "Source: Interface_ID").value,
        "other (bits 011)"
    );
}

#[test]
fn tftp_record_without_its_opcode_is_data() {
    // a UDP to port 69 that ends at byte 43: the opcode is not there, its bytes are Data
    let full = plain_ipv4_record(&udp(0x1234, 69, &[0, 1]), IPPROTO_UDP);
    let rec = &full[..43];
    let groups = layout(rec, FrameKind::Other(Proto::Tftp));
    assert_covers_once(&groups, rec.len());
    assert!(
        groups.iter().all(|g| g.name != "TFTP"),
        "{:?}",
        names(&groups)
    );
    assert_eq!(field(&groups, "Data").bytes, 42..43);
}

#[test]
fn unparsed_short_record_is_data_only() {
    let rec = [0xAB; 10];
    let groups = layout(&rec, FrameKind::Unparsed(Unparsed::Short));
    assert_eq!(names(&groups), ["Data"]);
    assert_eq!(groups[0].tint, Tint::Payload);
    assert_eq!(groups[0].fields[0].bytes, 0..10);
    assert_eq!(groups[0].fields[0].value, "10 B");
}

#[test]
fn unparsed_record_of_20_bytes_has_ethernet_then_data() {
    let rec = [
        0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x0a, 0x0b, 0x0c, 0x0d, 0x0e, 0x0f, 0x86, 0xdd, 0, 0,
        0, 0, 0, 0,
    ];
    let groups = layout(&rec, FrameKind::Unparsed(Unparsed::NotIpv4));
    assert_eq!(names(&groups), ["Ethernet", "Data"]);
    assert_covers_once(&groups, rec.len());
    assert_eq!(field(&groups, "Destination").value, "01:02:03:04:05:06");
    assert_eq!(field(&groups, "Source").value, "0a:0b:0c:0d:0e:0f");
    assert_eq!(field(&groups, "Type").value, "0x86dd");
    assert_eq!(field(&groups, "Data").bytes, 14..20);
}

#[test]
fn unparsed_record_of_14_bytes_is_ethernet_only() {
    let rec = [0u8; 14];
    let groups = layout(&rec, FrameKind::Unparsed(Unparsed::Short));
    assert_eq!(names(&groups), ["Ethernet"]);
    assert_covers_once(&groups, 14);
}

#[test]
fn arp_frame_has_arp_fields_then_data() {
    let mut rec = vec![0xff; 6];
    rec.extend_from_slice(&[0x02, 0, 0, 0, 0, 0x01, 0x08, 0x06]);
    rec.extend_from_slice(&[0x00, 0x01, 0x08, 0x00, 0x06, 0x04, 0x00, 0x01]);
    rec.extend_from_slice(&[0x02, 0, 0, 0, 0, 0x01, 198, 51, 100, 1]);
    rec.extend_from_slice(&[0; 6]);
    rec.extend_from_slice(&[198, 51, 100, 2]);
    rec.resize(60, 0);
    let groups = layout(&rec, FrameKind::Other(Proto::Arp));
    assert_eq!(names(&groups), ["Ethernet", "ARP", "Data"]);
    assert_covers_once(&groups, 60);
    assert_eq!(field(&groups, "Type").value, "0x0806 ARP");
    assert_eq!(field(&groups, "Opcode").value, "1 request");
    let target = field(&groups, "Target IP");
    assert_eq!(
        (target.bytes.clone(), target.value.as_str()),
        (38..42, "198.51.100.2")
    );
    assert_eq!(field(&groups, "Data").bytes, 42..60);
}

#[test]
fn tftp_rrq_has_opcode_and_file_name() {
    let mut payload = vec![0, 1];
    payload.extend_from_slice(b"file.bin\0octet\0");
    let rec = plain_ipv4_record(&udp(0x1234, 69, &payload), IPPROTO_UDP);
    let groups = layout(&rec, FrameKind::Other(Proto::Tftp));
    assert_eq!(names(&groups), ["Ethernet", "IPv4", "UDP", "TFTP", "Data"]);
    assert_covers_once(&groups, rec.len());
    assert_eq!(field(&groups, "Source address").value, "198.51.100.1");
    let opcode = field(&groups, "Opcode");
    assert_eq!(
        (opcode.bytes.clone(), opcode.value.as_str()),
        (42..44, "1 RRQ")
    );
    let name = field(&groups, "File name");
    assert_eq!(
        (name.bytes.clone(), name.value.as_str()),
        (44..53, "file.bin")
    );
    assert_eq!(field(&groups, "Data").bytes, 53..rec.len());
}

#[test]
fn tftp_data_frame_has_opcode_only() {
    let rec = plain_ipv4_record(&udp(0x2345, 0x3456, &[0, 3, 0, 1, 0xAA, 0xAA]), IPPROTO_UDP);
    let groups = layout(&rec, FrameKind::Other(Proto::Tftp));
    assert_covers_once(&groups, rec.len());
    let tftp = groups.iter().find(|g| g.name == "TFTP").unwrap();
    assert_eq!(tftp.fields.len(), 1);
    assert_eq!(tftp.fields[0].value, "3 DATA");
    assert_eq!(field(&groups, "Data").bytes, 44..rec.len());
}

#[test]
fn every_byte_has_its_field_for_every_kind() {
    let body = udp(0x1234, 0x5678, &[0xAA; 25]);
    let mut rrq = vec![0, 1];
    rrq.extend_from_slice(b"f\0octet\0");
    let cases = [
        (vl_record(&body, 53, 0, true, 68, 9), FrameKind::Data),
        (
            vl_record(&[0xAA; 40], 60, 1472, true, 75, 3),
            FrameKind::Data,
        ),
        (
            vl_record(&udp(1, 2, &[5; 5]), 33, 0, false, 60, 1),
            FrameKind::Data,
        ),
        (vl_record(&body, 200, 0, false, 68, 9), FrameKind::Data),
        (vec![0xAB; 10], FrameKind::Unparsed(Unparsed::Short)),
        (vec![0xAB; 20], FrameKind::Unparsed(Unparsed::NotIpv4)),
        (
            plain_ipv4_record(&udp(0x1234, 69, &rrq), IPPROTO_UDP),
            FrameKind::Other(Proto::Tftp),
        ),
    ];
    for (rec, kind) in cases {
        let groups = layout(&rec, kind);
        assert_covers_once(&groups, rec.len());
        assert_every_byte(&groups, rec.len());
    }
}

/// `(group, field, bytes, value)` of every field of `groups`, in record order.
fn rows(groups: &[Group]) -> Vec<(&'static str, &'static str, Range<usize>, String)> {
    groups
        .iter()
        .flat_map(|g| {
            g.fields
                .iter()
                .map(|f| (g.name, f.name, f.bytes.clone(), f.value.clone()))
        })
        .collect()
}

/// [`rows`] written as `(group, field, start, end, value)` literals.
fn want(
    rows: &[(&'static str, &'static str, usize, usize, &str)],
) -> Vec<(&'static str, &'static str, Range<usize>, String)> {
    rows.iter()
        .map(|&(g, f, start, end, v)| (g, f, start..end, v.to_string()))
        .collect()
}

/// The Ethernet and IPv4 rows of the VL records of [`vl_record`] with total length 53 and MF
/// set, with the IPv4 header length text `ihl`.
fn vl_header_rows(
    ihl: &'static str,
) -> Vec<(&'static str, &'static str, usize, usize, &'static str)> {
    vec![
        (
            "Ethernet",
            "Destination: Constant field",
            0,
            4,
            "03:00:00:00",
        ),
        (
            "Ethernet",
            "Destination: Virtual Link Identifier",
            4,
            6,
            "VL 19",
        ),
        ("Ethernet", "Source: Constant field", 6, 9, "02:00:00"),
        ("Ethernet", "Source: User_Defined_ID", 9, 11, "0x0102"),
        ("Ethernet", "Source: Interface_ID", 11, 12, "A (bits 001)"),
        ("Ethernet", "Type", 12, 14, "0x0800 IPv4"),
        ("IPv4", "Version / IHL", 14, 15, ihl),
        ("IPv4", "Type of service", 15, 16, "0x00"),
        ("IPv4", "Total length", 16, 18, "53"),
        ("IPv4", "Identification", 18, 20, "258"),
        ("IPv4", "Flags / Fragment offset", 20, 22, "MF=1 · offset 0"),
        ("IPv4", "Time to live", 22, 23, "64"),
        ("IPv4", "Protocol", 23, 24, "17 UDP"),
        ("IPv4", "Header checksum", 24, 26, "0x0000"),
        (
            "IPv4",
            "Source address",
            26,
            30,
            "10.1.2.1 · User_Defined_ID 0x0102 · partition 1",
        ),
        (
            "IPv4",
            "Destination address",
            30,
            34,
            "224.224.0.19 · VL 19",
        ),
    ]
}

/// The first `len - 1` bytes of a 68-byte VL first fragment, then its SN.
fn cut_vl_record(len: usize) -> Vec<u8> {
    let body = udp(0x1234, 0x5678, &[0xAA; 25]);
    let full = vl_record(&body, 53, 0, true, 68, 9);
    let mut rec = full[..len - 1].to_vec();
    rec.push(9);
    rec
}

#[test]
fn a_vl_record_cut_after_its_ipv4_header_shows_the_headers_and_the_sn() {
    let mut rows35 = vl_header_rows("4 / 20 B");
    rows35.push(("Sequence Number", "Sequence Number", 34, 35, "9"));
    assert_eq!(
        rows(&layout(&cut_vl_record(35), FrameKind::Data)),
        want(&rows35)
    );
    // 41 bytes: the UDP checksum would reach the SN, so it is no field
    let mut rows41 = vl_header_rows("4 / 20 B");
    rows41.extend([
        ("UDP", "Source port", 34, 36, "4660"),
        ("UDP", "Destination port", 36, 38, "22136"),
        ("UDP", "Length", 38, 40, "33"),
        ("Sequence Number", "Sequence Number", 40, 41, "9"),
    ]);
    assert_eq!(
        rows(&layout(&cut_vl_record(41), FrameKind::Data)),
        want(&rows41)
    );
}

#[test]
fn the_udp_header_of_a_vl_record_stands_after_the_ipv4_options() {
    let mut rec = cut_vl_record(68);
    rec[14] = 0x46;
    rec.splice(34..34, [1; 4]);
    rec[17] = 57;
    let mut all = vl_header_rows("4 / 24 B");
    all[8] = ("IPv4", "Total length", 16, 18, "57");
    all.extend([
        ("IPv4", "Options", 34, 38, "4 B"),
        ("UDP", "Source port", 38, 40, "4660"),
        ("UDP", "Destination port", 40, 42, "22136"),
        ("UDP", "Length", 42, 44, "33"),
        ("UDP", "Checksum", 44, 46, "0x0000 (not used)"),
        ("UDP payload", "UDP payload", 46, 71, "25 B"),
        ("Sequence Number", "Sequence Number", 71, 72, "9"),
    ]);
    assert_eq!(rows(&layout(&rec, FrameKind::Data)), want(&all));
    // a later fragment has its payload there
    rec[20] = 0x20;
    rec[21] = 1;
    let groups = layout(&rec, FrameKind::Data);
    assert_covers_once(&groups, rec.len());
    assert!(!has(&groups, "Source port"));
    assert_eq!(field(&groups, "UDP payload").bytes, 38..71);
    // header lengths that cannot be: below 20 B, and beyond the record
    for ihl in [0x44, 0x4F] {
        let mut rec = cut_vl_record(68);
        rec[14] = ihl;
        let groups = layout(&rec, FrameKind::Data);
        assert_covers_once(&groups, rec.len());
        assert!(!has(&groups, "Options"));
        assert_eq!(field(&groups, "Source port").bytes, 34..36);
    }
}

#[test]
fn tftp_after_ipv4_options_has_its_opcode_and_file_name() {
    let mut rec = plain_ipv4_record(&udp(0x1234, 69, b"\0\x01f.bin\0octet\0"), IPPROTO_UDP);
    rec.splice(34..34, [1; 8]);
    rec[14] = 0x47;
    let groups = layout(&rec, FrameKind::Other(Proto::Tftp));
    assert_covers_once(&groups, rec.len());
    assert_eq!(field(&groups, "Options").bytes, 34..42);
    assert_eq!(field(&groups, "Destination port").value, "69");
    let opcode = field(&groups, "Opcode");
    assert_eq!(
        (opcode.bytes.clone(), opcode.value.as_str()),
        (50..52, "1 RRQ")
    );
    assert_eq!(field(&groups, "File name").value, "f.bin");
    // cut inside the opcode
    let groups = layout(&rec[..51], FrameKind::Other(Proto::Tftp));
    assert_covers_once(&groups, 51);
    assert!(!has(&groups, "Opcode"));
}

#[test]
fn a_field_cut_by_the_record_end_reads_its_missing_bytes_as_zero() {
    // a UDP record of 37 bytes: its destination port has one byte, 0x56, read as 0x5600
    let full = plain_ipv4_record(&udp(0x1234, 0x5678, &[1, 2]), IPPROTO_UDP);
    let groups = layout(&full[..37], FrameKind::Other(Proto::Udp));
    let got = rows(&groups);
    assert_eq!(
        got[got.len() - 2..],
        want(&[
            ("UDP", "Source port", 34, 36, "4660"),
            ("UDP", "Destination port", 36, 37, "22016"),
        ])
    );
    assert_eq!(field(&groups, "Total length").value, "30");
}
