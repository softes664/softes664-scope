// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The `tx_100` table field by field, each diagnostic and the fatal errors.
//!
//! Edits name their bytes by literal offsets (HLR-CFG-004 to 008, 029 to 031, 038, 041 to 043), not
//! by the module's constants, so a wrong constant fails here.

use super::*;
use crate::crc::crc32;
use crate::test_util::renew_crc;

const TX100: &[u8] = include_bytes!("../../../../tests/data/tx_100.table.bin");
const TX100_TXT: &str = include_str!("../../../../tests/data/tx_100.table.txt");

/// Offset of `tx_100`'s port records (its `port_off`).
const PORTS: usize = 0x70;
/// Offset of `tx_100`'s schedule entries (`port_off` + 3 port records).
const ENTRIES: usize = 0x118;

fn tx100() -> Table {
    let d = decode(TX100).unwrap();
    assert_eq!(d.diagnostics, []);
    d.table
}

/// `tx_100`'s bytes after `edit`, with the CRC written again ([`renew_crc`]).
fn edited(edit: impl FnOnce(&mut Vec<u8>)) -> Vec<u8> {
    let mut b = TX100.to_vec();
    edit(&mut b);
    renew_crc(&mut b);
    b
}

/// The diagnostics of `b`, which must decode.
fn diagnostics(b: &[u8]) -> Vec<TableDiagnostic> {
    decode(b).unwrap().diagnostics
}

fn diag(place: TablePlace, kind: TableDiagnosticKind) -> TableDiagnostic {
    TableDiagnostic { place, kind }
}

/// Byte `at` of port record `i` of `tx_100`.
fn port_at(i: usize, at: usize) -> usize {
    PORTS + 56 * i + at
}

/// Byte `at` of schedule entry `i` of `tx_100`.
fn entry_at(i: usize, at: usize) -> usize {
    ENTRIES + 8 * i + at
}

/// The lines of section `title` of `tx_100.table.txt`, split at whitespace, without the column
/// head.
fn txt_section(title: &str) -> Vec<Vec<&'static str>> {
    let mut lines = TX100_TXT.lines().skip_while(|l| !l.starts_with(title));
    lines.nth(1);
    lines
        .take_while(|l| !l.trim().is_empty())
        .map(|l| l.split_whitespace().collect())
        .collect()
}

#[test]
fn offsets_are_those_of_hlr_cfg() {
    let header = [
        (H_MAGIC, 0),
        (H_VERSION, 4),
        (H_HEADER_SIZE, 6),
        (H_TOTAL_SIZE, 8),
        (H_CRC, 12),
        (H_CONFIG_ID, 16),
        (H_BSP_ID, 20),
        (H_LATE_REACTION, 24),
        (H_LATE_M, 25),
        (H_ACCIDENT_LIMIT, 26),
        (H_SPEED, 36),
        (H_MAC_CONST, 40),
        (H_USER_ID, 44),
        (H_TTL, 46),
        (H_TOS, 47),
        (H_VL_COUNT, 48),
        (H_PORT_COUNT, 50),
        (H_SCHED_COUNT, 52),
        (H_VL_OFF, 56),
        (H_PORT_OFF, 60),
    ];
    let vl = [
        (V_ID, 0),
        (V_LMAX, 2),
        (V_SKEW_MAX, 4),
        (V_DIR, 6),
        (V_BAG, 7),
        (V_NETWORKS, 8),
        (V_SUB_VL_COUNT, 9),
        (V_SRC_PARTITION, 10),
        (V_RX_SLOTS, 11),
        (V_INTEGRITY, 12),
        (V_REDUNDANCY, 13),
    ];
    let port = [
        (P_MAX_MSG, 0),
        (P_DEPTH, 2),
        (P_VL, 4),
        (P_SRC_UDP, 6),
        (P_DST_UDP, 8),
        (P_DST_USER_ID, 10),
        (P_MODE, 12),
        (P_DIR, 13),
        (P_RX_NETWORK, 14),
        (P_PARTITION, 15),
        (P_SUB_VL, 16),
        (P_DST_KIND, 17),
        (P_DST_PARTITION, 18),
        (P_NAME, 24),
    ];
    let entry = [(E_TIME, 0), (E_VL, 4), (E_ACTION, 6)];
    for (got, want) in header.into_iter().chain(vl).chain(port).chain(entry) {
        assert_eq!(got, want);
    }
    let sizes = [HEADER_LEN, VL_LEN, PORT_LEN, ENTRY_LEN, NAME_LEN, CRC_START];
    assert_eq!(sizes, [64, 16, 56, 8, 32, 16]);
    assert_eq!((MAGIC, VERSION, NO_VL), (0x4553_4354, 6, 0xFFFF));
    assert_eq!((PERIOD_US, PERIOD_MS), (128_000, 128));
}

