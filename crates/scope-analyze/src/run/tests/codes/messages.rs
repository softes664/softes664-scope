// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The codes of the UDP header, of the fragments of a datagram and of the size of its message, each
//! given by a change of a run that passes.

use super::*;

/// The identification of record 7, the first fragment of the second message of VL 19.
const ID: u16 = 5;

/// Three periods of table `t` with the frames `new` in place of those of the same index: each the
/// index, the port, the bytes of the datagram it holds, `from..to`, and whether more follow. The
/// datagram is `d`, the identification that of the first of the records.
fn sent(t: &Table, d: &[u8], new: &[(usize, usize, Range<usize>, bool)]) -> Setup {
    let mut recs = testkit::recs(&testkit::run(t, 3));
    let first = &recs[new[0].0].data;
    let id = u16::from_be_bytes([first[18], first[19]]);
    for (at, port, bytes, more) in new {
        let flags = testkit::flags(bytes.start, *more);
        let sn = *recs[*at].data.last().unwrap();
        recs[*at].data = testkit::frame(t, *port, &d[bytes.clone()], id, flags, sn);
    }
    setup_of(t, &recs, &[])
}

/// Sets the 16 bits at byte `at` of `d` to `v`.
fn set(d: &mut [u8], at: usize, v: u16) {
    d[at..][..2].copy_from_slice(&v.to_be_bytes());
}

/// The rows of the UDP header.
fn of_udp() -> Vec<Row> {
    let t = testkit::sample();
    let d = testkit::datagram(&t, 0, 1);
    let row = |code, rest: &str, setup| Row {
        code,
        rest: rest.to_owned(),
        setup,
    };
    vec![
        row(
            Code::Udp001,
            "frame 5 bytes=7",
            sent(&t, &d, &[(4, 0, 0..7, false)]),
        ),
        row(
            Code::Udp002,
            "frame 5 srcport=1002 dstport=2001 src=10.1.2.1 dst=224.224.0.17",
            edited(4, |d| set(d, 34, 1002)),
        ),
        row(
            Code::Udp003,
            "frame 7 found=160 bytes=160",
            edited(6, |d| set(d, 38, 160)),
        ),
        row(
            Code::Udp004,
            "frame 7 found=160 expected=208",
            edited(6, |d| set(d, 38, 160)),
        ),
        row(
            Code::Udp005,
            "frame 5 found=0x0001 expected=0x7940",
            edited(4, |d| set(d, 40, 1)),
        ),
        row(
            Code::Udp006,
            "frame 5",
            edited(4, |d| {
                set(d, 38, 47);
                set(d, 40, 1);
            }),
        ),
    ]
}

/// The rows of the fragments and of the size of the message.
fn of_messages() -> Vec<Row> {
    let t = testkit::sample();
    let of_19 = testkit::datagram(&t, 2, 1);
    let of_17 = [testkit::datagram(&t, 0, 1), vec![0]].concat();
    let row = |code, rest: &str, setup| Row {
        code,
        rest: rest.to_owned(),
        setup,
    };
    let other_id = || edited(7, |d| set(d, 18, ID + 100));
    vec![
        row(
            Code::Msg001,
            "frame 8 first=7 frames=2 before=7 found=152 end=160",
            sent(&t, &of_19, &[(6, 2, 0..160, true), (7, 2, 152..208, false)]),
        ),
        row(
            Code::Msg002,
            "frame 7 first=7 frames=1 found=156",
            sent(&t, &of_19, &[(6, 2, 0..156, true)]),
        ),
        row(
            Code::Msg003,
            "frame 8 first=7 frames=1 found=0x0005",
            sent(&t, &of_19, &[(6, 2, 0..160, true), (7, 2, 0..160, true)]),
        ),
        row(
            Code::Msg004,
            "frame 8 first=7 frames=2 before=7 found=168 end=160",
            sent(&t, &of_19, &[(6, 2, 0..160, true), (7, 2, 168..208, false)]),
        ),
        row(
            Code::Msg005,
            "frame 8 first=7 frames=1 before=7",
            other_id(),
        ),
        row(Code::Msg006, "frame 8 before=7 found=160", other_id()),
        row(
            Code::Msg007,
            "frame 8 first=7 frames=2 size=200",
            edited(6, |d| set(d, 34, 1)),
        ),
        row(
            Code::Msg008,
            "frame 5 first=5 frames=1 size=41 limit=40",
            sent(&t, &of_17, &[(4, 0, 0..49, false)]),
        ),
        // The port of VL 17 is no queuing one.
        row(
            Code::Msg009,
            "frame 9 first=5 frames=2 size=40",
            sent(&t, &of_17, &[(4, 0, 0..24, true), (8, 0, 24..48, false)]),
        ),
        row(
            Code::Msg010,
            "frame 5 first=5 frames=1",
            sent(&t, &of_17, &[(4, 0, 0..3, false)]),
        ),
    ]
}

/// All of them.
pub(super) fn rows() -> Vec<Row> {
    of_udp().into_iter().chain(of_messages()).collect()
}

#[test]
fn tor_txcap_142_143_a_datagram_gives_the_reason_of_each_fault() {
    let rows = rows();
    assert_has(&rows);
    assert_whole(&rows, |code| {
        ("UDP-001"..="UDP-006").contains(&code) || ("MSG-001"..="MSG-010").contains(&code)
    });
}
