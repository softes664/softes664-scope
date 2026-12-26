// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! 036, 037 and 038 on runs of the test kit, each with one change, and the lines 043 has or has
//! not on the same runs. More of 038 is in `sub_vls`.
//!
//! In the sample run the records are, per period: VL 17 (index 0 of the table, one frame, port 0
//! of `max_msg` 40), VL 18 (index 1, one frame), the two fragments of VL 19 (index 2, lmax 200:
//! F = 160; port 2 of `max_msg` 200: fragments of 160 and 48 bytes, offsets 0 and 20). [`big`]
//! makes them fragments of 1472 and 536 bytes (offsets 0 and 184), [`three`] a message of three
//! fragments over one and a half periods.

use scope_decode::table::DST_UNICAST;

use super::*;
use crate::checks::testkit::{MF, rec};

/// The four checks of this file, in UID order.
const FOUR: [u16; 4] = [36, 37, 38, 43];

/// The place of the flags and fragment offset.
const FLAGS_AT: usize = 20;

/// The fragment offset of the second fragment of VL 19 in the sample run (160 bytes).
const SECOND_OFFSET: u16 = 20;

/// The sample table with the port of VL 19 of `max_msg` 400: three fragments of 160, 160 and 88
/// bytes (offsets 0, 20, 40) per message, two sent per period.
fn three() -> Table {
    let mut t = testkit::sample();
    t.ports[2].max_msg = 400;
    t
}

/// The lines of each of [`FOUR`] on table `t` and `recs`.
fn four_in(t: &Table, recs: &[Rec]) -> [Vec<String>; 4] {
    let lines = lines_of(t, recs);
    FOUR.map(|uid| of(uid, &lines))
}

/// Asserts that on table `t` and `recs` each of [`FOUR`] has one judging line at each
/// record `want` gives for it, in record order, and no other line; gives all the lines.
fn only_at(t: &Table, recs: &[Rec], want: &[(u16, &[usize])]) -> Vec<String> {
    judged_only_at(&FOUR, t, recs, want)
}

/// The records of two periods of the run of `t` with the first message of port `port` (record
/// `i` on) sent as the frames `parts` give: the bytes `from..to` of its datagram with the flags
/// and offset field, its identification and SNs kept.
fn refragmented(t: &Table, port: usize, i: usize, parts: &[(usize, usize, u16)]) -> Vec<Rec> {
    let mut recs = valid(t, 2);
    let d = testkit::datagram(t, port, 0);
    for (k, &(from, to, flags)) in parts.iter().enumerate() {
        let old = &recs[i + k].data;
        let (id, sn) = (id_of(old), old[old.len() - 1]);
        let new = testkit::frame(t, port, &d[from..to], id, flags, sn);
        recs[i + k] = rec(recs[i + k].stamp_ns, &new);
    }
    recs
}

#[test]
fn a_valid_run_gives_no_line_of_the_four() {
    for t in [testkit::sample(), big(), three()] {
        for lines in four_in(&t, &valid(&t, 3)) {
            assert_eq!(lines, Vec::<String>::new());
        }
    }
}

/// The records of the fragments `parts` of VL 19 of `t`, 1 ms apart: of each its identification,
/// the bytes `from..to` of its datagram and whether more fragments follow.
fn sent(t: &Table, parts: &[(u16, usize, usize, bool)]) -> Vec<Rec> {
    let frame = |(sn, &(id, from, to, more)): (u8, &(u16, usize, usize, bool))| {
        let flags = testkit::flags(from, more);
        testkit::frame(t, VL19, &vec![0; to - from], id, flags, sn)
    };
    testkit::every_ms((0..).zip(parts).map(frame))
}

/// The indices of `parts` ([`sent`]) at which `check` fails, no pause between them.
fn failing(check: CheckFn, parts: &[(u16, usize, usize, bool)]) -> Vec<usize> {
    let t = testkit::sample();
    failing_over(check, &t, &sent(&t, parts), &[])
}