#[test]
fn tx100_header() {
    let t = tx100();
    // xxd: 4553 4354 0006 0040 0000 06d8 fbea 4620 | 2026 1210 0000 0001 0103 0300
    assert_eq!((t.header_size, t.total_size), (64, 1752));
    assert_eq!(t.total_size as usize, TX100.len());
    assert_eq!(t.crc32, 0xFBEA_4620);
    assert_eq!((t.config_id, t.bsp_id), (0x2026_1210, 1));
    assert_eq!((t.late_reaction, t.late_m, t.accident_limit), (1, 3, 3));
    // 0000 0064 0300 0000 0102 0100 | 0003 0003 0000 00b8 0000 0040 0000 0070
    assert_eq!(t.speed_mbps, 100);
    assert_eq!(t.mac_const, [0x03, 0, 0, 0]);
    assert_eq!(t.user_id, 258);
    assert_eq!((t.ttl, t.tos), (1, 0));
    assert_eq!((t.vls.len(), t.ports.len(), t.entries.len()), (3, 3, 184));
    assert_eq!((t.vl_off, t.port_off), (64, 112));
    // the header line of the text
    let head = TX100_TXT.lines().next().unwrap();
    assert!(head.starts_with("format version 6, total_size 1752 bytes, crc32 0xfbea4620"));
}

#[test]
fn tx100_vls_as_table_txt() {
    let t = tx100();
    let txt = txt_section("VLs:");
    assert_eq!(txt.len(), 3);
    for (v, line) in t.vls.iter().zip(&txt) {
        // idx vl_id dir lmax bag_ms networks
        assert_eq!(format!("0x{:04x}", v.vl_id), line[1]);
        assert_eq!(line[2], "TX");
        assert_eq!(v.dir, DIR_TX);
        assert_eq!(v.lmax.to_string(), line[3]);
        assert_eq!(v.bag_ms.to_string(), line[4]);
        assert_eq!(format!("0x{:02x}", v.networks), line[5]);
        // xxd: bytes 9 to 11 of each record are 01 01 00
        assert_eq!((v.sub_vl_count, v.src_partition, v.rx_slots), (1, 1, 0));
    }
    assert_eq!(t.vls[2].bag_ns(), 4_000_000);
    assert!(!t.vls[0].on_both());
    assert_eq!(t.vl_by_id(0x0012), Some(&t.vls[1]));
    assert_eq!(t.vl_by_id(0x0014), None);
}

#[test]
fn tx100_ports_as_table_txt() {
    let t = tx100();
    let txt = txt_section("Ports:");
    assert_eq!(txt.len(), 3);
    for (p, line) in t.ports.iter().zip(&txt) {
        // idx vl src_udp dst_udp max_msg depth mode partition name
        let got = [p.vl, p.src_udp, p.dst_udp, p.max_msg, p.depth].map(|v| v.to_string());
        assert_eq!(got, line[1..6]);
        let mode = match p.mode {
            1 => "sampling",
            2 => "queuing",
            _ => "other",
        };
        assert_eq!(mode, line[6]);
        assert_eq!(p.partition.to_string(), line[7]);
        let name = &p.name[..line[8].len()];
        assert_eq!(name, line[8].as_bytes());
        assert!(p.name[line[8].len()..].iter().all(|&c| c == 0));
        assert_eq!(p.dir, DIR_TX);
        // xxd: bytes 10 and 11 are 0, bytes 16 to 18 are 00 01 00
        assert_eq!(p.dst_user_id, 0);
        assert_eq!(
            (p.sub_vl, p.dst_kind, p.dst_partition),
            (0, DST_MULTICAST, 0)
        );
    }
}

