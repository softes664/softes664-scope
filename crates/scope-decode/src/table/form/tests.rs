// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The values each record of a table allows its fields, on the `tx_100` table with one record made
//! another kind of record and one field changed, the CRC written again.
//!
//! Offsets, names and allowed values are written out from HLR-CFG-002 to 008, 029 to 031, 038 and
//! 041 to 043, not taken from the module's constants.

use super::*;
use crate::table::decode;
use crate::test_util::renew_crc;

const TX100: &[u8] = include_bytes!("../../../../../tests/data/tx_100.table.bin");

/// Offset of the first VL record.
const VL: usize = 64;
/// Offset of the first port record of `tx_100`: transmit, sampling, multicast.
const PORT: usize = 112;
/// Offset of the first schedule entry of `tx_100`, a TX entry; the second one is an RX entry.
const ENTRY: usize = 280;

/// `b` with its CRC-32 written again ([`renew_crc`]).
fn sealed(mut b: Vec<u8>) -> Vec<u8> {
    renew_crc(&mut b);
    b
}

/// The diagnostics of `tx_100` after `edit`.
fn after(edit: impl FnOnce(&mut Vec<u8>)) -> Vec<TableDiagnostic> {
    let mut b = TX100.to_vec();
    edit(&mut b);
    decode(&sealed(b)).unwrap().diagnostics
}

/// The diagnostic of field `name` holding `value` at `place`.
fn field(place: TablePlace, name: &'static str, value: u32) -> TableDiagnostic {
    TableDiagnostic {
        place,
        kind: TableDiagnosticKind::Field { name, value },
    }
}

/// The place of the header field at `offset`.
fn header_at(offset: usize) -> TablePlace {
    TablePlace::Header { offset }
}

/// Makes the first record of `tx_100` the kind a case needs.
type Setup = fn(&mut [u8]);

/// One field of one kind of record.
struct Case {
    /// Makes the record.
    setup: Setup,
    /// The place its diagnostic names.
    place: TablePlace,
    /// The field's name.
    name: &'static str,
    /// Its offset in the file and its bytes.
    at: (usize, usize),
    /// The values allowed: ranges, both ends included.
    allowed: &'static [(u32, u32)],
}

impl Case {
    /// The values to try: every one of a one-byte field; else 0, the largest one and each end of
    /// each range with its neighbours.
    fn values(&self) -> Vec<u32> {
        let (_, len) = self.at;
        let most = u32::MAX >> (32 - 8 * len);
        if len == 1 {
            return (0..=most).collect();
        }
        let mut out = vec![0, most];
        for &(from, to) in self.allowed {
            for v in [from, to] {
                out.extend([v.saturating_sub(1), v, v.saturating_add(1).min(most)]);
            }
        }
        out
    }

    /// Asserts that the record made is valid, that each allowed value is taken and that each other
    /// one is the only diagnostic.
    fn check(&self) {
        let (at, len) = self.at;
        assert_eq!(after(|b| (self.setup)(b)), [], "{} setup", self.name);
        let mut refused = 0;
        for v in self.values() {
            let got = after(|b| {
                (self.setup)(b);
                b[at..at + len].copy_from_slice(&v.to_be_bytes()[4 - len..]);
            });
            if self
                .allowed
                .iter()
                .any(|&(from, to)| (from..=to).contains(&v))
            {
                assert_eq!(got, [], "{} {v} is allowed", self.name);
            } else {
                assert_eq!(got, [field(self.place, self.name, v)], "{} {v}", self.name);
                refused += 1;
            }
        }
        let every = self.allowed == [(0, u32::MAX >> (32 - 8 * len))];
        assert_eq!(refused == 0, every, "{}: {refused} refused", self.name);
    }
}

/// Leaves the record as it is.
fn as_is(_: &mut [u8]) {}

