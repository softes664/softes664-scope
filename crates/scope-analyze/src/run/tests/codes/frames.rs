// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The codes of the Ethernet and IPv4 headers, of the sequence numbers and of the placement as a
//! whole, each given by one change of a run that passes.

use super::*;

type Edit = fn(&mut Vec<u8>);

/// Changes of the bytes of a frame: the index of its record and the reason, after `frame RECORD`.
/// Record 5 is of VL 17: 83 bytes, the IPv4 header from byte 14 on; record 6 of VL 18:
/// 60 bytes, the padding from byte 50 on.
const HEADERS: &[(Code, usize, &str, Edit)] = &[
    (
        Code::Eth001,
        4,
        " found=02:00:00:01:02:40 expected=02:00:00:01:02:20",
        |d| d[11] = 0x40,
    ),
    (Code::Eth002, 4, " length=13", |d| d.truncate(13)),
    (
        Code::Eth003,
        4,
        " found=0x02000000 expected=0x03000000",
        |d| d[0] = 2,
    ),
    // The receive VL and that of network B.
    (Code::Eth004, 4, " found=0x0014", |d| d[5] = 0x14),
    (Code::Eth005, 4, " found=0x0015", |d| d[5] = 0x15),
    (Code::Eth006, 4, " found=0x86dd", |d| {
        d[12..14].copy_from_slice(&[0x86, 0xDD]);
    }),
    (Code::Eth007, 4, " length=17", |d| d.truncate(17)),
    (Code::Eth008, 4, " found=84 expected=83", |d| d.push(1)),
    (Code::Eth009, 5, " found=65 limit=64", |d| d.push(1)),
    (Code::Eth010, 5, " offset=50 found=0x01", |d| d[50] = 1),
    (Code::Eth011, 4, "", |d| d.truncate(17)),
    (Code::Ipv4001, 4, " length=33", |d| d.truncate(33)),
    (Code::Ipv4002, 4, " found=5", |d| d[14] = 0x55),
    (Code::Ipv4003, 4, " found=6", |d| d[14] = 0x46),
    (Code::Ipv4004, 4, " found=0xb8 expected=0x00", |d| {
        d[15] = 0xB8;
    }),
    (Code::Ipv4005, 4, " found=2 expected=1", |d| d[22] = 2),
    (Code::Ipv4006, 4, " found=6", |d| d[23] = 6),
    (Code::Ipv4007, 4, "", |d| d[20] = 0x80),
    (Code::Ipv4008, 4, "", |d| d[20] = 0x40),
    (Code::Ipv4009, 4, " found=20", |d| d[17] = 20),
    (Code::Ipv4010, 4, " found=0x0000 expected=0xccb3", |d| {
        d[24..26].fill(0);
    }),
    (Code::Ipv4011, 4, " found=10.1.2.9 expected=10.1.2.1", |d| {
        d[29] = 9;
    }),
    (Code::Ipv4012, 4, " found=224.224.0.18", |d| d[33] = 18),
    (Code::Ipv4013, 4, "", |d| d.truncate(33)),
];

/// The rows of [`HEADERS`].
fn of_headers() -> impl Iterator<Item = Row> {
    HEADERS.iter().map(|&(code, at, values, edit)| Row {
        code,
        rest: format!("frame {}{values}", at + 1),
        setup: edited(at, edit),
    })
}

/// The runs of the sequence numbers and of the placement.
fn others() -> Vec<Row> {
    let last = |at: usize, sn: u8| edited(at, |d| *d.last_mut().unwrap() = sn);
    // VL 17 has an entry in each of the periods 3 to 9, which go by in the pause.
    let paused = |sn: u8| {
        let (mut recs, marks) = kit_recs(&[0..9, 40..49], 0);
        *recs[9].data.last_mut().unwrap() = sn;
        setup_of(&testkit::sample(), &recs, &marks)
    };
    // The messages of VL 19 go to sub-VL 0 and 1 in turn, two frames each.
    let sub_vls = testkit::with_sub_vls(testkit::sample(), 2, &[0, 1]);
    let sub_vls = setup_of(&sub_vls, &testkit::recs(&testkit::run(&sub_vls, 3)), &[]);
    let row = |code, rest: &str, setup| Row {
        code,
        rest: rest.to_owned(),
        setup,
    };
    vec![
        row(
            Code::Seq001,
            "frame 5 found=7 expected=1 before=1",
            last(4, 7),
        ),
        row(Code::Seq002, "frame 9 expected=2 before=5", last(8, 0)),
        row(
            Code::Seq003,
            "frame 10 found=11 expected=10 before=9 entries=7",
            paused(11),
        ),
        row(Code::Seq004, "frame 10 before=9", paused(0)),
        row(
            Code::Seq005,
            "frame 4 found=0 expected=1 before=3",
            sub_vls.clone(),
        ),
        // The text names the first frame alone.
        row(Code::Seq005, "frame 8 found=1 expected=0 before=7", sub_vls),
        row(Code::Time001, "run", setup_of(&testkit::sample(), &[], &[])),
        row(Code::Time013, "run", edited(4, |d| d[5] = 18)),
    ]
}

/// All of them.
pub(super) fn rows() -> Vec<Row> {
    of_headers().chain(others()).collect()
}

#[test]
fn tor_txcap_142_143_a_frame_gives_the_reason_of_each_fault() {
    let rows = rows();
    assert_has(&rows);
    assert_whole(&rows, |code| {
        code.starts_with("ETH-")
            || code.starts_with("IPV4-")
            || ("SEQ-001"..="SEQ-005").contains(&code)
            || ["TIME-001", "TIME-013"].contains(&code)
    });
}