#[test]
fn tor_txcap_036_a_fragment_starts_at_the_end_of_the_one_before_it_or_after() {
    for (from, want) in [(160, &[][..]), (152, &[1]), (168, &[]), (8, &[1])] {
        let parts = [(7, 0, 160, true), (7, from, 208, false)];
        assert_eq!(failing(check_036, &parts), want, "{from}");
    }
}

#[test]
fn tor_txcap_036_the_text_names_the_end_and_the_fragment_before() {
    let t = testkit::sample();
    let recs = sent(&t, &[(7, 0, 160, true), (7, 152, 164, true)]);
    let [l36, ..] = four_in(&t, &recs);
    assert_eq!(l36.len(), 1, "{l36:?}");
    // Both rules are broken at the frame: one line.
    for want in [
        "byte 152",
        "byte 160",
        "frame 1",
        "12 bytes",
        "multiple of 8",
    ] {
        assert!(l36[0].contains(want), "{want}: {l36:?}");
    }
}

#[test]
fn tor_txcap_036_the_data_with_more_fragments_set_are_a_multiple_of_8_above_0() {
    for len in 0..=32 {
        let want: &[usize] = if [8, 16, 24, 32].contains(&len) {
            &[]
        } else {
            &[0]
        };
        assert_eq!(failing(check_036, &[(7, 0, len, true)]), want, "{len}");
        assert_eq!(failing(check_036, &[(7, 0, len, false)]), [], "{len}");
    }
}

#[test]
fn tor_txcap_036_after_a_step_back_a_fragment_is_judged_by_the_one_before_it() {
    let parts = [
        (7, 0, 160, true),
        (7, 80, 120, true),
        (7, 120, 160, true),
        (7, 160, 208, false),
    ];
    assert_eq!(failing(check_036, &parts), [1]);
}

#[test]
fn tor_txcap_036_a_fragment_of_another_datagram_between_two_is_no_step_back() {
    let parts = [
        (7, 0, 160, true),
        (8, 0, 80, true),
        (7, 160, 208, false),
        (8, 72, 208, false),
    ];
    assert_eq!(failing(check_036, &parts), [3]);
}

#[test]
fn tor_txcap_036_a_non_last_fragment_below_the_mtu_passes() {
    let t = big();
    let recs = refragmented(&t, 2, VL19, &[(0, 1464, MF), (1464, 2008, 183)]);
    only_at(&t, &recs, &[]);
}

#[test]
fn tor_txcap_036_a_first_fragment_of_ip_total_length_1500_fails_the_overlap_at_the_second() {
    let t = big();
    let recs = refragmented(&t, 2, VL19, &[(0, 1480, MF)]);
    assert_eq!(recs[VL19].data.len(), 14 + 1501);
    let lines = only_at(&t, &recs, &[(36, &[VL19_SECOND])]);
    assert!(lines[0].contains("byte 1472"), "{lines:?}");
    assert!(lines[0].contains("byte 1480"), "{lines:?}");
}

#[test]
fn tor_txcap_037_an_identification_is_free_after_the_last_fragment() {
    let whole = [(7, 0, 160, true), (7, 160, 208, false)];
    assert_eq!(failing(check_037, &[whole, whole].concat()), []);
    let one = [(7, 0, 48, false)];
    assert_eq!(failing(check_037, &[one; 3].concat()), []);
}

#[test]
fn tor_txcap_037_an_identification_in_progress_fails_at_the_frame_that_takes_it() {
    // The last fragment has not come; then the first fragment sent twice.
    let cut = [(7, 0, 160, true), (7, 0, 48, false)];
    assert_eq!(failing(check_037, &cut), [1]);
    let twice = [(7, 0, 160, true), (7, 0, 160, true), (7, 160, 208, false)];
    assert_eq!(failing(check_037, &twice), [1]);
    // Without its first fragment a datagram is in progress too.
    let tail = [(7, 160, 200, true), (7, 0, 160, true), (7, 0, 160, true)];
    assert_eq!(failing(check_037, &tail), [1, 2]);
    // Another identification does not concern it.
    assert_eq!(failing(check_037, &[cut[0], (8, 0, 48, false)]), []);
}