#[test]
fn header_fields_hold_their_values() {
    let case = |name, offset, len, allowed| Case {
        setup: as_is,
        place: header_at(offset),
        name,
        at: (offset, len),
        allowed,
    };
    for c in [
        case("config_id", 16, 4, &[(0, u32::MAX)]),
        case("bsp_id", 20, 4, &[(0, u32::MAX)]),
        case("late_reaction", 24, 1, &[(1, 2)]),
        case("late_m", 25, 1, &[(1, 255)]),
        case("accident_limit", 26, 1, &[(1, 255)]),
        case("speed", 36, 4, &[(10, 10), (100, 100), (1000, 1000)]),
        case("user_id", 44, 2, &[(0, 0xFFFF)]),
        case("ip_ttl", 46, 1, &[(1, 255)]),
        case("ip_tos", 47, 1, &[(0, 255)]),
    ] {
        c.check();
    }
}

#[test]
fn mac_const_has_its_group_and_local_bits() {
    // Bits 24 and 25 of the u32 are bits 0 and 1 of its first byte.
    for first in 0..=255_u8 {
        let got = after(|b| b[40..44].copy_from_slice(&[first, 0xA5, 0, 1]));
        if first & 3 == 3 {
            assert_eq!(got, [], "{first:#04x}");
        } else {
            let value = u32::from_be_bytes([first, 0xA5, 0, 1]);
            assert_eq!(got, [field(header_at(40), "mac_const", value)]);
        }
    }
}

/// `tx_100`'s header before `vls` copies of its first VL record, `ports` of its first port record
/// and `entries` of its RX entry (which names no VL).
fn counted(vls: usize, ports: usize, entries: usize) -> Vec<u8> {
    let mut b = TX100[..64].to_vec();
    b.extend(TX100[VL..VL + 16].repeat(vls));
    b.extend(TX100[PORT..PORT + 56].repeat(ports));
    b.extend(TX100[ENTRY + 8..ENTRY + 16].repeat(entries));
    let count16 = |n: usize| u16::try_from(n).unwrap().to_be_bytes();
    let count32 = |n: usize| u32::try_from(n).unwrap().to_be_bytes();
    let total = b.len();
    b[8..12].copy_from_slice(&count32(total));
    b[48..50].copy_from_slice(&count16(vls));
    b[50..52].copy_from_slice(&count16(ports));
    b[52..56].copy_from_slice(&count32(entries));
    b[60..64].copy_from_slice(&count32(64 + 16 * vls));
    sealed(b)
}

/// The form diagnostics of [`counted`].
fn of_counts(vls: usize, ports: usize, entries: usize) -> Vec<TableDiagnostic> {
    decode(&counted(vls, ports, entries)).unwrap().diagnostics
}

#[test]
fn record_counts_hold_their_values() {
    for (vls, ports, entries) in [(1, 0, 1), (65_534, 1, 1), (1, 65_535, 1), (1, 1, 65_535)] {
        assert_eq!(
            of_counts(vls, ports, entries),
            [],
            "{vls} {ports} {entries}"
        );
    }
    for vls in [0, 65_535] {
        let want = field(header_at(48), "vl_count", u32::try_from(vls).unwrap());
        assert_eq!(of_counts(vls, 0, 1), [want]);
    }
    for entries in [0, 65_536] {
        let want = field(
            header_at(52),
            "sched_count",
            u32::try_from(entries).unwrap(),
        );
        assert_eq!(of_counts(1, 1, entries), [want]);
    }
}

#[test]
fn each_reserved_byte_is_0() {
    let records: [(TablePlace, usize, &[usize]); 7] = [
        (header_at(0), 0, &[27, 28, 29, 30, 31, 32, 33, 34, 35]),
        (TablePlace::Vl(0), VL, &[14, 15]),
        (TablePlace::Vl(2), VL + 32, &[14, 15]),
        (TablePlace::Port(0), PORT, &[19, 20, 21, 22, 23]),
        (TablePlace::Port(2), PORT + 112, &[19, 20, 21, 22, 23]),
        (TablePlace::Entry(0), ENTRY, &[7]),
        (TablePlace::Entry(183), ENTRY + 183 * 8, &[7]),
    ];
    for (place, start, offsets) in records {
        let want = |offset| TableDiagnostic {
            place: match place {
                TablePlace::Header { .. } => header_at(offset),
                other => other,
            },
            kind: TableDiagnosticKind::Reserved { offset },
        };
        for &offset in offsets {
            for v in [1, 0x80] {
                assert_eq!(after(|b| b[start + offset] = v), [want(offset)]);
            }
        }
        // Of several the first is named.
        let got = after(|b| offsets.iter().for_each(|o| b[start + o] = 0xFF));
        assert_eq!(got, [want(offsets[0])]);
    }
}

