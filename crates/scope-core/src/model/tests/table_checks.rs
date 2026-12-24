// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The frame checks that need a table: `frame_long`, `udp_ports` and `ip_destination`.

use scope_decode::table::NAME_LEN;

use super::checks::{check_warnings, frame_of, set_total};
use super::*;
use crate::table::{DST_MULTICAST, DST_UNICAST, MODE_SAP, PortDef};

/// A receive record or port: any direction but [`DIR_TX`].
const DIR_RX: u8 = 2;
/// Port mode sampling ([`PortDef::mode`]).
const MODE_SAMPLING: u8 = 1;
/// The multicast destination of VL 16.
const VL16: [u8; 4] = [224, 224, 0, 16];
/// The unicast destination of [`unicast`] ports.
const TEN: [u8; 4] = [10, 1, 2, 5];

/// A transmit port of VL index 0 with UDP ports `src` → `dst` and a multicast destination.
fn port(src: u16, dst: u16) -> PortDef {
    PortDef {
        max_msg: 64,
        depth: 0,
        vl: 0,
        src_udp: src,
        dst_udp: dst,
        dst_user_id: 0,
        mode: MODE_SAMPLING,
        dir: DIR_TX,
        partition: 0,
        sub_vl: 0,
        dst_kind: DST_MULTICAST,
        dst_partition: 0,
        name: [0; NAME_LEN],
    }
}

/// [`port`] with the unicast destination [`TEN`].
fn unicast(src: u16, dst: u16) -> PortDef {
    PortDef {
        dst_kind: DST_UNICAST,
        dst_user_id: 0x0102,
        dst_partition: 5,
        ..port(src, dst)
    }
}

/// A table of VL 16 (index 0) on A and B, Lmax `lmax`, with `ports`.
fn table_of(lmax: u16, ports: Vec<PortDef>) -> Table {
    let mut t = table(&[(0x10, 4, 0x03)], &[(0, 0)]);
    t.vls[0].lmax = lmax;
    t.ports = ports;
    t
}

/// A valid frame of VL 16 on A with `len` captured bytes, UDP ports `src` → `dst` and IPv4
/// destination `addr`.
fn sent(len: usize, (src, dst): (u16, u16), addr: [u8; 4]) -> Vec<u8> {
    let mut f = frame_of(len);
    f[34..36].copy_from_slice(&src.to_be_bytes());
    f[36..38].copy_from_slice(&dst.to_be_bytes());
    f[30..34].copy_from_slice(&addr);
    set_ip_checksum(&mut f);
    f
}

/// A 60-byte frame like [`sent`], a later fragment (offset 8 bytes) whose bytes where a UDP
/// header would be are `src` → `dst`.
fn later_fragment((src, dst): (u16, u16), addr: [u8; 4]) -> Vec<u8> {
    let mut f = sent(60, (src, dst), addr);
    f[20..22].copy_from_slice(&1u16.to_be_bytes());
    set_ip_checksum(&mut f);
    f
}

/// The frame checks' warnings of the one frame `bytes` under table `t` (`None`: no table).
fn under(t: Option<Table>, bytes: &[u8]) -> Vec<WarningKind> {
    let mut raw = RawChannel::new("eth0", Some(Net::A));
    raw.push(0, bytes);
    let run = Run::build(meta(), t, vec![raw]);
    assert_eq!(run.channels[0].frames[0].kind, FrameKind::Data);
    check_warnings(&run).into_iter().map(|(.., k)| k).collect()
}

/// [`under`] a table of VL 16 with Lmax 1518 and `ports`.
fn with_ports(ports: &[PortDef], bytes: &[u8]) -> Vec<WarningKind> {
    under(Some(table_of(1518, ports.to_vec())), bytes)
}

