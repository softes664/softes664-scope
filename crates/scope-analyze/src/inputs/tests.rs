// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The input errors on the `tx_100` table and a capture of the `tx_100` records with one change
//! each, files of 0 bytes, and their valid neighbours.
//!
//! Edits of the table name their bytes by literal offsets (HLR-CFG-004 to 008), not by the
//! decoder's constants; the captures are built by `agent_capture`.

use scope_decode::table::{TableDiagnostic, TableDiagnosticKind, TablePlace};

use super::*;
use crate::agent_capture::{AgentCapture, Opt, Order, Packet};
use crate::checks::testkit::{self, RECEIVE_VL};
use crate::pcapng::PcapngErrorKind;
use crate::result::codes::Code;

const TX100_TABLE: &[u8] = include_bytes!("../../../../tests/data/tx_100.table.bin");
const TX100_PCAP: &[u8] = include_bytes!("../../../../tests/data/tx_100.pcap");

/// Offset of `tx_100`'s port records (its `port_off`).
const PORTS: usize = 0x70;
/// Offset of `tx_100`'s schedule entries (`port_off` + 3 port records).
const ENTRIES: usize = 0x118;
/// `tx_100`'s `total_size`.
const TOTAL: u32 = 1752;
/// The role of the captures but where a test names another.
const ROLE: Role = Role::Capture;
/// `tx_100`'s CRC-32.
const CRC: u32 = 0xfbea_4620;

/// The `u32` at `at` of `b`, big-endian.
fn get32(b: &[u8], at: usize) -> u32 {
    u32::from_be_bytes(b[at..at + 4].try_into().unwrap())
}

/// Writes `v` at `at` of `b`, big-endian.
fn put32(b: &mut [u8], at: usize, v: u32) {
    b[at..at + 4].copy_from_slice(&v.to_be_bytes());
}

/// Writes `v` at `at` of `b`, big-endian.
fn put16(b: &mut [u8], at: usize, v: u16) {
    b[at..at + 2].copy_from_slice(&v.to_be_bytes());
}

/// `tx_100`'s table after `edit`, with the CRC-32 written again ([`testkit::renew_crc`]).
fn table_edited(edit: impl FnOnce(&mut Vec<u8>)) -> Vec<u8> {
    let mut b = TX100_TABLE.to_vec();
    edit(&mut b);
    testkit::renew_crc(&mut b);
    b
}

/// `tx_100`'s table with a fourth port record, a copy of port `from` named `name`, after the
/// three ports and changed by `edit`; `port_count` (offset 50) and `total_size` count it.
fn table_with_port(from: usize, name: &[u8], edit: impl FnOnce(&mut [u8])) -> Vec<u8> {
    table_edited(|b| {
        let mut port = b[PORTS + 56 * from..PORTS + 56 * (from + 1)].to_vec();
        port[24..56].fill(0);
        port[24..24 + name.len()].copy_from_slice(name);
        edit(&mut port);
        b.splice(ENTRIES..ENTRIES, port);
        put16(b, 50, 4);
        put32(b, 8, TOTAL + 56);
    })
}

/// `tx_100`'s table without its last schedule entry, `total_size` set to the shorter file and
/// `sched_count` (offset 52) unchanged.
fn table_without_last_entry() -> Vec<u8> {
    table_edited(|b| {
        b.truncate(b.len() - 8);
        put32(b, 8, TOTAL - 8);
    })
}

/// The error of `b`, which must be refused as a table.
fn table_error(b: &[u8]) -> InputError {
    let e = table(b).unwrap_err();
    assert!(e.to_string().starts_with("table "), "{e}");
    e
}

fn at(place: TablePlace, kind: TableDiagnosticKind) -> InputError {
    InputError::TableAt(TableDiagnostic { place, kind })
}

/// The error of the rule `kind` broken at `place`.
fn broken(place: TablePlace, kind: RuleKind) -> InputError {
    InputError::TableRule(RuleDiagnostic { place, kind })
}

#[test]
fn tx_100_table_is_taken() {
    let t = table(TX100_TABLE).unwrap();
    assert_eq!(t.vls.len(), 3);
    assert_eq!(t.ports.len(), 3);
    assert_eq!(t.entries.len(), 184);
    assert_eq!(t.crc32, CRC);
}

