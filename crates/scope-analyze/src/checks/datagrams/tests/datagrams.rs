// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Which frames are fragments, and when a datagram begins and ends.
//!
//! The TX entries of network A in the sample table are, per period, those of VL 17, 18, 19 and 19
//! (index 0, 1, 2, 2); a VL has one port of its index. The first frame lies on the entry of VL 17.

use scope_decode::table::Table;

use super::super::{Datagrams, Member, Part};
use super::{VL17, VL18, VL19, datagrams_of};
use crate::checks::testkit::{self, IPV6};

/// A fragment to send: VL, identification, first byte and end in its datagram, more fragments.
type Sent = (usize, u16, usize, usize, bool);

/// The frame of `fragment` on table `t`, its data all 0.
fn frame(t: &Table, (vl, id, from, to, more): Sent) -> Vec<u8> {
    let flags = testkit::flags(from, more);
    testkit::frame(t, vl, &vec![0; to - from], id, flags, 0)
}

/// The datagrams of `frames` in the sample table, as [`datagrams_of`].
fn of_frames(frames: &[Vec<u8>], pauses: &[(usize, u64)]) -> Datagrams {
    datagrams_of(&testkit::sample(), frames, pauses)
}

/// The datagrams of the fragments `sent`, as [`of_frames`].
fn of(sent: &[Sent], pauses: &[(usize, u64)]) -> Datagrams {
    let t = testkit::sample();
    let frames: Vec<Vec<u8>> = sent.iter().map(|&s| frame(&t, s)).collect();
    of_frames(&frames, pauses)
}

/// The frames of each datagram and the datagram in progress it repeats. Every fragment knows its
/// datagram, and no other frame has one.
fn shape(found: &Datagrams) -> Vec<(&[usize], Option<usize>)> {
    for (i, member) in found.members.iter().enumerate() {
        let holds = found.list.iter().position(|d| d.frames.contains(&i));
        assert_eq!(member.map(|m| m.datagram), holds, "frame {i}");
    }
    let list = found.list.iter();
    list.map(|d| (&d.frames[..], d.repeats)).collect()
}

/// A change of a frame.
type Change = fn(&mut Vec<u8>);

/// What makes a frame of 48 data bytes no fragment, each condition broken alone.
const BREAKS: [(&str, Change); 9] = [
    ("version", |d| d[14] = 0x55),
    ("header length 4", |d| d[14] = 0x44),
    ("header length 6", |d| d[14] = 0x46),
    ("protocol", |d| d[23] = 6),
    ("total length 19", |d| {
        d[16..18].copy_from_slice(&[0, 19]);
        d.truncate(60);
    }),
    ("one byte more", |d| d.push(0)),
    ("one byte less", |d| d.truncate(82)),
    ("no VL", |d| d[12..14].copy_from_slice(&IPV6)),
    ("no identification", |d| d.truncate(18)),
];

#[test]
fn tor_txcap_036_a_frame_that_breaks_a_condition_is_in_no_datagram() {
    let t = testkit::sample();
    let whole = frame(&t, (VL17, 7, 0, 48, false));
    assert_eq!(whole.len(), 83);
    let alone: (&[usize], _) = (&[0], None);
    assert_eq!(
        shape(&of_frames(std::slice::from_ref(&whole), &[])),
        [alone]
    );
    for (name, change) in BREAKS {
        let mut data = whole.clone();
        change(&mut data);
        assert_eq!(shape(&of_frames(&[data], &[])), [], "{name}");
    }
}