#[test]
fn tx100_entries_as_table_txt() {
    let t = tx100();
    let txt = txt_section("Schedule entries");
    assert_eq!(txt.len(), 184);
    for (e, line) in t.entries.iter().zip(&txt) {
        // idx time_us vl [(id)] action
        assert_eq!(e.time_us.to_string(), line[1]);
        let action = line.last().unwrap();
        assert_eq!(e.is_tx(), *action == "TX", "{line:?}");
        if e.is_tx() {
            assert_eq!((e.vl.to_string(), e.action), (line[2].to_string(), ACT_TX));
            let id = t.entry_vl(e).unwrap().vl_id;
            assert_eq!(format!("(0x{id:04x})"), line[3]);
        } else {
            // xxd: an RX entry is ffff 02 00
            assert_eq!((e.vl, e.action, line[2]), (NO_VL, 2, "-"));
        }
    }
    let tx_of = |id: u16| {
        t.tx_entries()
            .filter(|(_, e)| t.entry_vl(e).unwrap().vl_id == id)
            .count()
    };
    assert_eq!((tx_of(0x0013), tx_of(0x0011), tx_of(0x0012)), (32, 16, 8));
}

#[test]
fn port_destination_fields() {
    // a unicast destination in port 1, each field with a value of its own
    let b = edited(|b| {
        b[port_at(1, 10)..port_at(1, 12)].copy_from_slice(&[0x12, 0x34]);
        b[port_at(1, 17)..port_at(1, 19)].copy_from_slice(&[DST_UNICAST, 5]);
    });
    let d = decode(&b).unwrap();
    assert_eq!(d.diagnostics, []);
    let mut want = tx100();
    want.ports[1].dst_user_id = 0x1234;
    want.ports[1].dst_kind = DST_UNICAST;
    want.ports[1].dst_partition = 5;
    want.crc32 = d.table.crc32;
    assert_eq!(d.table, want);
}

#[test]
fn port_destination_address() {
    let port = |mode, dst_kind| PortDef {
        mode,
        dst_kind,
        dst_user_id: 0x0102,
        dst_partition: 5,
        ..tx100().ports[0]
    };
    assert_eq!(
        port(1, DST_MULTICAST).dst_ip(0x1234),
        Some([224, 224, 0x12, 0x34])
    );
    assert_eq!(port(2, DST_UNICAST).dst_ip(0x1234), Some([10, 1, 2, 5]));
    for kind in [0, 3] {
        assert_eq!(port(1, kind).dst_ip(0x1234), None, "unknown kind {kind}");
    }
    for kind in [0, DST_MULTICAST, DST_UNICAST] {
        let sap = port(MODE_SAP, kind);
        assert!(sap.is_sap());
        assert_eq!(sap.dst_ip(0x1234), None, "SAP port, kind {kind}");
    }
    assert!(tx100().ports.iter().all(|p| !p.is_sap()));
}

#[test]
fn reserved_bytes_change_no_field_of_the_table() {
    let b = edited(|b| {
        b[27..36].fill(0xEE);
        b[64 + 14..64 + 16].fill(0xEE);
        b[port_at(0, 19)..port_at(0, 24)].fill(0xEE);
        b[entry_at(5, 7)] = 0xEE;
    });
    let table = decode(&b).unwrap().table;
    let crc32 = table.crc32;
    assert_eq!(table, Table { crc32, ..tx100() });
}

#[test]
fn tx_entries_leave_out_an_entry_without_a_vl() {
    let mut t = tx100();
    t.entries[0].vl = 9;
    assert!(t.tx_entries().all(|(i, _)| i != 0));
    assert_eq!(t.tx_entries().count(), 55);
}

#[test]
fn header_size_not_64() {
    let b = edited(|b| b[6..8].copy_from_slice(&63u16.to_be_bytes()));
    let want = diag(
        TablePlace::Header { offset: 6 },
        TableDiagnosticKind::HeaderSize(63),
    );
    assert_eq!(diagnostics(&b), [want]);
}

#[test]
fn total_size_one_off() {
    let b = edited(|b| b[8..12].copy_from_slice(&1751u32.to_be_bytes()));
    let kind = TableDiagnosticKind::TotalSize {
        field: 1751,
        layout: 1752,
        actual: 1752,
    };
    assert_eq!(
        diagnostics(&b),
        [diag(TablePlace::Header { offset: 8 }, kind)]
    );
}

#[test]
fn total_size_of_the_layout_but_not_the_length() {
    let b = edited(|b| b.extend_from_slice(&[0; 4]));
    let kind = TableDiagnosticKind::TotalSize {
        field: 1752,
        layout: 1752,
        actual: 1756,
    };
    assert_eq!(
        diagnostics(&b),
        [diag(TablePlace::Header { offset: 8 }, kind)]
    );
}