#[test]
fn a_table_without_its_magic_is_refused() {
    let b = table_edited(|b| put32(b, 0, 0x4553_4355));
    assert_eq!(table_error(&b), InputError::Table(TableError::NotTable));
}

#[test]
fn a_table_of_another_format_version_is_refused() {
    let b = table_edited(|b| put16(b, 4, 4));
    assert_eq!(table_error(&b), InputError::Table(TableError::Version(4)));
}

#[test]
fn a_header_size_other_than_64_is_refused() {
    let b = table_edited(|b| put16(b, 6, 60));
    let want = at(
        TablePlace::Header { offset: 6 },
        TableDiagnosticKind::HeaderSize(60),
    );
    assert_eq!(table_error(&b), want);
}

#[test]
fn a_table_with_bytes_appended_is_refused() {
    let b = table_edited(|b| b.extend_from_slice(&[0; 8]));
    let want = at(
        TablePlace::Header { offset: 8 },
        TableDiagnosticKind::TotalSize {
            field: TOTAL,
            layout: u64::from(TOTAL),
            actual: TOTAL as usize + 8,
        },
    );
    assert_eq!(table_error(&b), want);
}

#[test]
fn a_table_cut_in_its_last_entry_is_refused() {
    let b = table_without_last_entry();
    assert_eq!(b.len(), TOTAL as usize - 8);
    assert_eq!(table_error(&b), InputError::Table(TableError::Short));
}

#[test]
fn a_table_with_another_crc_is_refused() {
    let mut b = TX100_TABLE.to_vec();
    put32(&mut b, 12, CRC + 1);
    let want = at(
        TablePlace::Header { offset: 12 },
        TableDiagnosticKind::Crc {
            field: CRC + 1,
            computed: CRC,
        },
    );
    assert_eq!(table_error(&b), want);
}

#[test]
fn a_port_vl_index_outside_the_vls_is_refused() {
    // tx_100 has 3 VLs: index 3 is the first outside them, 4 one more
    for vl in [3, 4] {
        let b = table_edited(|b| put16(b, PORTS + 56 * 2 + 4, vl));
        let want = at(TablePlace::Port(2), TableDiagnosticKind::PortVl(vl));
        assert_eq!(table_error(&b), want);
    }
}

#[test]
fn an_entry_vl_index_outside_the_vls_is_refused() {
    // entry 72 is the transmit slot of VL 17 at 50000 us
    let b = table_edited(|b| {
        assert_eq!(get32(b, ENTRIES + 8 * 72), 50_000);
        put16(b, ENTRIES + 8 * 72 + 4, 7);
    });
    let want = at(TablePlace::Entry(72), TableDiagnosticKind::EntryVl(7));
    assert_eq!(table_error(&b), want);
}

#[test]
fn a_fourth_transmit_port_repeating_one_is_refused() {
    // a copy of ESR_ONW (port 1, VL index 1) and of ESR_SMP (port 0, VL index 0)
    for from in [0_u16, 1] {
        let b = table_with_port(usize::from(from), b"ESR_ONW2", |_| {});
        let want = broken(
            TablePlace::Port(3),
            RuleKind::DuplicateTxPort { other: from },
        );
        assert_eq!(table_error(&b), want);
    }
}

#[test]
fn a_fourth_port_to_another_udp_destination_is_taken() {
    let b = table_with_port(1, b"ESR_ONW2", |p| {
        p[8..10].copy_from_slice(&2012_u16.to_be_bytes());
    });
    let t = table(&b).unwrap();
    assert_eq!(t.ports.len(), 4);
    assert_eq!(t.ports[3].dst_udp, 2012);
}

/// The layout diagnostic for these offsets.
fn layout(vl_off: u32, port_off: u32) -> InputError {
    at(
        TablePlace::Header { offset: 56 },
        TableDiagnosticKind::Layout { vl_off, port_off },
    )
}

#[test]
fn record_offsets_off_the_layout_are_refused() {
    // vl_off (offset 56) and port_off (offset 60): past the end of the file, 8 bytes on, and 0
    for (vl_off, port_off) in [(0x1_0000, 0x70), (64, 0x78), (64, 0x1_0000), (0, 0x70)] {
        let b = table_edited(|b| {
            put32(b, 56, vl_off);
            put32(b, 60, port_off);
        });
        assert_eq!(
            table_error(&b),
            layout(vl_off, port_off),
            "{vl_off} {port_off}"
        );
    }
}

