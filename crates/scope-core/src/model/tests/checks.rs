// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
use super::*;
use crate::frame::SRC_NET_AT;

/// The frame checks' warnings of `run`: `(channel, frame, kind)`.
pub(super) fn check_warnings(run: &Run) -> Vec<(usize, u32, WarningKind)> {
    run.warnings
        .iter()
        .filter(|w| w.kind.is_frame_check())
        .map(|w| (w.channel.unwrap(), w.frame.unwrap(), w.kind))
        .collect()
}

/// The frame checks' warnings of the one frame `bytes`, parsed as VL data on a port set as A,
/// without a table.
fn of_frame(bytes: &[u8]) -> Vec<WarningKind> {
    let mut raw = RawChannel::new("eth0", Some(Net::A));
    raw.push(0, bytes);
    let run = Run::build(meta(), None, vec![raw]);
    assert_eq!(run.channels[0].frames[0].kind, FrameKind::Data);
    check_warnings(&run).into_iter().map(|(.., k)| k).collect()
}

/// Sets the IPv4 total length of `frame`, and its header checksum again.
pub(super) fn set_total(frame: &mut [u8], total: u16) {
    frame[16..18].copy_from_slice(&total.to_be_bytes());
    set_ip_checksum(frame);
}

/// A valid frame of VL 16 on A with `len` captured bytes, all of them used.
pub(super) fn frame_of(len: usize) -> Vec<u8> {
    let mut f = frame(0x10, SRC_NET_A, 7);
    f.resize(len - 1, 0xAA);
    f.push(7);
    set_total(&mut f, u16::try_from(len - 15).unwrap());
    f
}

/// [`frame_of`] `len` bytes with the IPv4 total length `total`.
fn with_total(len: usize, total: u16) -> Vec<u8> {
    let mut f = frame_of(len);
    set_total(&mut f, total);
    f
}

/// A valid 60-byte frame with 4 bytes of IPv4 options (no operation) in a header of 6 words.
fn with_options() -> Vec<u8> {
    let mut f = frame_of(60);
    f[14] = 0x46;
    f[34..38].fill(1);
    set_ip_checksum_of(&mut f, 24);
    f
}

#[test]
fn a_frame_under_64_bytes_with_its_fcs_is_short() {
    assert_eq!(of_frame(&frame_of(59)), [WarningKind::FrameShort]);
    assert_eq!(of_frame(&frame_of(60)), []);
    assert_eq!(of_frame(&frame_of(1514)), []);
}

#[test]
fn a_wrong_constant_byte_of_the_source_mac_is_warned() {
    for (at, value) in [(6, 0x00), (6, 0x03), (7, 0x55), (7, 0x01), (8, 0x80)] {
        let mut f = frame_of(60);
        f[at] = value;
        let mac = f[6..12].try_into().unwrap();
        assert_eq!(
            of_frame(&f),
            [WarningKind::SourceMac { mac }],
            "byte {at} = {value:#04x}"
        );
    }
}

#[test]
fn a_low_bit_of_the_last_source_mac_byte_is_warned() {
    for bit in 0..5 {
        let mut f = frame_of(60);
        f[SRC_NET_AT] |= 1 << bit;
        let mac = [0x02, 0, 0, 0x01, 0x02, 0x20 | 1 << bit];
        assert_eq!(of_frame(&f), [WarningKind::SourceMac { mac }], "bit {bit}");
    }
}

#[test]
fn a_header_checksum_off_by_one_is_warned_with_the_right_one() {
    let good = frame_of(60);
    let expected = u16::from_be_bytes([good[24], good[25]]);
    assert_eq!(expected, 0xB9BA, "by hand, as of the test frames");
    for found in [expected + 1, expected - 1, 0] {
        let mut f = good.clone();
        f[24..26].copy_from_slice(&found.to_be_bytes());
        assert_eq!(of_frame(&f), [WarningKind::IpChecksum { found, expected }]);
    }
}