#[test]
fn tor_txcap_036_the_other_fields_are_no_condition() {
    let t = testkit::sample();
    let changes: [(&str, Change); 7] = [
        ("TOS", |d| d[15] ^= 0xff),
        ("TTL", |d| d[22] ^= 0xff),
        ("reserved flag", |d| d[20] |= 0x80),
        ("DF", |d| d[20] |= 0x40),
        ("checksum", |d| d[24] ^= 0xff),
        ("source", |d| d[29] ^= 0xff),
        ("SN", |d| d[82] ^= 0xff),
    ];
    for (name, change) in changes {
        let mut data = frame(&t, (VL17, 7, 0, 48, false));
        change(&mut data);
        let alone: (&[usize], _) = (&[0], None);
        assert_eq!(shape(&of_frames(&[data], &[])), [alone], "{name}");
    }
}

#[test]
fn tor_txcap_036_a_fragment_holds_the_bytes_from_its_offset_by_its_total_length() {
    // Total lengths 20, 21 and 45 to 47 around the padding, one above 1499, the largest offset.
    for (from, to, more) in [
        (0, 0, false),
        (0, 1, true),
        (160, 185, false),
        (160, 186, true),
        (160, 187, false),
        (8, 2008, true),
        (65_528, 65_530, false),
    ] {
        let found = of(&[(VL19, 7, from, to, more)], &[]);
        let part = Part {
            start: from,
            end: to,
            more,
        };
        assert_eq!(
            found.members,
            [Some(Member {
                datagram: 0,
                part,
                before: None
            })]
        );
        assert_eq!((found.part(0), found.list[0].vl), (Some(part), VL19));
        assert_eq!(part.len(), to - from);
    }
}

#[test]
fn tor_txcap_036_two_datagrams_of_a_vl_interleave() {
    let found = of(
        &[
            (VL19, 7, 0, 160, true),
            (VL19, 8, 0, 80, true),
            (VL19, 7, 160, 208, false),
            (VL19, 8, 80, 160, true),
            (VL19, 8, 160, 208, false),
        ],
        &[],
    );
    assert_eq!(shape(&found), [(&[0, 2][..], None), (&[1, 3, 4], None)]);
    let before: Vec<_> = (0..6).map(|i| found.end_before(i)).collect();
    let want = [
        None,
        None,
        Some((0, 160)),
        Some((1, 80)),
        Some((3, 160)),
        None,
    ];
    assert_eq!(before, want);
}

#[test]
fn tor_txcap_036_the_vl_and_both_addresses_part_the_datagrams() {
    let t = testkit::sample();
    let first = frame(&t, (VL17, 7, 0, 160, true));
    let next = frame(&t, (VL17, 7, 160, 208, false));
    let together: (&[usize], _) = (&[0, 1], None);
    assert_eq!(
        shape(&of_frames(&[first.clone(), next.clone()], &[])),
        [together]
    );
    // The destination MAC of VL 18, then the last byte of either address.
    assert_eq!((next[5], t.vls[VL18].vl_id), (17, 18));
    for (at, byte) in [(5, 18), (29, 9), (33, 9), (19, 8)] {
        let mut other = next.clone();
        other[at] = byte;
        let found = of_frames(&[first.clone(), other], &[]);
        assert_eq!(shape(&found), [(&[0][..], None), (&[1], None)], "{at}");
    }
}

/// The frames of `sent` in the sample table with frame `i` changed by `change`.
fn with_broken(sent: &[Sent], i: usize, change: Change) -> Vec<Vec<u8>> {
    let t = testkit::sample();
    let mut frames: Vec<Vec<u8>> = sent.iter().map(|&s| frame(&t, s)).collect();
    change(&mut frames[i]);
    frames
}

#[test]
fn tor_txcap_037_a_frame_in_no_datagram_does_not_begin_one() {
    let sent = [
        (VL17, 7, 0, 160, true),
        (VL17, 7, 0, 48, true),
        (VL17, 7, 160, 208, false),
    ];
    assert_eq!(
        shape(&of(&sent, &[])),
        [(&[0][..], None), (&[1, 2], Some(0))]
    );
    for (name, change) in BREAKS {
        let found = of_frames(&with_broken(&sent, 1, change), &[]);
        assert_eq!(shape(&found), [(&[0, 2][..], None)], "{name}");
    }
}