#[test]
fn the_layout_comes_before_a_later_port_or_entry_error() {
    let b = table_edited(|b| {
        put32(b, 56, 0);
        put16(b, PORTS + 56 * 2 + 4, 4);
        put16(b, ENTRIES + 8 * 72 + 4, 7);
    });
    assert_eq!(table_error(&b), layout(0, 0x70));
}

#[test]
fn a_header_size_comes_before_a_record_cut_by_the_end() {
    let mut b = table_without_last_entry();
    put16(&mut b, 6, 60);
    let want = at(
        TablePlace::Header { offset: 6 },
        TableDiagnosticKind::HeaderSize(60),
    );
    assert_eq!(table_error(&b), want);
}

#[test]
fn a_table_of_0_bytes_is_refused() {
    assert_eq!(table_error(&[]), InputError::Table(TableError::NotTable));
}

#[test]
fn tor_txcap_097_an_entry_time_at_the_period_is_refused() {
    let last = ENTRIES + 8 * 183;
    let b = table_edited(|b| put32(b, last, 128_000));
    let want = at(
        TablePlace::Entry(183),
        TableDiagnosticKind::EntryTime(128_000),
    );
    assert_eq!(table_error(&b), want);
    let b = table_edited(|b| put32(b, last, 127_999));
    assert_eq!(table(&b).unwrap().entries[183].time_us, 127_999);
}

#[test]
fn tor_txcap_003_a_field_outside_its_values_is_refused() {
    // the networks (record offset 8) of VL record 1
    let b = table_edited(|b| b[64 + 16 + 8] = 4);
    let (name, value) = ("networks", 4);
    let want = at(
        TablePlace::Vl(1),
        TableDiagnosticKind::Field { name, value },
    );
    assert_eq!(table_error(&b), want);
}

#[test]
fn tor_txcap_096_097_a_table_that_breaks_a_rule_between_its_records_is_refused() {
    // the vl_id of VL record 1 set to that of record 0
    let b = table_edited(|b| put16(b, 64 + 16, 17));
    let want = broken(TablePlace::Vl(1), RuleKind::VlIdRepeated { other: 0 });
    assert_eq!(table_error(&b), want);
    // entry 1, an RX entry, at 0 us as entry 0
    let b = table_edited(|b| put32(b, ENTRIES + 8, 0));
    let want = broken(
        TablePlace::Entry(1),
        RuleKind::EntryOrder {
            time_us: 0,
            before_us: 0,
        },
    );
    assert_eq!(table_error(&b), want);
}

#[test]
fn the_first_part_of_the_table_with_an_error_decides() {
    // header_size before an entry's VL index
    let b = table_edited(|b| {
        put16(b, ENTRIES + 8 * 72 + 4, 7);
        put16(b, 6, 60);
    });
    let want = at(
        TablePlace::Header { offset: 6 },
        TableDiagnosticKind::HeaderSize(60),
    );
    assert_eq!(table_error(&b), want);
    // an entry's time before a later entry's VL index
    let b = table_edited(|b| {
        put32(b, ENTRIES + 8, 128_000);
        put16(b, ENTRIES + 8 * 72 + 4, 7);
    });
    let want = at(
        TablePlace::Entry(1),
        TableDiagnosticKind::EntryTime(128_000),
    );
    assert_eq!(table_error(&b), want);
}

#[test]
fn tor_txcap_003_the_form_comes_before_the_rules_between_the_records() {
    // two VL records of one vl_id, and the reserved byte of the last entry
    let b = table_edited(|b| {
        put16(b, 64 + 16, 17);
        b[ENTRIES + 8 * 183 + 7] = 1;
    });
    let want = at(
        TablePlace::Entry(183),
        TableDiagnosticKind::Reserved { offset: 7 },
    );
    assert_eq!(table_error(&b), want);
}