#[test]
fn the_checksum_covers_ipv4_options() {
    let good = with_options();
    assert_eq!(of_frame(&good), []);
    let expected = u16::from_be_bytes([good[24], good[25]]);
    // a wrong option byte, outside the first 20 bytes of the header
    let mut f = good;
    f[37] = 0;
    let found = expected;
    let expected = expected + 1;
    assert_eq!(of_frame(&f), [WarningKind::IpChecksum { found, expected }]);
}

#[test]
fn a_total_length_that_does_not_fill_a_longer_frame_is_warned() {
    for (len, room) in [(61, 46), (100, 85), (1514, 1499)] {
        assert_eq!(of_frame(&with_total(len, room)), [], "{len}");
        for total in [room - 1, room + 1, MIN_IP_TOTAL, MIN_IP_TOTAL - 1] {
            assert_eq!(
                of_frame(&with_total(len, total)),
                [WarningKind::IpLength {
                    total,
                    room: room.into()
                }],
                "{len}"
            );
        }
    }
}

#[test]
fn a_64_byte_frame_may_be_padded() {
    let room = 45;
    for total in [45, 44, 22, 21] {
        assert_eq!(of_frame(&with_total(60, total)), [], "{total}");
    }
    for total in [46, 20, 0, u16::MAX] {
        assert_eq!(
            of_frame(&with_total(60, total)),
            [WarningKind::IpLength { total, room }]
        );
    }
}

#[test]
fn a_shorter_frame_holds_exactly_its_total_length() {
    let short = WarningKind::FrameShort;
    assert_eq!(of_frame(&with_total(50, 35)), [short]);
    for total in [34, 36] {
        let length = WarningKind::IpLength { total, room: 35 };
        assert_eq!(of_frame(&with_total(50, total)), [short, length]);
    }
    // the shortest frame that is parsed holds the header alone, one byte under the least
    let mut f = frame_of(60);
    f.drain(34..59);
    set_total(&mut f, 20);
    let length = WarningKind::IpLength {
        total: 20,
        room: 20,
    };
    assert_eq!(of_frame(&f), [short, length]);
}

#[test]
fn a_record_too_long_for_a_total_length_is_warned_with_its_room() {
    // 65,581 bytes up to the SN: 45 once narrowed to 16 bits, the total length of a 60-byte frame
    let mut f = frame_of(60);
    let sn = f.pop().unwrap();
    f.resize(65_595, 0xAA);
    f.push(sn);
    assert_eq!(
        of_frame(&f),
        [WarningKind::IpLength {
            total: 45,
            room: 65_581
        }]
    );
}

/// A 50-byte frame with a wrong source MAC, header checksum and IPv4 total length: one of each
/// warning of the frame checks.
fn all_wrong() -> Vec<u8> {
    let mut f = with_total(50, 99);
    f[7] = 0x55;
    f[25] ^= 1;
    f
}

#[test]
fn one_frame_gets_each_warning_once_without_a_table_too() {
    let mut raw = seq(3);
    let wrong = all_wrong();
    raw.push(3 * MS, &wrong);
    let run = Run::build(meta(), None, vec![raw]);
    let keys: Vec<(usize, u32, &str)> = check_warnings(&run)
        .into_iter()
        .map(|(c, i, k)| (c, i, k.key()))
        .collect();
    assert_eq!(
        keys,
        [
            (0, 3, "frame_short"),
            (0, 3, "source_mac"),
            (0, 3, "ip_checksum"),
            (0, 3, "ip_length")
        ]
    );
    for w in run.warnings.iter().filter(|w| w.kind.is_frame_check()) {
        assert_eq!((w.net, w.slot, w.other), (Some(Net::A), None, None));
        assert_eq!(w.t_ns, run.channels[0].frames[3].t_ns);
    }
}

