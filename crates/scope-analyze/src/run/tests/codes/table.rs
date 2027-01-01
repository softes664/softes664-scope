// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The codes of a table that is wrong: a change of a right table each.

use scope_decode::table::{DIR_RX, DIR_TX, MODE_SAP, NAME_LEN, Table};

use super::*;

/// The codes the requirement on the limits gives, which are none of a wrong file.
const OF_THE_LIMITS: [&str; 2] = ["TABLE-001", "TABLE-002"];

/// Runs of both kinds on the table `bytes` that have to end with `code`.
fn rows_of(code: Code, bytes: &[u8]) -> [Row; 2] {
    let capture = AgentCapture::new(Order::Little, Vec::new()).bytes();
    let one = Setup::n().file("x.pcapng", &capture).file("t.bin", bytes);
    let both = super::comparison::right_pair().file("t.bin", bytes);
    let rest = "file table".to_owned();
    [one, both].map(|setup| Row {
        code,
        rest: rest.clone(),
        setup,
    })
}

type Edit<T> = fn(&mut T);

/// Changes of the fields of the sample: a table that holds them is wrong for its code. Port 1
/// transmits to one End System, port 2 is queuing, port 3 receives.
const FIELDS: &[(Code, Edit<Table>)] = &[
    (Code::Table012, |t| t.late_reaction = 0),
    (Code::Table012, |t| t.late_reaction = 3),
    (Code::Table013, |t| t.late_m = 0),
    (Code::Table014, |t| t.accident_limit = 0),
    (Code::Table016, |t| t.speed_mbps = 11),
    (Code::Table017, |t| t.mac_const[0] = 0x02),
    (Code::Table018, |t| t.mac_const[0] = 0x01),
    (Code::Table019, |t| t.ttl = 0),
    (Code::Table020, |t| t.vls.clear()),
    (Code::Table021, |t| t.entries.clear()),
    (Code::Table022, |t| t.vls[0].lmax = 63),
    (Code::Table022, |t| t.vls[0].lmax = 1519),
    (Code::Table024, |t| t.vls[0].dir = 3),
    (Code::Table025, |t| t.vls[0].bag_ms = 3),
    (Code::Table026, |t| t.vls[0].networks = 4),
    (Code::Table027, |t| t.vls[0].sub_vl_count = 0),
    (Code::Table027, |t| t.vls[0].sub_vl_count = 5),
    (Code::Table028, |t| t.vls[3].sub_vl_count = 1),
    (Code::Table029, |t| t.vls[0].src_partition = 32),
    (Code::Table030, |t| t.vls[3].src_partition = 1),
    (Code::Table031, |t| t.vls[3].rx_slots = 0),
    (Code::Table031, |t| t.vls[3].rx_slots = 5),
    (Code::Table032, |t| t.vls[0].rx_slots = 1),
    (Code::Table033, |t| t.ports[0].max_msg = 0),
    (Code::Table034, |t| t.ports[2].max_msg = 0),
    (Code::Table034, |t| t.ports[2].max_msg = 8193),
    (Code::Table035, |t| t.ports[0].depth = 1),
    (Code::Table036, |t| t.ports[2].depth = 0),
    (Code::Table037, |t| t.ports[0].src_udp = 0),
    (Code::Table038, |t| t.ports[3].src_udp = 1),
    (Code::Table039, |t| {
        sap(t);
        t.ports[2].dst_udp = 1;
    }),
    (Code::Table040, |t| t.ports[0].dst_udp = 0),
    (Code::Table040, |t| {
        t.ports[3].mode = MODE_SAP;
        t.ports[3].depth = 1;
        t.ports[3].dst_udp = 0;
    }),
    (Code::Table041, |t| t.ports[0].dst_user_id = 1),
    (Code::Table042, |t| {
        sap(t);
        t.ports[2].dst_user_id = 1;
    }),
    (Code::Table043, |t| t.ports[0].mode = 4),
    (Code::Table043, |t| t.ports[0].mode = 0),
    (Code::Table044, |t| t.ports[0].dir = 0),
    (Code::Table046, |t| t.ports[0].partition = 32),
    (Code::Table047, |t| t.ports[3].sub_vl = 1),
    (Code::Table048, |t| {
        sap(t);
        t.ports[2].dst_kind = 1;
    }),
    (Code::Table049, |t| t.ports[0].dst_kind = 0),
    (Code::Table049, |t| t.ports[0].dst_kind = 3),
    (Code::Table050, |t| t.ports[1].dst_partition = 32),
    (Code::Table051, |t| {
        t.ports[3].dst_kind = 2;
        t.ports[3].dst_partition = t.ports[3].partition + 1;
    }),
    (Code::Table052, |t| t.ports[0].dst_partition = 1),
    (Code::Table053, |t| {
        sap(t);
        t.ports[2].dst_partition = 1;
    }),
    (Code::Table054, |t| t.ports[0].name = [b'P'; NAME_LEN]),
    (Code::Table055, |t| t.ports[0].name = [0; NAME_LEN]),
    (Code::Table056, |t| t.ports[0].name[1] = b' '),
    (Code::Table056, |t| t.ports[0].name[0] = 0x7f),
    (Code::Table057, |t| t.ports[0].name[NAME_LEN - 1] = b'P'),
    (Code::Table058, |t| {
        t.entries[0].action = 0;
        t.entries[0].vl = 0xffff;
    }),
    (Code::Table059, |t| t.entries[0].action = 5),
    (Code::Table059, |t| t.entries[0].action = 0x81),
    (Code::Table061, |t| t.ports[0].vl = 5),
    (Code::Table062, |t| t.entries[0].vl = 5),
    (Code::Table063, |t| t.entries[0].action = 2),
    (Code::Table063, |t| {
        t.entries[0].action = 2;
        t.entries[0].vl = 5;
    }),
    (Code::Table064, |t| t.vls[1].vl_id = t.vls[0].vl_id),
    (Code::Table065, |t| {
        t.ports[0].dir = DIR_RX;
        t.ports[0].src_udp = 0;
    }),
    (Code::Table066, |t| t.ports[0].max_msg = 128 - 46),
    (Code::Table067, |t| t.ports[0].partition = 2),
    (Code::Table068, |t| t.ports[0].sub_vl = 1),
    (Code::Table069, |t| t.ports.push(t.ports[0])),
    (Code::Table070, |t| {
        t.ports.remove(0);
    }),
    (Code::Table071, |t| sap(t)),
    (Code::Table072, |t| t.entries[4].time_us = 128_000),
    (Code::Table073, |t| t.entries[1].time_us = 1000),
    (Code::Table074, |t| t.entries[0].vl = 3),
    (Code::Table075, |t| {
        t.entries.pop();
    }),
    (Code::Table076, |t| t.entries[4].time_us = 66_999),
    (Code::Table077, |t| t.vls[3].integrity = 0),
    (Code::Table077, |t| t.vls[3].integrity = 3),
    (Code::Table078, |t| t.vls[0].integrity = 1),
    (Code::Table079, |t| t.vls[3].redundancy = 0),
    (Code::Table079, |t| t.vls[3].redundancy = 3),
    (Code::Table080, |t| t.vls[0].redundancy = 1),
    (Code::Table081, |t| t.vls[3].skew_max_ms = 0),
    (Code::Table082, |t| t.vls[0].skew_max_ms = 1),
    (Code::Table082, |t| t.vls[3].redundancy = 2),
    (Code::Table083, |t| t.ports[0].rx_network = 1),
    (Code::Table084, |t| t.ports[3].rx_network = 3),
];