#[test]
fn tor_txcap_037_the_text_names_the_identification_and_the_last_fragment_before() {
    let t = testkit::sample();
    let parts = [
        (0x1ab, 0, 80, true),
        (0x1ab, 80, 160, true),
        (0x1ab, 0, 80, true),
    ];
    let [_, l37, ..] = four_in(&t, &sent(&t, &parts));
    assert_eq!(l37.len(), 1, "{l37:?}");
    for want in ["0x01ab", "VL 19", "frame 2 "] {
        assert!(l37[0].contains(want), "{want}: {l37:?}");
    }
}

#[test]
fn tor_txcap_037_a_pause_with_an_entry_of_the_vl_frees_the_identification() {
    let t = testkit::sample();
    let recs = sent(&t, &[(7, 0, 160, true), (7, 0, 160, true)]);
    // The first frame on the entry of VL 17; the next entries are of VL 18, 19 and 19.
    for (size, want) in [(0, &[1][..]), (1, &[1]), (2, &[]), (3, &[]), (6, &[])] {
        let failing = failing_over(check_037, &t, &recs, &[(1, size)]);
        assert_eq!(failing, want, "{size}");
    }
}

#[test]
fn tor_txcap_037_the_same_identification_on_two_vls_passes() {
    let t = testkit::sample();
    let id = id_of(&valid(&t, 2)[VL17].data);
    only_at(&t, &with_u16(&t, VL18, ID_AT, id), &[]);
}

#[test]
fn tor_txcap_037_a_message_of_one_frame_sent_twice_passes() {
    let t = testkit::sample();
    let recs = valid(&t, 2);
    let id = id_of(&recs[VL17].data);
    only_at(&t, &with_copy(recs, VL17, 500_000, id), &[]);
}

#[test]
fn tor_txcap_007_frames_in_no_datagram_leave_036_and_037_without_a_line() {
    let t = testkit::sample();
    let whole = valid(&t, 2);
    // Two in a row between the two fragments of VL 19, then before the first.
    for at in [VL19_SECOND, VL19] {
        for len in [12, 14, 17, 18, 20, 22, 33, 34, 59] {
            let mut recs = whole.clone();
            for _ in 0..2 {
                let mut short = recs[at - 1].clone();
                short.data = whole[VL19].data[..len].to_vec();
                short.stamp_ns += 100_000;
                recs.insert(at, short);
            }
            let [l36, l37, ..] = four_in(&t, &recs);
            assert_eq!([l36, l37], [Vec::<String>::new(), Vec::new()], "{at} {len}");
        }
    }
}

#[test]
fn the_offset_185_of_the_second_fragment_fails_038_and_043_at_it() {
    let t = big();
    let recs = with_u16(&t, VL19_SECOND, FLAGS_AT, 185);
    let at: &[usize] = &[VL19_SECOND];
    let lines = only_at(&t, &recs, &[(38, at), (43, at)]);
    for (line, bytes) in lines.iter().zip([["1480", "1472"], ["2016", "2008"]]) {
        assert!(bytes.iter().all(|b| line.contains(b)), "{lines:?}");
    }
}

#[test]
fn a_valid_tail_passes() {
    // One frame: the second fragment of the sample's first message on VL 19.
    let t = testkit::sample();
    only_at(&t, &without(valid(&t, 2), VL19), &[]);
    // Two frames: the second and third fragments of the first message of `three`.
    let t = three();
    only_at(&t, &without(valid(&t, 3), VL19), &[]);
}

#[test]
fn a_tail_with_more_fragments_set_fails_038_at_the_next_frame_of_the_vl() {
    let t = testkit::sample();
    let mut recs = without(valid(&t, 2), VL19);
    recs[VL19].data[FLAGS_AT..][..2].copy_from_slice(&(MF | SECOND_OFFSET).to_be_bytes());
    fix_checksum(&mut recs[VL19].data);
    // After it VL 17 and VL 18, then the first fragment of the next message.
    let lines = only_at(&t, &recs, &[(38, &[VL19 + 3])]);
    assert!(lines[0].contains("more fragments set"), "{lines:?}");
}