/// A channel on A with `n` valid frames of VL 16, SNs from 4, 1 ms apart.
fn seq(n: u8) -> RawChannel {
    let mut raw = RawChannel::new("eth0", Some(Net::A));
    for k in 0..n {
        raw.push(i64::from(k) * MS, &frame(0x10, SRC_NET_A, 4 + k));
    }
    raw
}

#[test]
fn a_frame_with_two_faults_keeps_its_slot_and_its_copy() {
    let t = two_vls(0x03);
    let mut a = frames_of(&t, 2, SRC_NET_A, 0, 0.0, 1, all);
    let b = frames_of(&t, 2, SRC_NET_B, 3_500, 0.0, 1, all);
    let clean = Run::build(meta(), Some(t.clone()), vec![a.clone(), b.clone()]);
    assert_eq!(clean.warnings.len(), 0, "{:?}", clean.warnings);
    let at = a.ranges[10].start;
    a.data[at + 7] = 0x55;
    a.data[at + 25] ^= 1;
    let run = Run::build(meta(), Some(t), vec![a, b]);
    let kinds: Vec<(usize, u32, &str)> = run
        .warnings
        .iter()
        .map(|w| (w.channel.unwrap(), w.frame.unwrap(), w.kind.key()))
        .collect();
    assert_eq!(kinds, [(0, 10, "source_mac"), (0, 10, "ip_checksum")]);
    let (f, want) = (&run.channels[0].frames[10], &clean.channels[0].frames[10]);
    assert!(f.slot.is_some() && f.twin.is_some());
    assert_eq!(f, want);
    assert_eq!(run.channels[1].frames, clean.channels[1].frames);
}

#[test]
fn host_unparsed_and_other_frames_are_not_checked() {
    let host = [0x02, 0x55, 0, 0x01, 0x02, 0x21];
    let mut own = all_wrong();
    own[6..12].copy_from_slice(&host);
    let mut unparsed = all_wrong();
    unparsed[23] = 6;
    let mut other = all_wrong();
    other[0] = 0x02;
    let mut raw = seq(1);
    raw.mac = Some(host);
    for (k, bytes) in (1..).zip([own, unparsed, other]) {
        raw.push(k * MS, &bytes);
    }
    let run = Run::build(meta(), None, vec![raw]);
    let frames = &run.channels[0].frames;
    assert!(frames[1].from_host && frames[1].kind == FrameKind::Data);
    assert_eq!(frames[2].kind, FrameKind::Unparsed(Unparsed::NotUdp));
    assert!(matches!(frames[3].kind, FrameKind::Other(_)));
    assert_eq!(check_warnings(&run), []);
}

#[test]
fn a_label_names_the_fault_without_its_payload() {
    let source_mac = |mac| WarningKind::SourceMac { mac };
    let ip_checksum = |found, expected| WarningKind::IpChecksum { found, expected };
    let ip_length = |total, room| WarningKind::IpLength { total, room };
    for (kinds, label) in [
        ([WarningKind::FrameShort; 2], "frame under 64 bytes"),
        (
            [source_mac([0; 6]), source_mac([1; 6])],
            "wrong constant field in the source MAC",
        ),
        (
            [ip_checksum(1, 2), ip_checksum(3, 4)],
            "wrong IPv4 header checksum",
        ),
        (
            [ip_length(20, 45), ip_length(96, 92)],
            "IPv4 total length does not match the frame",
        ),
    ] {
        assert_eq!(kinds.map(WarningKind::label), [label; 2]);
    }
    // the table checks: one label whatever the limit or the address
    let frame_long = |lmax| WarningKind::FrameLong { lmax };
    let ip_destination = |addr| WarningKind::IpDestination { addr };
    for kinds in [
        [frame_long(64), frame_long(1518)],
        [
            ip_destination([10, 9, 9, 9]),
            ip_destination([224, 224, 0, 16]),
        ],
        [WarningKind::UdpPorts; 2],
    ] {
        let [a, b] = kinds.map(WarningKind::label);
        assert_eq!(a, b, "{kinds:?}");
    }
}