#[test]
fn each_table_error_tells_its_place_and_what_is_wrong() {
    use RuleKind as Rule;
    use TableDiagnosticKind as Kind;
    let header = TablePlace::Header { offset: 36 };
    let (vl, port, entry) = (TablePlace::Vl(1), TablePlace::Port(2), TablePlace::Entry(3));
    let (name, value) = ("speed", 11);
    let sampling = Rule::SamplingMessage {
        max_msg: 82,
        most: 81,
    };
    let partition = Rule::PortPartition {
        partition: 4,
        src_partition: 5,
    };
    let sub_vl = Rule::PortSubVl {
        sub_vl: 6,
        count: 3,
    };
    let order = Rule::EntryOrder {
        time_us: 71,
        before_us: 72,
    };
    let gap = Rule::EntryGap {
        gap_us: 7999,
        bag_us: 8000,
    };
    let count = Rule::EntryCount {
        entries: 15,
        expected: 16,
    };
    let vl_id = Rule::VlIdRepeated { other: 0 };
    let same_port = Rule::DuplicateTxPort { other: 1 };
    let cases: [(InputError, &[&str]); 16] = [
        (at(header, Kind::Field { name, value }), &["speed", "11"]),
        (at(vl, Kind::Reserved { offset: 14 }), &["1", "14"]),
        (at(port, Kind::PortName), &["2", "name"]),
        (at(entry, Kind::EntryTime(128_001)), &["3", "128001"]),
        (broken(vl, vl_id), &["1", "vl_id", "0"]),
        (broken(port, Rule::PortDirection(6)), &["2", "dir", "6"]),
        (broken(port, sampling), &["2", "max_msg", "82"]),
        (broken(port, partition), &["2", "partition", "4", "5"]),
        (broken(port, sub_vl), &["2", "sub_vl", "6", "3"]),
        (broken(port, same_port), &["2", "port", "1"]),
        (broken(vl, Rule::NoTxPort), &["1", "transmit", "port"]),
        (broken(port, Rule::TxSapPort), &["2", "SAP"]),
        (broken(entry, order), &["3", "71", "72"]),
        (broken(entry, Rule::EntryNotTransmit(6)), &["3", "6"]),
        (broken(vl, count), &["1", "15", "16"]),
        (broken(entry, gap), &["3", "7999", "8000"]),
    ];
    for (error, words) in cases {
        let line = error.to_string();
        let start = match error {
            InputError::TableAt(TableDiagnostic { place, .. })
            | InputError::TableRule(RuleDiagnostic { place, .. }) => match place {
                TablePlace::Header { .. } => "table ",
                TablePlace::Vl(_) => "table VL record 1 ",
                TablePlace::Port(_) => "table port 2 ",
                TablePlace::Entry(_) => "table entry 3 ",
            },
            other => panic!("{other:?}"),
        };
        assert!(line.starts_with(start), "{line}");
        let split = |c: char| c == ' ' || c == ',';
        for word in words {
            assert!(line.split(split).any(|w| w == *word), "{word}: {line}");
        }
    }
}

#[test]
fn tor_txcap_011_a_broken_form_of_a_table_is_told_in_its_words() {
    // the networks (record offset 8) of VL record 1, and the reserved byte of the last entry
    let field = table_edited(|b| b[64 + 16 + 8] = 4);
    let reserved = table_edited(|b| b[ENTRIES + 8 * 183 + 7] = 1);
    for (b, want) in [
        (field, "table VL record 1 networks 4 not allowed"),
        (reserved, "table entry 183 reserved byte 7 is not 0"),
    ] {
        assert_eq!(table_error(&b).to_string(), want);
    }
}

#[test]
fn tor_txcap_011_a_broken_rule_of_a_table_is_told_in_its_words() {
    // the vl_id of VL record 1 set to that of record 0; entry 1 at 0 us as entry 0
    let vl_id = table_edited(|b| put16(b, 64 + 16, 17));
    let order = table_edited(|b| put32(b, ENTRIES + 8, 0));
    for (b, want) in [
        (vl_id, "table VL record 1 vl_id is that of VL record 0"),
        (
            order,
            "table entry 1 time 0 us not above 0 us of the entry before it",
        ),
    ] {
        assert_eq!(table_error(&b).to_string(), want);
    }
}

/// A capture of the capture agent of the `tx_100` records after `edit`.
fn tx100_capture(edit: impl FnOnce(&mut AgentCapture)) -> Vec<u8> {
    let mut c = AgentCapture::of_classic(Order::Little, TX100_PCAP);
    edit(&mut c);
    c.bytes()
}

/// The error of the capture `b` on the `tx_100` table, which must refuse it.
fn capture_error(b: &[u8]) -> InputError {
    let e = capture(b, ROLE, &table(TX100_TABLE).unwrap()).unwrap_err();
    assert!(e.to_string().starts_with("capture "), "{e}");
    e
}