/// Makes the first VL record a receive VL of one reassembly slot, with integrity check and
/// redundancy management of a `SkewMax` of 1 ms.
fn receive_vl(b: &mut [u8]) {
    b[VL + 4..VL + 7].copy_from_slice(&[0, 1, 2]);
    b[VL + 9..VL + 14].copy_from_slice(&[0, 0, 1, 1, 1]);
}

/// Makes the first VL record [`receive_vl`] without redundancy management.
fn receive_vl_unmanaged(b: &mut [u8]) {
    receive_vl(b);
    b[VL + 5] = 0;
    b[VL + 13] = 2;
}

#[test]
fn vl_fields_hold_their_values() {
    const BAGS: &[(u32, u32)] = &[
        (1, 2),
        (4, 4),
        (8, 8),
        (16, 16),
        (32, 32),
        (64, 64),
        (128, 128),
    ];
    let case = |setup, name, offset, len, allowed| Case {
        setup,
        place: TablePlace::Vl(0),
        name,
        at: (VL + offset, len),
        allowed,
    };
    for setup in [as_is as Setup, receive_vl] {
        case(setup, "vl_id", 0, 2, &[(0, 0xFFFF)]).check();
        case(setup, "lmax", 2, 2, &[(64, 1518)]).check();
        case(setup, "bag_ms", 7, 1, BAGS).check();
        case(setup, "networks", 8, 1, &[(1, 3)]).check();
    }
    case(as_is, "sub_vl_count", 9, 1, &[(1, 4)]).check();
    case(as_is, "src_partition", 10, 1, &[(0, 31)]).check();
    case(as_is, "rx_slots", 11, 1, &[(0, 0)]).check();
    case(receive_vl, "sub_vl_count", 9, 1, &[(0, 0)]).check();
    case(receive_vl, "src_partition", 10, 1, &[(0, 0)]).check();
    case(receive_vl, "rx_slots", 11, 1, &[(1, 4)]).check();
    case(as_is, "integrity", 12, 1, ZERO).check();
    case(as_is, "redundancy", 13, 1, ZERO).check();
    case(as_is, "skew_max_ms", 4, 2, ZERO).check();
    for setup in [receive_vl as Setup, receive_vl_unmanaged] {
        case(setup, "integrity", 12, 1, &[(1, 2)]).check();
    }
    case(receive_vl, "skew_max_ms", 4, 2, FROM_1).check();
    case(receive_vl_unmanaged, "skew_max_ms", 4, 2, ZERO).check();
}

#[test]
fn the_skew_max_of_a_receive_vl_is_that_of_its_redundancy_management() {
    let place = TablePlace::Vl(0);
    for redundancy in 0..=255_u8 {
        for skew_max in [0, 1, 65_535_u16] {
            let got = after(|b| {
                receive_vl(b);
                b[VL + 13] = redundancy;
                b[VL + 4..VL + 6].copy_from_slice(&skew_max.to_be_bytes());
            });
            let of_redundancy = field(place, "redundancy", redundancy.into());
            let of_skew_max = field(place, "skew_max_ms", skew_max.into());
            let want = match (redundancy, skew_max) {
                (1, 0) | (2, 1 | 65_535) => vec![of_skew_max],
                (1 | 2, _) => vec![],
                (_, 0) => vec![of_redundancy],
                _ => vec![of_redundancy, of_skew_max],
            };
            assert_eq!(got, want, "redundancy {redundancy}, skew_max {skew_max}");
        }
    }
}