#[test]
fn a_frame_over_the_lmax_of_its_vl_is_long() {
    let ports = vec![port(1100, 2100)];
    let t = || Some(table_of(128, ports.clone()));
    let good = (1100, 2100);
    assert_eq!(under(t(), &sent(124, good, VL16)), []);
    let lmax = 128;
    assert_eq!(
        under(t(), &sent(125, good, VL16)),
        [WarningKind::FrameLong { lmax }]
    );
    assert_eq!(
        under(t(), &sent(1514, good, VL16)),
        [WarningKind::FrameLong { lmax }]
    );
}

#[test]
fn udp_ports_of_no_port_of_the_vl_are_warned() {
    let ports = [port(1100, 2100)];
    assert_eq!(with_ports(&ports, &sent(60, (1100, 2100), VL16)), []);
    for pair in [(1100, 2999), (1101, 2100), (2100, 1100)] {
        let f = sent(60, pair, VL16);
        assert_eq!(with_ports(&ports, &f), [WarningKind::UdpPorts], "{pair:?}");
    }
}

#[test]
fn the_udp_ports_are_one_pair_of_one_port() {
    let ports = [port(1100, 2100), port(1101, 2101)];
    for pair in [(1100, 2100), (1101, 2101)] {
        assert_eq!(with_ports(&ports, &sent(60, pair, VL16)), [], "{pair:?}");
    }
    for pair in [(1100, 2101), (1101, 2100)] {
        let f = sent(60, pair, VL16);
        assert_eq!(with_ports(&ports, &f), [WarningKind::UdpPorts], "{pair:?}");
    }
}

#[test]
fn of_a_sap_port_only_the_source_port_is_compared() {
    let sap = PortDef {
        mode: MODE_SAP,
        dst_kind: 0,
        ..port(1100, 0)
    };
    for dst in [0, 2100, 5555] {
        let f = sent(60, (1100, dst), [10, 9, 9, 9]);
        assert_eq!(with_ports(&[sap], &f), [], "{dst}");
    }
    let f = sent(60, (1101, 5555), VL16);
    assert_eq!(with_ports(&[sap], &f), [WarningKind::UdpPorts]);
}

#[test]
fn a_frame_without_a_udp_header_where_scope_reads_it_has_no_udp_check() {
    let ports = [port(1100, 2100)];
    let f = later_fragment((7, 7), VL16);
    assert_eq!(with_ports(&ports, &f), []);
    // a header of 6 words: the UDP header starts 4 bytes later than where the ports are read
    let mut f = sent(60, (7, 7), VL16);
    f[14] = 0x46;
    set_ip_checksum_of(&mut f, 24);
    assert_eq!(with_ports(&ports, &f), []);
}

#[test]
fn a_header_length_that_cannot_be_keeps_the_port_checks_at_byte_34() {
    // 4 words, and 15 words (60 bytes) in a 60-byte frame: the header is read as 20 bytes, so
    // the UDP ports are read at byte 34 and checked
    let ports = [port(1100, 2100)];
    for words in [0x44, 0x4F] {
        let header = |mut f: Vec<u8>| {
            f[14] = words;
            set_ip_checksum(&mut f);
            f
        };
        let f = header(sent(60, (1100, 2100), VL16));
        assert_eq!(with_ports(&ports, &f), [], "{words:#04x}");
        let f = header(sent(60, (1100, 2999), VL16));
        assert_eq!(
            with_ports(&ports, &f),
            [WarningKind::UdpPorts],
            "{words:#04x}"
        );
        let addr = [10, 9, 9, 9];
        let f = header(sent(60, (1100, 2100), addr));
        let want = [WarningKind::IpDestination { addr }];
        assert_eq!(with_ports(&ports, &f), want, "{words:#04x}");
    }
}

#[test]
fn the_destination_of_a_multicast_port_is_its_vl() {
    let ports = [port(1100, 2100)];
    assert_eq!(with_ports(&ports, &sent(60, (1100, 2100), VL16)), []);
    for addr in [[224, 224, 0, 99], [224, 224, 1, 16], TEN] {
        let f = sent(60, (1100, 2100), addr);
        let want = [WarningKind::IpDestination { addr }];
        assert_eq!(with_ports(&ports, &f), want, "{addr:?}");
    }
}