/// The defect `kind` at `offset`, in no packet.
fn defect(offset: usize, kind: PcapngErrorKind, code: Code) -> InputError {
    InputError::Capture(
        ROLE,
        PcapngError {
            offset,
            record: None,
            kind,
            code,
        },
    )
}

#[test]
fn tor_txcap_004_a_capture_of_the_agent_is_taken_in_either_byte_order() {
    let t = table(TX100_TABLE).unwrap();
    for order in Order::BOTH {
        let b = AgentCapture::of_classic(order, TX100_PCAP).bytes();
        assert_eq!(
            capture(&b, ROLE, &t).unwrap().records.len(),
            2240,
            "{order:?}"
        );
        let b = AgentCapture::new(order, Vec::new()).bytes();
        assert_eq!(capture(&b, ROLE, &t).unwrap().records, [], "{order:?}");
    }
}

#[test]
fn tor_txcap_004_a_classic_pcap_file_is_refused() {
    let e = capture_error(TX100_PCAP);
    assert_eq!(
        e,
        defect(0, PcapngErrorKind::BlockType(0x4D3C_B2A1), Code::Cap001)
    );
    assert!(e.to_string().contains("not a pcapng file"), "{e}");
}

#[test]
fn tor_txcap_004_a_capture_of_0_bytes_is_refused() {
    assert_eq!(
        capture_error(&[]),
        defect(0, PcapngErrorKind::MissingBlock, Code::Cap001)
    );
}

#[test]
fn tor_txcap_004_the_snaplen_is_0_or_18_above_the_largest_lmax_of_the_table() {
    // tx_100's largest lmax is 1518.
    let with = |snaplen| tx100_capture(|c| c.interface.snaplen = snaplen);
    let t = table(TX100_TABLE).unwrap();
    for snaplen in [0, 1536, 1537, u32::MAX] {
        assert_eq!(capture(&with(snaplen), ROLE, &t).unwrap().snaplen, snaplen);
    }
    for snaplen in [1, 1518, 1535] {
        let (e, least) = (capture_error(&with(snaplen)), 1536);
        assert_eq!(
            e,
            InputError::Snaplen {
                role: ROLE,
                snaplen,
                least
            }
        );
        let line = e.to_string();
        assert!(line.contains(&snaplen.to_string()), "{line}");
        assert!(line.contains("1536"), "{line}");
    }
}

/// Verifies TOR-TXCAP-004: no record is longer than a snaplen other than 0, whoever sent it; the
/// first one that is has its number in the error.
#[test]
fn tor_txcap_004_a_captured_length_is_not_above_the_snaplen() {
    let with = |snaplen, lengths: &[(usize, usize)], from_other: bool| {
        tx100_capture(|c| {
            c.interface.snaplen = snaplen;
            for &(packet, length) in lengths {
                c.packets[packet].data.resize(length, 0);
                if from_other {
                    c.packets[packet].data[6] = 0;
                }
            }
        })
    };
    let t = table(TX100_TABLE).unwrap();
    for from_other in [false, true] {
        let taken = |file: &[u8]| capture(file, ROLE, &t).unwrap().records.len();
        assert_eq!(taken(&with(1536, &[(6, 1536)], from_other)), 2240);
        for length in [1537, 60_000] {
            assert_eq!(taken(&with(0, &[(6, length)], from_other)), 2240);
        }
        let e = capture_error(&with(1536, &[(6, 1537), (3, 1536), (9, 2000)], from_other));
        let (record, captured, snaplen) = (7, 1537, 1536);
        let want = InputError::AboveSnaplen {
            role: ROLE,
            record,
            captured,
            snaplen,
        };
        assert_eq!(e, want);
        let line = e.to_string();
        for word in ["7", "1537", "1536"] {
            assert!(line.split(' ').any(|w| w == word), "{line}");
        }
        assert!(line.contains(", expected at most "), "{line}");
    }
}

/// Verifies TOR-TXCAP-004, 011: a snaplen too small for the table comes before a record longer than
/// it.
#[test]
fn tor_txcap_011_a_snaplen_too_small_for_the_table_comes_before_a_record_above_it() {
    let b = tx100_capture(|c| {
        c.interface.snaplen = 1535;
        c.packets[0].data.resize(1536, 0);
    });
    let (snaplen, least) = (1535, 1536);
    assert_eq!(
        capture_error(&b),
        InputError::Snaplen {
            role: ROLE,
            snaplen,
            least
        }
    );
}