#[test]
fn the_receive_settings_are_not_judged_without_a_known_direction() {
    let got = after(|b| {
        b[VL + 4..VL + 7].copy_from_slice(&[0xFF, 0xFF, 3]);
        b[VL + 12..VL + 14].fill(0xFF);
        b[PORT + 13..PORT + 15].copy_from_slice(&[3, 0xFF]);
    });
    let of_dir = |place| field(place, "dir", 3);
    assert_eq!(got, [TablePlace::Vl(0), TablePlace::Port(0)].map(of_dir));
}

/// Asserts that byte `at` of `tx_100` with any value but those from 1 to `most` is one diagnostic
/// of field `name` at `place`.
fn only_kinds(place: TablePlace, name: &'static str, at: usize, most: u8) {
    for v in (0..=255_u8).filter(|v| !(1..=most).contains(v)) {
        let got = after(|b| b[at] = v);
        assert_eq!(got, [field(place, name, v.into())], "{name} {v}");
    }
}

#[test]
fn direction_and_mode_are_known_kinds() {
    // The kinds allowed: `receive_vl` and the setups of the ports.
    only_kinds(TablePlace::Vl(0), "dir", VL + 6, 2);
    only_kinds(TablePlace::Port(0), "mode", PORT + 12, 3);
    only_kinds(TablePlace::Port(0), "dir", PORT + 13, 2);
}

/// Makes the first port record a transmit queuing port.
fn tx_queuing(b: &mut [u8]) {
    b[PORT + 12] = 2;
    b[PORT + 3] = 1;
}

/// Makes the first port record a transmit SAP port: no destination.
fn tx_sap(b: &mut [u8]) {
    b[PORT + 12] = 3;
    b[PORT + 3] = 1;
    b[PORT + 8..PORT + 10].fill(0);
    b[PORT + 17] = 0;
}

/// Makes the first port record a transmit sampling port to a unicast destination.
fn tx_unicast(b: &mut [u8]) {
    b[PORT + 10..PORT + 12].copy_from_slice(&[1, 2]);
    b[PORT + 17..PORT + 19].copy_from_slice(&[2, 5]);
}

/// Makes the port record `b` changes a receive port of partition 0.
fn rx(b: &mut [u8]) {
    b[PORT + 6..PORT + 8].fill(0);
    b[PORT + 13] = 2;
    b[PORT + 15] = 0;
}

/// Makes the first port record a receive sampling port.
fn rx_sampling(b: &mut [u8]) {
    rx(b);
}

/// Makes the first port record a receive queuing port.
fn rx_queuing(b: &mut [u8]) {
    tx_queuing(b);
    rx(b);
}

/// Makes the first port record a receive SAP port.
fn rx_sap(b: &mut [u8]) {
    rx_queuing(b);
    b[PORT + 12] = 3;
}

/// Makes the first port record a receive sampling port of partition 5 with a unicast destination.
fn rx_unicast(b: &mut [u8]) {
    tx_unicast(b);
    rx(b);
    b[PORT + 15] = 5;
}

/// The setups of a sampling, a queuing and a SAP port in each direction.
const TX_PORTS: [Setup; 3] = [as_is, tx_queuing, tx_sap];
const RX_PORTS: [Setup; 3] = [rx_sampling, rx_queuing, rx_sap];

/// The case of the port field `name` at `offset` of `len` bytes on the port `setup` makes.
fn port_case(
    setup: Setup,
    name: &'static str,
    (offset, len): (usize, usize),
    allowed: &'static [(u32, u32)],
) -> Case {
    Case {
        setup,
        place: TablePlace::Port(0),
        name,
        at: (PORT + offset, len),
        allowed,
    }
}

const ANY16: &[(u32, u32)] = &[(0, 0xFFFF)];
const FROM_1: &[(u32, u32)] = &[(1, 0xFFFF)];
const ZERO: &[(u32, u32)] = &[(0, 0)];

#[test]
fn port_size_and_depth_hold_the_values_of_their_mode() {
    for [sampling, queuing, sap] in [TX_PORTS, RX_PORTS] {
        port_case(sampling, "max_msg", (0, 2), FROM_1).check();
        port_case(sampling, "queue_depth", (2, 2), ZERO).check();
        for setup in [queuing, sap] {
            port_case(setup, "max_msg", (0, 2), &[(1, 8192)]).check();
            port_case(setup, "queue_depth", (2, 2), FROM_1).check();
        }
    }
}

