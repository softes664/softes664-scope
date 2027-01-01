// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The frame checks on inputs of the test kit: 030 here, the helpers the themed files share.

use scope_decode::table::{PortDef, Table};

use super::*;
use crate::checks::testkit::{self, Rec, lines};
use crate::checks::{CheckFn, REGISTRY, run_with};
use crate::out::Place;
use crate::pcapng;

#[expect(
    clippy::arithmetic_side_effects,
    reason = "test arithmetic on record indices, stamps and identifications"
)]
mod fragments;
mod headers;
mod order;
#[expect(
    clippy::arithmetic_side_effects,
    reason = "test arithmetic on lengths of messages and places of bytes"
)]
mod ports;
#[expect(
    clippy::arithmetic_side_effects,
    reason = "test arithmetic on lengths, places of bytes and sums of words"
)]
mod reasons;
mod sub_vls;

/// The requirements of the frame checks.
const FRAME_UIDS: [u16; 13] = [30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 43, 101];

/// The frame of VL 17, of VL 18 and the two fragments of VL 19 in the first period of [`valid`];
/// the first three are the VL records and the ports of these VLs in the sample table too.
pub(super) const VL17: usize = 0;
pub(super) const VL18: usize = 1;
pub(super) const VL19: usize = 2;
pub(super) const VL19_SECOND: usize = 3;

/// The place of the IPv4 identification.
const ID_AT: usize = 18;

/// The failure lines of `uid` among `lines`.
pub(super) fn of(uid: u16, lines: &[String]) -> Vec<String> {
    let head = format!("FAIL TOR-TXCAP-{uid:03} ");
    lines
        .iter()
        .filter(|l| l.starts_with(&head))
        .cloned()
        .collect()
}

/// The lines of the checks of [`FRAME_UIDS`] of `REGISTRY` on table `t` and the records `recs` (a
/// file of us stamps), no pause between them.
pub(super) fn lines_of(t: &Table, recs: &[Rec]) -> Vec<String> {
    let file = testkit::capture_file(recs, false);
    let judge = |i: &Inputs<'_>| lines(run_with(&FRAME_UIDS, REGISTRY, i));
    testkit::with_given(t, &file, (0, &[]), judge)
}

/// The outcome of `check` on table `t` and the records `recs` (a file of us stamps), no pause
/// between them.
pub(super) fn outcome_of(check: CheckFn, t: &Table, recs: &[Rec]) -> Outcome {
    let file = testkit::capture_file(recs, false);
    testkit::with_given(t, &file, (0, &[]), check)
}

/// The indices of the records of `recs` at which `check` fails on table `t`, with `pauses`, each
/// given by the index of the record after it and the TX entries that go by in it.
pub(super) fn failing_over(
    check: CheckFn,
    t: &Table,
    recs: &[Rec],
    pauses: &[(usize, u64)],
) -> Vec<usize> {
    let out = testkit::with_pauses(t, recs, pauses, check);
    assert_eq!(out.blocked_by, None);
    let index = |f: &Failure| (0..recs.len()).find(|&i| testkit::place(recs, i) == f.place);
    out.failures.iter().map(|f| index(f).unwrap()).collect()
}

/// The records of `periods` periods of the sample run.
pub(super) fn valid(t: &Table, periods: u32) -> Vec<Rec> {
    testkit::recs(&testkit::run(t, periods))
}

/// The sample table with VL 19 of lmax 1518 (F = 1472) and its port of `max_msg` 2000: two
/// fragments of 1472 and 536 bytes per message.
pub(super) fn big() -> Table {
    let mut t = testkit::sample();
    t.vls[VL19].lmax = 1518;
    t.ports[2].max_msg = 2000;
    t
}

/// The sample table with a second transmit port on VL 19 (index 5 of the ports), like port 2 but
/// of `max_msg` 300 (fragments of 160 and 148 bytes) to UDP 1006 to 2006: both carry the same IP
/// addresses, and the messages of VL 19 go to ports 2 and 5 in turn (records 2 and 3 to port 2,
/// 6 and 7 to port 5 in two periods).
pub(super) fn two_sizes_on_vl19() -> Table {
    let mut t = testkit::sample();
    t.ports.push(PortDef {
        max_msg: 300,
        src_udp: 1006,
        dst_udp: 2006,
        ..t.ports[2]
    });
    t
}

/// The line on the run of requirement `uid` that `by` left without part of its input.
pub(super) fn blocked(uid: u16, by: u16) -> String {
    format!("FAIL TOR-TXCAP-{uid:03} run not judged: TOR-TXCAP-{by:03} failed")
}