#[test]
fn tor_txcap_004_the_largest_lmax_is_that_of_every_vl_record() {
    // The largest lmax on a receive VL, a transmit VL of network B only, the first and last record.
    let last = testkit::sample().vls.len() - 1;
    assert_eq!(last, testkit::NETWORK_B_ONLY);
    for vl in [0, RECEIVE_VL, last] {
        let mut t = testkit::sample();
        t.vls[vl].lmax = 300;
        let with = |snaplen| {
            let mut c = AgentCapture::new(Order::Big, Vec::new());
            c.interface.snaplen = snaplen;
            c.bytes()
        };
        let (snaplen, least) = (317, 318);
        let want = InputError::Snaplen {
            role: ROLE,
            snaplen,
            least,
        };
        assert_eq!(capture(&with(317), ROLE, &t), Err(want), "{vl}");
        assert!(capture(&with(318), ROLE, &t).is_ok(), "{vl}");
    }
}

/// Verifies TOR-TXCAP-011, 115: the cause names the capture of a comparison by its option.
#[test]
fn tor_txcap_011_each_defect_of_a_capture_names_its_role() {
    let t = table(TX100_TABLE).unwrap();
    let magic = tx100_capture(|c| c.section.magic = 0);
    let snaplen = tx100_capture(|c| c.interface.snaplen = 1);
    let above = tx100_capture(|c| {
        c.interface.snaplen = 1536;
        c.packets[0].data.resize(1537, 0);
    });
    for file in [magic, snaplen, above] {
        let cause = |role| capture(&file, role, &t).unwrap_err().to_string();
        let of_one = cause(Role::Capture);
        let rest = of_one.strip_prefix("capture ").unwrap();
        assert_eq!(cause(Role::CaptureA), format!("capture-a {rest}"));
        assert_eq!(cause(Role::CaptureB), format!("capture-b {rest}"));
    }
}

#[test]
fn tor_txcap_011_a_defect_of_the_form_of_the_capture_comes_before_its_snaplen() {
    let b = tx100_capture(|c| {
        c.interface.snaplen = 1535;
        c.packets[4].original = Some(1);
    });
    let InputError::Capture(_, e) = capture_error(&b) else {
        panic!("the snaplen")
    };
    assert_eq!(e.record, Some(5));
}

#[test]
fn each_capture_error_tells_its_place_and_what_is_wrong() {
    use PcapngErrorKind as Kind;
    let cases: [(Kind, &[&str]); 32] = [
        (Kind::MissingBlock, &["ends", "block"]),
        (Kind::CutBlock, &["ends", "block"]),
        (Kind::BlockType(3), &["block", "type", "0x00000003"]),
        (Kind::ByteOrderMagic(0x1A2B), &["magic", "0x00001a2b"]),
        (Kind::BlockLength(13), &["length", "13"]),
        (
            Kind::BlockLengths {
                first: 32,
                last: 36,
            },
            &["length", "32", "36"],
        ),
        (Kind::Version { major: 1, minor: 2 }, &["version", "1.2"]),
        (Kind::SectionLength(77), &["section", "length", "77"]),
        (Kind::LinkType(105), &["link", "type", "105"]),
        (Kind::Reserved(9), &["reserved", "9"]),
        (Kind::Interface(4), &["interface", "4"]),
        (Kind::Stamp(1 << 63), &["stamp", "9223372036854775808"]),
        (Kind::StampStep(4001), &["stamp", "4001", "ns"]),
        (Kind::PacketData(99), &["captured", "length", "99"]),
        (
            Kind::PacketLengths {
                captured: 60,
                original: 61,
            },
            &["60", "61"],
        ),
        (Kind::UnknownOption(12), &["option", "12"]),
        (Kind::RepeatedOption("if_name"), &["if_name", "twice"]),
        (
            Kind::OptionLength {
                name: "epb_flags",
                length: 3,
            },
            &["epb_flags", "3"],
        ),
        (Kind::CutOption("if_name"), &["if_name", "past"]),
        (Kind::OptionValue("isb_osdrop"), &["isb_osdrop", "value"]),
        (Kind::AfterOptions, &["after", "options"]),
        (
            Kind::MissingOption("isb_ifdrop"),
            &["isb_ifdrop", "missing"],
        ),
        (Kind::CommentField("evidence"), &["evidence"]),
        (Kind::AfterComment, &["opt_comment", "after"]),
        (Kind::Card, &["card", "if_hardware"]),
        (Kind::AgentVersion, &["agent", "shb_userappl"]),
        (
            Kind::MarkedLosses {
                marked: 8,
                total: 7,
            },
            &["losses=7", "8"],
        ),
        (Kind::ClockResolution, &["clock", "if_tsresol"]),
        (Kind::ClockOrder(7001), &["clock", "7001"]),
        (Kind::ClockBoot, &["boot", "clock"]),
        (
            Kind::ClockRates,
            &["before_ns", "after_ns", "clock", "rates"],
        ),
        (Kind::BehindClock(2001), &["stamp", "2001", "clock"]),
    ];
    for (kind, words) in cases {
        for (record, start) in [
            (None, "capture at byte 512: "),
            (Some(6), "capture record 6 at byte 512: "),
        ] {
            let line = InputError::Capture(
                ROLE,
                PcapngError {
                    offset: 512,
                    record,
                    kind,
                    // The line does not show it.
                    code: Code::Cap001,
                },
            )
            .to_string();
            let cause = line.strip_prefix(start).unwrap_or_else(|| panic!("{line}"));
            let split = |c: char| c == ' ' || c == ',';
            for word in words {
                assert!(cause.split(split).any(|w| w == *word), "{word}: {line}");
            }
        }
    }
}