#[test]
fn port_udp_ports_and_partition_hold_the_values_of_their_direction() {
    for setup in TX_PORTS {
        port_case(setup, "src_udp", (6, 2), FROM_1).check();
        // sub_vl of a transmit port is judged against its VL.
        port_case(setup, "sub_vl", (16, 1), &[(0, 255)]).check();
    }
    for setup in RX_PORTS {
        port_case(setup, "src_udp", (6, 2), ZERO).check();
        port_case(setup, "sub_vl", (16, 1), ZERO).check();
    }
    for setup in TX_PORTS.into_iter().chain(RX_PORTS) {
        port_case(setup, "partition", (15, 1), &[(0, 31)]).check();
    }
    for setup in [as_is, tx_queuing, rx_sampling, rx_queuing, rx_sap] {
        port_case(setup, "dst_udp", (8, 2), FROM_1).check();
    }
    port_case(tx_sap, "dst_udp", (8, 2), ZERO).check();
}

/// Makes the first port record a receive port of a VL with redundancy management.
fn rx_managed(b: &mut [u8]) {
    receive_vl(b);
    rx(b);
}

/// Makes the first port record a receive port of a VL without redundancy management.
fn rx_unmanaged(b: &mut [u8]) {
    receive_vl_unmanaged(b);
    rx(b);
}

#[test]
fn port_receive_network_holds_the_values_of_its_direction() {
    for setup in TX_PORTS {
        port_case(setup, "rx_network", (14, 1), ZERO).check();
    }
    // Its VL allows only some of them, which is not judged in the record.
    for setup in RX_PORTS.into_iter().chain([rx_managed, rx_unmanaged]) {
        port_case(setup, "rx_network", (14, 1), &[(0, 2)]).check();
    }
}

#[test]
fn port_destination_holds_the_values_of_its_kind() {
    // Kinds 1 and 2, the user id and partition 0 being allowed for both.
    for setup in [as_is, tx_queuing, rx_sampling, rx_queuing, rx_sap] {
        port_case(setup, "dst_kind", (17, 1), &[(1, 2)]).check();
        port_case(setup, "dst_user_id", (10, 2), ZERO).check();
        port_case(setup, "dst_partition", (18, 1), ZERO).check();
    }
    port_case(tx_sap, "dst_kind", (17, 1), ZERO).check();
    port_case(tx_sap, "dst_user_id", (10, 2), ZERO).check();
    port_case(tx_sap, "dst_partition", (18, 1), ZERO).check();
    port_case(tx_unicast, "dst_user_id", (10, 2), ANY16).check();
    port_case(tx_unicast, "dst_partition", (18, 1), &[(0, 31)]).check();
    port_case(rx_unicast, "dst_user_id", (10, 2), ANY16).check();
    port_case(rx_unicast, "dst_partition", (18, 1), &[(5, 5)]).check();
}

#[test]
fn port_name_is_1_to_31_printable_bytes_then_zeros() {
    let named = |name: &[u8]| {
        after(|b| {
            b[PORT + 24..PORT + 56].fill(0);
            b[PORT + 24..][..name.len()].copy_from_slice(name);
        })
    };
    let refused = [TableDiagnostic {
        place: TablePlace::Port(0),
        kind: TableDiagnosticKind::PortName,
    }];
    assert_eq!(named(b"x"), []);
    assert_eq!(named(&[b'x'; 31]), []);
    for name in [&b""[..], &[b'x'; 32], b"a\0b", b"\0a"] {
        assert_eq!(named(name), refused, "{name:?}");
    }
    // Each byte value inside a name and as its last byte.
    for c in 1..=255_u8 {
        let printable = (0x21..=0x7E).contains(&c);
        for name in [[b'a', c, b'b'], [b'a', b'b', c]] {
            let got = named(&name);
            assert_eq!(got.is_empty(), printable, "{c:#04x}: {got:?}");
            assert!(printable || got == refused, "{c:#04x}: {got:?}");
        }
    }
    // A byte after the zeros, at the end of the field.
    assert_eq!(after(|b| b[PORT + 55] = b'x'), refused);
}