#[test]
fn total_size_of_the_length_but_not_the_layout() {
    let b = edited(|b| {
        b.extend_from_slice(&[0; 8]);
        b[8..12].copy_from_slice(&1760u32.to_be_bytes());
    });
    let kind = TableDiagnosticKind::TotalSize {
        field: 1760,
        layout: 1752,
        actual: 1760,
    };
    assert_eq!(
        diagnostics(&b),
        [diag(TablePlace::Header { offset: 8 }, kind)]
    );
}

#[test]
fn shorter_than_total_size_has_its_crc_over_the_bytes_present() {
    let b = edited(|b| b[8..12].copy_from_slice(&1800u32.to_be_bytes()));
    assert_eq!(
        u32::from_be_bytes(b[12..16].try_into().unwrap()),
        crc32(&TX100[16..])
    );
    let kind = TableDiagnosticKind::TotalSize {
        field: 1800,
        layout: 1752,
        actual: 1752,
    };
    assert_eq!(
        diagnostics(&b),
        [diag(TablePlace::Header { offset: 8 }, kind)]
    );
}

#[test]
fn crc_one_bit_off() {
    let mut b = TX100.to_vec();
    b[15] ^= 1;
    let kind = TableDiagnosticKind::Crc {
        field: 0xFBEA_4621,
        computed: 0xFBEA_4620,
    };
    assert_eq!(
        diagnostics(&b),
        [diag(TablePlace::Header { offset: 12 }, kind)]
    );
    // a changed byte past the header without a new CRC: another vl_id
    let mut b = TX100.to_vec();
    b[64] = 1;
    let got = diagnostics(&b);
    assert_eq!(got.len(), 1);
    assert!(matches!(
        got[0].kind,
        TableDiagnosticKind::Crc {
            field: 0xFBEA_4620,
            ..
        }
    ));
}

#[test]
fn vl_off_not_64() {
    // the VL records read at 80: they still lie inside the table
    let b = edited(|b| b[56..60].copy_from_slice(&80u32.to_be_bytes()));
    let d = decode(&b).unwrap();
    let kind = TableDiagnosticKind::Layout {
        vl_off: 80,
        port_off: 112,
    };
    // it comes before those of the records read there
    let want = diag(TablePlace::Header { offset: 56 }, kind);
    assert_eq!(d.diagnostics.first(), Some(&want));
    assert_eq!(d.table.vl_off, 80);
    assert_eq!(d.table.vls[0].vl_id, 0x0012);
}

#[test]
fn port_off_not_after_the_vl_records() {
    // the port records read 16 bytes early: they and the entries still lie inside the table
    let b = edited(|b| b[60..64].copy_from_slice(&96u32.to_be_bytes()));
    let d = decode(&b).unwrap();
    let kind = TableDiagnosticKind::Layout {
        vl_off: 64,
        port_off: 96,
    };
    let header: Vec<_> = d
        .diagnostics
        .iter()
        .filter(|g| matches!(g.place, TablePlace::Header { .. }))
        .collect();
    assert_eq!(header, [&diag(TablePlace::Header { offset: 56 }, kind)]);
    assert_eq!(d.table.port_off, 96);
    // 16 bytes late: the entries run past the end
    let b = edited(|b| b[60..64].copy_from_slice(&128u32.to_be_bytes()));
    assert_eq!(decode(&b), Err(TableError::Short));
}

#[test]
fn table_crc_is_over_the_bytes_present() {
    assert_eq!(table_crc(TX100), 0xFBEA_4620);
    // a total size past the end counts the bytes present; one that cannot be read, all of them
    let mut b = TX100.to_vec();
    b[8..12].copy_from_slice(&u32::MAX.to_be_bytes());
    assert_eq!(table_crc(&b), crc32(&b[16..]));
    assert_eq!(table_crc(&TX100[..10]), crc32(&[]));
    assert_eq!(table_crc(&TX100[..20]), crc32(&TX100[16..20]));
}

#[test]
fn port_vl_index_at_the_count() {
    let b = edited(|b| b[port_at(2, 4)..port_at(2, 6)].copy_from_slice(&3u16.to_be_bytes()));
    let want = diag(TablePlace::Port(2), TableDiagnosticKind::PortVl(3));
    assert_eq!(diagnostics(&b), [want]);
}