/// Makes port 2 of `t`, which transmits, a SAP port in its form.
fn sap(t: &mut Table) {
    let port = &mut t.ports[2];
    assert_eq!(port.dir, DIR_TX);
    port.mode = MODE_SAP;
    (port.dst_udp, port.dst_kind) = (0, 0);
    (port.dst_user_id, port.dst_partition) = (0, 0);
}

/// Changes of the bytes of the sample, whose CRC is renewed after them.
const BYTES: &[(Code, Edit<Vec<u8>>)] = &[
    (Code::Table003, |b| b.truncate(63)),
    (Code::Table003, Vec::clear),
    (Code::Table004, |b| b[0] ^= 1),
    (Code::Table005, |b| b[5] = 5),
    (Code::Table006, |b| b[7] = 65),
    // One byte more than the header says, and one byte or a record less.
    (Code::Table007, |b| b.push(0)),
    (Code::Table007, |b| {
        b.pop();
    }),
    (Code::Table007, |b| b.truncate(64)),
    // The size of the file, but not that of the records: a VL record more, and an entry less.
    (Code::Table009, |b| b[49] += 1),
    (Code::Table009, |b| b[55] -= 1),
    (Code::Table010, |b| b[59] = 65),
    (Code::Table011, |b| b[63] ^= 1),
    (Code::Table015, |b| b[27] = 1),
    (Code::Table015, |b| b[35] = 1),
    (Code::Table023, |b| b[64 + 14] = 1),
    (Code::Table023, |b| b[64 + 16 + 15] = 1),
    (Code::Table045, |b| b[64 + 5 * 16 + 19] = 1),
    (Code::Table045, |b| b[64 + 5 * 16 + 56 + 23] = 1),
    (Code::Table060, |b| *b.last_mut().unwrap() = 1),
];

/// The rows of the table.
pub(super) fn rows() -> Vec<Row> {
    let mut rows = Vec::new();
    for (code, edit) in FIELDS {
        let mut table = testkit::sample();
        edit(&mut table);
        rows.extend(rows_of(*code, &testkit::encode(&table)));
    }
    for (code, edit) in BYTES {
        let mut bytes = testkit::encode(&testkit::sample());
        edit(&mut bytes);
        if bytes.len() >= 16 {
            testkit::renew_crc(&mut bytes);
        }
        rows.extend(rows_of(*code, &bytes));
    }
    // The CRC itself.
    let mut bytes = testkit::encode(&testkit::sample());
    bytes[12] ^= 1;
    rows.extend(rows_of(Code::Table008, &bytes));
    rows
}

#[test]
fn tor_txcap_141_158_each_defect_of_a_table_has_its_code_alone() {
    let rows = rows();
    assert_whole(&rows, |code| {
        code.starts_with("TABLE-") && !OF_THE_LIMITS.contains(&code)
    });
    assert_only(&rows);
}

/// A file that cannot be read comes before a wrong one, and the table before a capture.
#[test]
fn tor_txcap_158_one_reason_is_given_for_two_files_at_fault() {
    let gone = Row {
        code: Code::File001,
        rest: "file table".to_owned(),
        setup: Setup::n().gone("t.bin").gone("x.pcapng"),
    };
    let [wrong, _] = rows_of(Code::Table003, b"x");
    let both_wrong = Row {
        setup: wrong.setup.clone().file("x.pcapng", b"x"),
        ..wrong
    };
    let one_gone = Row {
        code: Code::File001,
        rest: "file capture".to_owned(),
        setup: wrong.setup.gone("x.pcapng"),
    };
    assert_only(&[gone, both_wrong, one_gone]);
}