/// A set-up of the clock data `stamp_acc_ns` and `timebase_ppb`.
fn setup(stamp_acc_ns: u32, timebase_ppb: u32) -> Setup<'static> {
    Setup {
        fields: "",
        stamp_acc_ns,
        timebase_ppb,
    }
}

#[test]
fn tor_txcap_098_the_limits_come_from_the_table_and_the_set_up_of_the_capture() {
    let t = table(TX100_TABLE).unwrap();
    let want = Limits {
        j_ns: 196_960,
        ls_ns: 200_964,
    };
    assert_eq!(limits(&t, Net::A, &setup(2000, 20_000)), Ok(want));
}

#[test]
fn tor_txcap_098_a_table_without_a_transmit_vl_on_the_network_is_refused() {
    let mut t = testkit::sample();
    t.vls[testkit::NETWORK_B_ONLY].dir = scope_decode::table::DIR_RX;
    for vl in &mut t.vls {
        vl.networks = scope_decode::table::NETWORK_A;
    }
    assert!(limits(&t, Net::A, &setup(2000, 5000)).is_ok());
    let (net, cause) = (Net::B, LimitsError::NoTransmitVl);
    let e = limits(&t, net, &setup(2000, 5000)).unwrap_err();
    assert_eq!(e, InputError::Limits { net, cause });
    assert!(e.to_string().contains("network B"), "{e}");
}

#[test]
fn tor_txcap_098_ls_at_the_entry_distance_is_refused_and_below_it_taken() {
    let t = testkit::sample_every_ms();
    // Ls = 76 160 + 2 x 461 920 = 1 000 000 ns, the entry distance.
    let (ls_ns, d_ns) = (1_000_000, 1_000_000);
    let cause = LimitsError::NotBelowEntryDistance { ls_ns, d_ns };
    let e = limits(&t, Net::A, &setup(461_920, 0)).unwrap_err();
    assert_eq!(e, InputError::Limits { net: Net::A, cause });
    // One ns less: 76 160 + 1 of the clock + 2 x 461 919.
    let taken = limits(&t, Net::A, &setup(461_919, 1)).unwrap();
    assert_eq!((taken.j_ns, taken.ls_ns), (76_160, 999_999));
}

#[test]
fn each_error_is_one_line() {
    let errors = [
        table_error(&[]),
        table_error(&table_without_last_entry()),
        table_error(&table_edited(|b| put16(b, 6, 60))),
        capture_error(&[]),
        capture_error(TX100_PCAP),
        capture_error(&tx100_capture(|c| c.interface.snaplen = 1)),
        InputError::AboveSnaplen {
            role: ROLE,
            record: 1,
            captured: 2000,
            snaplen: 1536,
        },
        capture_error(&tx100_capture(|c| {
            c.packets.push(Packet::at(0, &[]));
            c.statistics.options.push(Opt::end());
        })),
    ];
    for e in errors {
        let line = e.to_string();
        assert!(!line.contains('\n'), "{line}");
    }
}