#[test]
fn entry_vl_names_no_record() {
    let set_vl = |i: usize, vl: u16| {
        edited(move |b| b[entry_at(i, 4)..entry_at(i, 6)].copy_from_slice(&vl.to_be_bytes()))
    };
    // entry 0 is TX, entry 1 RX
    for (i, vl) in [(0, 3), (0, NO_VL), (1, 3)] {
        let want = diag(TablePlace::Entry(i), TableDiagnosticKind::EntryVl(vl));
        assert_eq!(
            diagnostics(&set_vl(i as usize, vl)),
            [want],
            "entry {i} VL {vl}"
        );
    }
    // an RX entry names none
    assert_eq!(diagnostics(&set_vl(1, NO_VL)), []);
}

#[test]
fn entry_time_at_the_period() {
    let set_time = |t: u32| {
        edited(move |b| b[entry_at(1, 0)..entry_at(1, 4)].copy_from_slice(&t.to_be_bytes()))
    };
    let want = diag(
        TablePlace::Entry(1),
        TableDiagnosticKind::EntryTime(128_000),
    );
    assert_eq!(diagnostics(&set_time(128_000)), [want]);
    let d = decode(&set_time(127_999)).unwrap();
    assert_eq!(d.diagnostics, []);
    assert_eq!(d.table.entries[1].time_us, 127_999);
}

#[test]
fn not_a_table() {
    assert_eq!(decode(&[]), Err(TableError::NotTable));
    assert_eq!(decode(&TX100[..63]), Err(TableError::NotTable));
    let mut b = TX100.to_vec();
    b[0] = b'X';
    assert_eq!(decode(&b), Err(TableError::NotTable));
    assert_eq!(
        TableError::NotTable.to_string(),
        "not a configuration table"
    );
}

#[test]
fn version_6_alone_is_judged_and_version_5_read_too() {
    let of = |v| edited(|b| b[5] = v);
    assert_eq!(of(6), TX100);
    for v in [4, 5, 7] {
        let refused = TableError::Version(v.into());
        assert_eq!(decode(&of(v)), Err(refused));
        assert_eq!(decode_first(&of(v)), Err(refused));
        assert_eq!(header_check(&of(v)), Err(refused));
    }
    for v in [5, 6] {
        assert_eq!(read(&of(v)), Ok(tx100()));
    }
    for v in [4, 7] {
        assert_eq!(read(&of(v)), Err(TableError::Version(v.into())));
    }
    assert_eq!(
        TableError::Version(4).to_string(),
        "table format version 4, expected 6"
    );
}

#[test]
fn a_table_with_many_defects_is_read_as_it_is_decoded() {
    let mut b = TX100.to_vec();
    b[6..12].fill(0xEE);
    b[24..48].fill(0xEE);
    b[PORTS - 16..PORTS].fill(0xEE);
    b[port_at(1, 0)..].fill(0xEE);
    let all = decode(&b).unwrap();
    assert!(all.diagnostics.len() > 184, "{}", all.diagnostics.len());
    assert_eq!(read(&b), Ok(all.table.clone()));
    b[5] = 5;
    assert_eq!(read(&b), Ok(all.table));
}

#[test]
fn the_receive_settings_are_read_as_they_stand() {
    let mut b = edited(|b| {
        b[64 + 16 + 4..64 + 16 + 6].copy_from_slice(&[1, 2]);
        b[64 + 16 + 12..64 + 16 + 14].copy_from_slice(&[3, 4]);
        b[port_at(1, 14)] = 5;
    });
    let mut want = tx100();
    want.vls[1].skew_max_ms = 0x0102;
    (want.vls[1].integrity, want.vls[1].redundancy) = (3, 4);
    want.ports[1].rx_network = 5;
    want.crc32 = table_crc(&b);
    assert_eq!(decode(&b).unwrap().table, want);
    assert_eq!(read(&b).as_ref(), Ok(&want));
    b[5] = 5;
    assert_eq!(read(&b), Ok(want));
}

#[test]
fn records_past_the_end_are_short() {
    assert_eq!(decode(&TX100[..TX100.len() - 1]), Err(TableError::Short));
    assert_eq!(decode(&TX100[..64]), Err(TableError::Short));
    assert_eq!(read(&TX100[..TX100.len() - 1]), Err(TableError::Short));
    assert_eq!(
        TableError::Short.to_string(),
        "table shorter than its counts"
    );
}