#[test]
fn a_port_names_a_vl_record() {
    // tx_100 has 3 VL records.
    for vl in [0, 2, 3, 0xFFFF_u16] {
        let got = after(|b| b[PORT + 4..PORT + 6].copy_from_slice(&vl.to_be_bytes()));
        if vl < 3 {
            assert_eq!(got, [], "{vl}");
        } else {
            let want = TableDiagnostic {
                place: TablePlace::Port(0),
                kind: TableDiagnosticKind::PortVl(vl),
            };
            assert_eq!(got, [want], "{vl}");
        }
    }
}

#[test]
fn an_entry_names_a_vl_record_with_tx_and_none_without_it() {
    let refused = |entry, kind| {
        let place = TablePlace::Entry(entry);
        vec![TableDiagnostic { place, kind }]
    };
    let (tx, rx_only) = (ENTRY, ENTRY + 8);
    for vl in [0, 2, 3, 0xFFFE, 0xFFFF_u16] {
        let with = |at: usize, actions: u8| {
            after(|b| {
                b[at + 4..at + 6].copy_from_slice(&vl.to_be_bytes());
                b[at + 6] = actions;
            })
        };
        for actions in [1, 3] {
            let want = if vl < 3 {
                vec![]
            } else {
                refused(0, TableDiagnosticKind::EntryVl(vl))
            };
            assert_eq!(with(tx, actions), want, "TX {actions} {vl}");
        }
        let want = match vl {
            0xFFFF => vec![],
            0..=2 => {
                let value = u32::from(vl);
                refused(
                    1,
                    TableDiagnosticKind::Field {
                        name: "vl_index",
                        value,
                    },
                )
            }
            _ => refused(1, TableDiagnosticKind::EntryVl(vl)),
        };
        assert_eq!(with(rx_only, 2), want, "RX {vl}");
    }
}

#[test]
fn entry_actions_are_tx_rx_or_both() {
    for actions in 0..=255_u8 {
        // An entry with a VL where the TX bit is set, without one where it is not.
        let index = u8::from(actions & 1 == 0);
        let at = ENTRY + 8 * usize::from(index) + 6;
        let got = after(|b| b[at] = actions);
        if (1..=3).contains(&actions) {
            assert_eq!(got, [], "{actions}");
        } else {
            let want = field(TablePlace::Entry(index.into()), "actions", actions.into());
            assert_eq!(got, [want], "{actions}");
        }
    }
}

#[test]
fn an_entry_time_is_below_the_period() {
    for time in [127_999, 128_000, u32::MAX] {
        // The last entry, so that the order of the times holds.
        let at = ENTRY + 183 * 8;
        let got = after(|b| b[at..at + 4].copy_from_slice(&time.to_be_bytes()));
        if time < 128_000 {
            assert_eq!(got, []);
        } else {
            let want = TableDiagnostic {
                place: TablePlace::Entry(183),
                kind: TableDiagnosticKind::EntryTime(time),
            };
            assert_eq!(got, [want]);
        }
    }
}

#[test]
fn diagnostics_come_record_by_record() {
    let got = after(|b| {
        b[24] = 0;
        b[VL + 8] = 0;
        b[VL + 16 + 4..VL + 16 + 6].fill(1);
        b[VL + 16 + 12] = 1;
        b[PORT + 56 + 19] = 1;
        b[PORT + 15] = 32;
        b[ENTRY + 7] = 1;
    });
    let reserved = |place, offset| TableDiagnostic {
        place,
        kind: TableDiagnosticKind::Reserved { offset },
    };
    let want = [
        field(header_at(24), "late_reaction", 0),
        field(TablePlace::Vl(0), "networks", 0),
        field(TablePlace::Vl(1), "integrity", 1),
        field(TablePlace::Vl(1), "skew_max_ms", 0x0101),
        field(TablePlace::Port(0), "partition", 32),
        reserved(TablePlace::Port(1), 19),
        reserved(TablePlace::Entry(0), 7),
    ];
    assert_eq!(got, want);
}