#[test]
fn tor_txcap_037_a_frame_in_no_datagram_does_not_end_one() {
    let sent = [
        (VL17, 7, 0, 160, true),
        (VL17, 7, 160, 208, false),
        (VL17, 7, 0, 160, true),
    ];
    assert_eq!(shape(&of(&sent, &[])), [(&[0, 1][..], None), (&[2], None)]);
    for (name, change) in BREAKS {
        let found = of_frames(&with_broken(&sent, 1, change), &[]);
        let want = [(&[0][..], None), (&[2], Some(0))];
        assert_eq!(shape(&found), want, "{name}");
    }
}

#[test]
fn tor_txcap_037_two_frames_that_end_early_leave_the_datagrams_around_them() {
    let t = testkit::sample();
    let first = frame(&t, (VL17, 7, 0, 160, true));
    let last = frame(&t, (VL17, 7, 160, 208, false));
    for len in [12, 14, 17] {
        let short = first[..len].to_vec();
        let whole = [first.clone(), last.clone()];
        let twice = [short.clone(), short];
        let inside = [&whole[..1], &twice, &whole[1..]].concat();
        assert_eq!(shape(&of_frames(&inside, &[])), [(&[0, 3][..], None)]);
        let between = [&whole[..], &twice, &whole].concat();
        let want = [(&[0, 1][..], None), (&[4, 5], None)];
        assert_eq!(shape(&of_frames(&between, &[])), want);
    }
}

#[test]
fn tor_txcap_037_the_fragment_with_more_fragments_clear_ends_a_datagram() {
    let whole = [(VL19, 7, 0, 160, true), (VL19, 7, 160, 208, false)];
    let again = [&whole[..], &whole].concat();
    let want = [(&[0, 1][..], None), (&[2, 3], None)];
    assert_eq!(shape(&of(&again, &[])), want);
    // A later fragment begins the next one too.
    let later = [whole[0], whole[1], (VL19, 7, 208, 216, false)];
    let want = [(&[0, 1][..], None), (&[2], None)];
    assert_eq!(shape(&of(&later, &[])), want);
}

#[test]
fn tor_txcap_037_a_fragment_of_offset_0_ends_the_datagram_in_progress() {
    let sent = [
        (VL19, 7, 0, 160, true),
        (VL19, 7, 160, 200, true),
        (VL19, 7, 0, 160, true),
        (VL19, 7, 160, 208, false),
        (VL19, 7, 0, 160, true),
    ];
    let want = [(&[0, 1][..], None), (&[2, 3], Some(0)), (&[4], None)];
    assert_eq!(shape(&of(&sent, &[])), want);
}

#[test]
fn tor_txcap_037_a_pause_with_an_entry_of_the_vl_ends_a_datagram() {
    let sent = [(VL19, 7, 0, 160, true), (VL19, 7, 160, 208, false)];
    // After the entry of VL 17 come those of VL 18, 19, 19, 17 and 18.
    for (size, ended) in [(0, false), (1, false), (2, true), (3, true), (4, true)] {
        let found = of(&sent, &[(1, size)]);
        let list: Vec<&[usize]> = shape(&found).iter().map(|d| d.0).collect();
        let want: &[&[usize]] = if ended { &[&[0], &[1]] } else { &[&[0, 1]] };
        assert_eq!(list, want, "{size}");
    }
    // Of VL 17 the next entry is the fourth.
    for (size, ended) in [(3, false), (4, true)] {
        let found = of(&sent.map(|s| (VL17, s.1, s.2, s.3, s.4)), &[(1, size)]);
        assert_eq!(found.list.len(), 1 + usize::from(ended), "{size}");
    }
}