#[test]
fn huge_counts_and_offsets_are_short_without_allocation() {
    let cases: [(usize, &[u8]); 5] = [
        (48, &u16::MAX.to_be_bytes()),
        (50, &u16::MAX.to_be_bytes()),
        (52, &u32::MAX.to_be_bytes()),
        (56, &u32::MAX.to_be_bytes()),
        (60, &u32::MAX.to_be_bytes()),
    ];
    for (at, v) in cases {
        let mut b = TX100.to_vec();
        b[at..at + v.len()].copy_from_slice(v);
        assert_eq!(decode(&b), Err(TableError::Short), "field at {at}");
    }
    // a header alone with every count and offset at its largest
    let mut b = TX100[..64].to_vec();
    b[48..64].fill(0xFF);
    assert_eq!(decode(&b), Err(TableError::Short));
}

#[test]
fn diagnostics_come_in_table_order() {
    let b = edited(|b| {
        b[6..8].copy_from_slice(&65u16.to_be_bytes());
        b[port_at(0, 4)..port_at(0, 6)].copy_from_slice(&7u16.to_be_bytes());
        b[entry_at(3, 0)..entry_at(3, 4)].copy_from_slice(&200_000u32.to_be_bytes());
        b[entry_at(3, 4)..entry_at(3, 6)].copy_from_slice(&5u16.to_be_bytes());
    });
    assert_eq!(
        diagnostics(&b),
        [
            diag(
                TablePlace::Header { offset: 6 },
                TableDiagnosticKind::HeaderSize(65)
            ),
            diag(TablePlace::Port(0), TableDiagnosticKind::PortVl(7)),
            diag(TablePlace::Entry(3), TableDiagnosticKind::EntryVl(5)),
            diag(
                TablePlace::Entry(3),
                TableDiagnosticKind::EntryTime(200_000)
            ),
        ]
    );
}

#[test]
fn the_header_check_gives_the_header_diagnostics_also_of_a_cut_table() {
    assert_eq!(header_check(TX100), Ok(Vec::new()));
    let b = edited(|b| b[6..8].copy_from_slice(&60_u16.to_be_bytes()));
    let cut = &b[..b.len() - 8];
    assert_eq!(decode(cut), Err(TableError::Short));
    let head = header_check(cut).unwrap();
    assert_eq!(
        head.first(),
        Some(&diag(
            TablePlace::Header {
                offset: H_HEADER_SIZE
            },
            TableDiagnosticKind::HeaderSize(60)
        ))
    );
    let whole: Vec<TableDiagnostic> = diagnostics(&b)
        .into_iter()
        .filter(|d| matches!(d.place, TablePlace::Header { .. }))
        .collect();
    assert_eq!(header_check(&b), Ok(whole));
    assert_eq!(header_check(&TX100[..63]), Err(TableError::NotTable));
}

#[test]
fn of_a_table_with_many_defects_the_first_alone_is_kept() {
    let many = edited(|b| {
        // Every VL record (Lmax) and every schedule entry (actions).
        for vl in b[64..PORTS].chunks_mut(16) {
            vl[2..4].fill(0);
        }
        for entry in b[ENTRIES..].chunks_mut(8) {
            entry[6] = 0;
        }
    });
    for bytes in [many, TX100.to_vec()] {
        let all = decode(&bytes).unwrap();
        let first = decode_first(&bytes).unwrap();
        assert_eq!(first.table, all.table);
        assert_eq!(
            first.diagnostics,
            all.diagnostics[..all.diagnostics.len().min(1)]
        );
    }
}

#[test]
fn no_record_is_read_of_a_table_its_header_refuses() {
    // One schedule entry more than a table may have, each in its place.
    let too_many_entries = edited(|b| {
        b.resize(entry_at(65_536, 0), 0);
        let total = u32::try_from(b.len()).unwrap();
        b[8..12].copy_from_slice(&total.to_be_bytes());
        b[52..56].copy_from_slice(&65_536_u32.to_be_bytes());
    });
    let ttl_0 = edited(|b| b[46] = 0);
    let bytes_after_the_layout = edited(|b| b.extend_from_slice(&[0; 8]));
    let records_off_the_layout = edited(|b| b[59] = 80);
    for bytes in [
        too_many_entries,
        ttl_0,
        bytes_after_the_layout,
        records_off_the_layout,
    ] {
        let all = decode(&bytes).unwrap();
        assert!(!all.table.vls.is_empty() && !all.table.entries.is_empty());
        let first = decode_first(&bytes).unwrap();
        assert_eq!(first.diagnostics, all.diagnostics[..1]);
        let header_alone = Table {
            vls: Vec::new(),
            ports: Vec::new(),
            entries: Vec::new(),
            ..all.table
        };
        assert_eq!(first.table, header_alone);
    }
}