#[test]
fn a_tail_of_another_source_fails_034_and_043() {
    let t = testkit::sample();
    let mut recs = without(valid(&t, 2), VL19);
    recs[VL19].data[26..30].copy_from_slice(&[10, 1, 2, 4]);
    fix_checksum(&mut recs[VL19].data);
    only_at(&t, &recs, &[(43, &[VL19])]);
    let l34 = of(34, &lines_of(&t, &recs));
    assert_eq!(l34.len(), 1, "{l34:?}");
}

#[test]
fn two_tail_frames_of_two_identifications_fail_038_at_the_second() {
    let t = three();
    // Without the first fragment: the second fragment at 2, the third at 5 (after VL 17 and 18).
    let mut recs = without(valid(&t, 3), VL19);
    let id = id_of(&recs[5].data);
    recs[5].data[ID_AT..][..2].copy_from_slice(&(id + 7).to_be_bytes());
    fix_checksum(&mut recs[5].data);
    let lines = only_at(&t, &recs, &[(38, &[5])]);
    assert!(lines[0].contains("another datagram"), "{lines:?}");
}

#[test]
fn two_tail_frames_each_without_more_fragments_fail_038_at_the_second() {
    let t = testkit::sample();
    let recs = without(valid(&t, 2), VL19);
    let recs = with_copy(recs, VL19, -1_000_000, 0xffff);
    let lines = only_at(&t, &recs, &[(38, &[VL19 + 1])]);
    assert!(!lines[0].contains("more fragments set"), "{lines:?}");
}

#[test]
fn a_message_cut_by_the_end_of_the_capture_passes() {
    let t = testkit::sample();
    let mut recs = valid(&t, 2);
    recs.pop();
    only_at(&t, &recs, &[]);
    let t = three();
    for periods in [1, 2] {
        only_at(&t, &valid(&t, periods), &[]);
    }
}

#[test]
fn a_message_without_its_last_fragment_fails_038_at_the_next_frame_of_the_vl() {
    let t = testkit::sample();
    let recs = without(valid(&t, 2), VL19_SECOND);
    only_at(&t, &recs, &[(38, &[VL19_SECOND + 2])]);
}

#[test]
fn a_first_fragment_cut_before_byte_22_fails_038_at_the_second_and_blocks_nothing() {
    let t = testkit::sample();
    let mut recs = valid(&t, 2);
    recs[VL19].data.truncate(20);
    only_at(&t, &recs, &[(38, &[VL19_SECOND])]);
}

#[test]
fn a_vl_whose_only_frame_is_the_middle_of_a_message_passes_038() {
    // The message is cut by the capture at both ends: a tail, and the last message of its VL.
    let t = three();
    only_at(&t, &without(valid(&t, 1), VL19), &[]);
}

#[test]
fn a_leading_tail_of_the_second_port_passes_038_and_043() {
    let t = two_sizes_on_vl19();
    // The message of port 2 and the first fragment of port 5's left out: the capture's VL 19
    // begins with the tail of port 5, which ends at byte 308 = 8 + 300.
    let recs = without(without(without(valid(&t, 2), 6), 3), 2);
    only_at(&t, &recs, &[]);
}

/// Verifies TOR-TXCAP-034, 038.
#[test]
fn a_last_fragment_of_another_port_after_a_gap_is_of_another_datagram() {
    // Port 5 unicast to 10.3.4.5, port 2 multicast: the ports of VL 19 differ in their
    // destination address and in max_msg (300 and 200).
    let mut t = two_sizes_on_vl19();
    t.ports[5].dst_kind = DST_UNICAST;
    t.ports[5].dst_user_id = 0x0304;
    t.ports[5].dst_partition = 5;
    // A gap from port 2's first fragment (record 2) to port 5's last (record 7), now record 3.
    let recs: Vec<Rec> = valid(&t, 2)
        .into_iter()
        .enumerate()
        .filter_map(|(i, r)| (!(3..=6).contains(&i)).then_some(r))
        .collect();
    // Its addresses are port 5's, whose max_msg allows its end: only the last part of the
    // datagram before it is missing.
    judged_only_at(&[34, 36, 37, 38, 43], &t, &recs, &[(38, &[3])]);
}