#[test]
fn the_destination_of_a_unicast_port_is_its_end_system_and_partition() {
    let ports = [unicast(1100, 2100)];
    assert_eq!(with_ports(&ports, &sent(60, (1100, 2100), TEN)), []);
    for addr in [[10, 1, 2, 6], [10, 1, 3, 5], VL16] {
        let f = sent(60, (1100, 2100), addr);
        let want = [WarningKind::IpDestination { addr }];
        assert_eq!(with_ports(&ports, &f), want, "{addr:?}");
    }
}

#[test]
fn a_sap_port_or_an_unknown_kind_allows_any_destination() {
    let sap = PortDef {
        mode: MODE_SAP,
        ..port(1100, 2100)
    };
    let unknown = PortDef {
        dst_kind: 0,
        ..port(1100, 2100)
    };
    for p in [sap, unknown] {
        for addr in [VL16, TEN, [192, 168, 0, 1]] {
            let f = sent(60, (1100, 2100), addr);
            assert_eq!(with_ports(&[p], &f), [], "{p:?} {addr:?}");
        }
    }
}

#[test]
fn the_destination_is_that_of_the_port_the_udp_ports_name() {
    let ports = [port(1100, 2100), unicast(1101, 2101)];
    assert_eq!(with_ports(&ports, &sent(60, (1100, 2100), VL16)), []);
    assert_eq!(with_ports(&ports, &sent(60, (1101, 2101), TEN)), []);
    for (pair, addr) in [((1100, 2100), TEN), ((1101, 2101), VL16)] {
        let f = sent(60, pair, addr);
        let want = [WarningKind::IpDestination { addr }];
        assert_eq!(with_ports(&ports, &f), want, "{pair:?}");
    }
}

#[test]
fn one_source_port_with_the_address_of_its_other_port_is_warned() {
    let ports = [port(1100, 2100), unicast(1100, 2200)];
    assert_eq!(with_ports(&ports, &sent(60, (1100, 2100), VL16)), []);
    assert_eq!(with_ports(&ports, &sent(60, (1100, 2200), TEN)), []);
    let f = sent(60, (1100, 2100), TEN);
    let want = [WarningKind::IpDestination { addr: TEN }];
    assert_eq!(with_ports(&ports, &f), want);
}

#[test]
fn a_later_fragment_is_held_against_every_port_of_its_vl() {
    let ports = [port(1100, 2100), unicast(1101, 2101)];
    for addr in [VL16, TEN] {
        assert_eq!(with_ports(&ports, &later_fragment((7, 7), addr)), []);
    }
    let addr = [10, 9, 9, 9];
    let want = [WarningKind::IpDestination { addr }];
    assert_eq!(with_ports(&ports, &later_fragment((7, 7), addr)), want);
}

#[test]
fn wrong_udp_ports_bring_no_second_warning_for_an_address_of_the_vl() {
    let ports = [port(1100, 2100), unicast(1101, 2101)];
    for addr in [VL16, TEN] {
        let f = sent(60, (1100, 2999), addr);
        assert_eq!(with_ports(&ports, &f), [WarningKind::UdpPorts], "{addr:?}");
    }
    let addr = [10, 9, 9, 9];
    let f = sent(60, (1100, 2999), addr);
    let want = [WarningKind::IpDestination { addr }, WarningKind::UdpPorts];
    assert_eq!(with_ports(&ports, &f), want);
}

/// A 200-byte frame with wrong UDP ports and destination: one of each table check under a
/// table of VL 16 with Lmax 128 and one port.
fn wrong_for_the_table() -> Vec<u8> {
    sent(200, (1, 2), [10, 9, 9, 9])
}

/// The warnings of [`wrong_for_the_table`] under a table of VL 16 with Lmax 128 and one port.
const ALL_THREE: [WarningKind; 3] = [
    WarningKind::FrameLong { lmax: 128 },
    WarningKind::IpDestination {
        addr: [10, 9, 9, 9],
    },
    WarningKind::UdpPorts,
];