#[test]
fn tor_txcap_037_the_pauses_between_two_fragments_only_count_for_them() {
    // The frames lie on the positions 0, 8, 10 and 11. Two entries of VL 19 are lost before its
    // first fragment, one of VL 18 between the first two, none between the last two.
    let sent = [
        (VL17, 5, 0, 48, false),
        (VL19, 7, 0, 160, true),
        (VL19, 7, 160, 168, true),
        (VL19, 7, 168, 208, false),
    ];
    let want = [(&[0][..], None), (&[1, 2, 3], None)];
    assert_eq!(shape(&of(&sent, &[(1, 7), (2, 1), (3, 0)])), want);
    // With an entry of VL 19 lost before the last fragment that one begins another datagram.
    let want = [(&[0][..], None), (&[1, 2], None), (&[3], None)];
    assert_eq!(shape(&of(&sent, &[(1, 7), (2, 1), (3, 1)])), want);
}

/// Whether each datagram of `sent` is complete, `pauses` as in [`of_frames`].
fn complete(sent: &[Sent], pauses: &[(usize, u64)]) -> Vec<bool> {
    of(sent, pauses).list.iter().map(|d| d.complete).collect()
}

#[test]
fn tor_txcap_038_a_datagram_from_offset_0_to_more_fragments_clear_is_complete() {
    let three = [
        (VL19, 7, 0, 80, true),
        (VL19, 7, 80, 160, true),
        (VL19, 7, 160, 208, false),
    ];
    assert_eq!(complete(&[(VL17, 7, 0, 48, false)], &[]), [true]);
    assert_eq!(complete(&[(VL17, 7, 0, 0, false)], &[]), [true]);
    assert_eq!(complete(&three, &[]), [true]);
    // Without the first, the second, the last part, or alone.
    assert_eq!(complete(&three[1..], &[]), [false]);
    assert_eq!(complete(&[three[0], three[2]], &[]), [false]);
    assert_eq!(complete(&three[..2], &[]), [false]);
    for part in [three[0], three[1], three[2]] {
        assert_eq!(complete(&[part], &[]), [false], "{part:?}");
    }
    // Cut in two by a pause with entries of its VL, not by one without.
    assert_eq!(complete(&three, &[(2, 4)]), [false, false]);
    assert_eq!(complete(&three, &[(1, 1)]), [true]);
}

#[test]
fn tor_txcap_038_an_overlap_leaves_a_datagram_complete_and_a_hole_after_a_step_back_does_not() {
    let back = [(VL19, 7, 0, 160, true), (VL19, 7, 80, 120, true)];
    let ended = |from| complete(&[back[0], back[1], (VL19, 7, from, 208, false)], &[]);
    assert_eq!(ended(112), [true]);
    assert_eq!(ended(120), [true]);
    // The fragment before it ends at byte 120, though byte 160 was reached.
    assert_eq!(ended(128), [false]);
}

#[test]
fn tor_txcap_043_the_udp_ports_are_the_first_4_bytes_of_the_ip_data() {
    let t = testkit::sample();
    let data = testkit::frame(&t, VL17, &[0x03, 0xe9, 0x07, 0xd1], 7, 0, 0);
    let of_len = |end| {
        let part = Part {
            start: 0,
            end,
            more: false,
        };
        part.udp_ports(&data)
    };
    assert_eq!(of_len(4), Some((1001, 2001)));
    assert_eq!(of_len(8), Some((1001, 2001)));
    // The frame holds the bytes after 3 too, as padding.
    assert_eq!((of_len(3), of_len(0)), (None, None));
}

/// Verifies TOR-TXCAP-036, 037.
#[test]
fn a_capture_without_a_placed_frame_has_no_datagram() {
    let file = testkit::marked_file(&[], &[]);
    testkit::with_inputs(&testkit::sample(), &file, |i| {
        assert_eq!(shape(&i.datagrams), []);
        assert_eq!(
            (i.datagrams.part(0), i.datagrams.end_before(0)),
            (None, None)
        );
    });
}