/// Asserts that on table `t` and `recs` each of `uids` has one judging line at each record
/// `want` gives for it, in record order, and no other line; gives all the lines.
pub(super) fn judged_only_at(
    uids: &[u16],
    t: &Table,
    recs: &[Rec],
    want: &[(u16, &[usize])],
) -> Vec<String> {
    let all = lines_of(t, recs);
    let mut found = Vec::new();
    for &uid in uids {
        let lines = of(uid, &all);
        let at = want
            .iter()
            .find(|(u, _)| *u == uid)
            .map_or(&[][..], |(_, at)| *at);
        assert_eq!(lines.len(), at.len(), "{uid}: {lines:?}");
        for (line, &i) in lines.iter().zip(at) {
            let head = format!("FAIL TOR-TXCAP-{uid:03} {} ", place_of(recs, i));
            assert!(line.starts_with(&head), "{uid}: {lines:?}");
            assert!(!line.contains("not judged"), "{uid}: {lines:?}");
        }
        found.extend(lines);
    }
    found
}

/// Sets the IPv4 header checksum of frame `data` right for its 20 header bytes.
pub(super) fn fix_checksum(data: &mut [u8]) {
    data[24..26].fill(0);
    let c = testkit::checksum(&data[14..34]);
    data[24..26].copy_from_slice(&c.to_be_bytes());
}

/// The records of two periods of the sample run with frame `i` changed by `change`, its IPv4
/// checksum then set right.
pub(super) fn changed(t: &Table, i: usize, change: impl FnOnce(&mut Vec<u8>)) -> Vec<Rec> {
    let mut recs = valid(t, 2);
    change(&mut recs[i].data);
    fix_checksum(&mut recs[i].data);
    recs
}

/// [`changed`] with the 16 bits at byte `at` of record `i` set to `v`.
pub(super) fn with_u16(t: &Table, i: usize, at: usize, v: u16) -> Vec<Rec> {
    changed(t, i, |d| d[at..][..2].copy_from_slice(&v.to_be_bytes()))
}

/// The identification of frame `data`.
pub(super) fn id_of(data: &[u8]) -> u16 {
    u16::from_be_bytes([data[ID_AT], data[ID_AT + 1]])
}

/// `recs` without record `i`.
pub(super) fn without(mut recs: Vec<Rec>, i: usize) -> Vec<Rec> {
    recs.remove(i);
    recs
}

/// `recs` with a copy of record `i` at `shift_ns` from it, its identification `id`, put before
/// record `i` (a shift below 0) or after it.
#[expect(
    clippy::arithmetic_side_effects,
    reason = "test arithmetic on a record index and a stamp"
)]
pub(super) fn with_copy(mut recs: Vec<Rec>, i: usize, shift_ns: i64, id: u16) -> Vec<Rec> {
    let mut copy = recs[i].clone();
    copy.stamp_ns += shift_ns;
    copy.data[ID_AT..][..2].copy_from_slice(&id.to_be_bytes());
    fix_checksum(&mut copy.data);
    let at = if shift_ns < 0 { i } else { i + 1 };
    recs.insert(at, copy);
    recs
}

/// The place of record `i` (from 0) of `recs` in a file of us stamps.
pub(super) fn place_of(recs: &[Rec], i: usize) -> Place {
    let file = testkit::capture_file(recs, false);
    let c = pcapng::decode(&file).unwrap();
    Place::frame(c.resolution, &c.records[i])
}

#[test]
fn tor_txcap_030_a_valid_run_gives_no_line() {
    let t = testkit::sample();
    let out = outcome_of(check_030, &t, &valid(&t, 3));
    assert_eq!(out, Outcome::default());
}

#[test]
fn tor_txcap_030_a_frame_with_the_address_of_network_b_fails_at_its_record_and_stamp() {
    let t = testkit::sample();
    // Frame 3, the first fragment of VL 19 in the first period: 1 s + 3 ms, us stamps.
    let mut recs = valid(&t, 2);
    recs[2].data[6..12].copy_from_slice(&[2, 0, 0, 1, 2, 0x40]);
    let out = outcome_of(check_030, &t, &recs);
    let places: Vec<Place> = out.failures.iter().map(|f| f.place).collect();
    assert_eq!(places, [place_of(&recs, 2)]);
    assert_eq!(out.blocked_by, None);
    let all = lines_of(&t, &recs);
    let lines = of(30, &all);
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(
        lines[0].starts_with("FAIL TOR-TXCAP-030 frame 3 1.003000 "),
        "{lines:?}"
    );
    assert!(lines[0].contains("02:00:00:01:02:40"), "{lines:?}");
    // The frame keeps its place among the others: no other check of the frames fails.
    assert_eq!(all, [lines[0].clone(), "FAIL".to_owned()]);
}

#[test]
fn tor_txcap_030_a_record_of_another_source_or_without_one_is_no_failure() {
    let t = testkit::sample();
    let mut recs = valid(&t, 2);
    let mut other_es = recs[0].clone();
    other_es.data[6..12].copy_from_slice(&[2, 0, 0, 9, 9, 0x20]);
    let mut short = recs[0].clone();
    short.data.truncate(11);
    recs.splice(1..1, [other_es, short]);
    assert_eq!(lines_of(&t, &recs), ["PASS"]);
}