#[test]
fn the_table_checks_are_skipped_without_a_table() {
    let f = wrong_for_the_table();
    let t = table_of(128, vec![port(1100, 2100)]);
    assert_eq!(under(Some(t), &f), ALL_THREE);
    assert_eq!(under(None, &f), []);
}

#[test]
fn the_table_checks_are_skipped_for_a_vl_not_sent_in_the_table() {
    let f = wrong_for_the_table();
    // VL 16 only received; VL 32 sent with the ports
    let mut rx = table_of(128, vec![port(1100, 2100)]);
    rx.vls[0].dir = DIR_RX;
    assert_eq!(under(Some(rx), &f), []);
    let mut other = table_of(128, vec![port(1100, 2100)]);
    other.vls[0].vl_id = 0x20;
    let mut f32 = f.clone();
    f32[5] = 0x20;
    assert_eq!(under(Some(other.clone()), &f32), ALL_THREE);
    assert_eq!(under(Some(other), &f), []);
}

#[test]
fn a_transmit_vl_without_ports_has_its_length_checked_only() {
    let f = wrong_for_the_table();
    let lmax = 128;
    let mut t = table_of(lmax, vec![port(1100, 2100)]);
    t.ports[0].dir = DIR_RX;
    assert_eq!(under(Some(t), &f), [WarningKind::FrameLong { lmax }]);
    let t = table_of(lmax, vec![]);
    assert_eq!(under(Some(t), &f), [WarningKind::FrameLong { lmax }]);
}

#[test]
fn the_first_transmit_record_of_a_vl_gives_its_lmax_and_ports() {
    // a receive record of VL 16 first, then the transmit one at index 1 with the port
    let mut t = table_of(1518, vec![]);
    t.vls[0].dir = DIR_RX;
    t.vls.push(VlDef {
        lmax: 128,
        dir: DIR_TX,
        ..t.vls[0]
    });
    t.ports = vec![PortDef {
        vl: 1,
        ..port(1100, 2100)
    }];
    assert_eq!(under(Some(t.clone()), &sent(124, (1100, 2100), VL16)), []);
    let f = wrong_for_the_table();
    assert_eq!(under(Some(t), &f), ALL_THREE);
}

#[test]
fn of_two_transmit_records_of_a_vl_the_first_gives_its_lmax_and_ports() {
    // VL 16 sent twice: Lmax 128 with port 1100 -> 2100, then Lmax 1518 with 1101 -> 2101 to TEN
    let mut t = table_of(128, vec![]);
    t.vls.push(VlDef {
        lmax: 1518,
        ..t.vls[0]
    });
    t.ports = vec![
        port(1100, 2100),
        PortDef {
            vl: 1,
            ..unicast(1101, 2101)
        },
    ];
    assert_eq!(under(Some(t.clone()), &sent(124, (1100, 2100), VL16)), []);
    let lmax = 128;
    let f = sent(200, (1100, 2100), VL16);
    assert_eq!(
        under(Some(t.clone()), &f),
        [WarningKind::FrameLong { lmax }]
    );
    // the second record's port and its destination are not the VL's
    let f = sent(124, (1101, 2101), TEN);
    let addr = TEN;
    let want = [WarningKind::IpDestination { addr }, WarningKind::UdpPorts];
    assert_eq!(under(Some(t), &f), want);
}

#[test]
fn a_frame_with_every_fault_gets_each_warning_once() {
    let mut f = wrong_for_the_table();
    f[7] = 0x55;
    set_total(&mut f, 99);
    f[25] ^= 1;
    let t = table_of(128, vec![port(1100, 2100)]);
    let keys: Vec<&str> = under(Some(t), &f).iter().map(|k| k.key()).collect();
    assert_eq!(
        keys,
        [
            "frame_long",
            "source_mac",
            "ip_checksum",
            "ip_length",
            "ip_destination",
            "udp_ports"
        ]
    );
}
